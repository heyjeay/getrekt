//! A free Cloudflare quick tunnel: an https address that reaches this PC without the router being
//! asked for anything. Used when UPnP can't open a port, which covers most routers with UPnP turned
//! off and everyone behind their ISP's own NAT, where no amount of clicking would have worked.
//!
//! cloudflared is fetched once, on demand, and kept in the app's own folder. Nothing runs until
//! sharing is on: with sharing off there is no tunnel and no process.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use crate::config::debug_log;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum TunnelState {
    Off,
    /// First run only: fetching cloudflared.
    Fetching,
    Starting,
    Open { url: String },
    Failed { message: String },
}

const DOWNLOAD: &str = "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";
/// Cloudflare hands out the address within a few seconds; well before this.
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(60);
/// Console windows must not flash up in front of a game.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Dropping this kills cloudflared with it, so stopping sharing needs nothing else.
pub struct Tunnel {
    child: Child,
    pub url: String,
}

/// Fetches cloudflared unless it's already here. Returns the path to run.
pub async fn ensure_binary(dir: &Path) -> Result<PathBuf, BoxError> {
    let exe = dir.join("cloudflared.exe");
    if tokio::fs::metadata(&exe).await.map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(exe);
    }
    tokio::fs::create_dir_all(dir).await?;
    crate::logs::info("fetching cloudflared for the internet link (first time only)");

    let bytes = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()?
        .get(DOWNLOAD)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    // A truncated download would leave an unrunnable exe behind, so write beside it and rename.
    let partial = dir.join("cloudflared.part");
    tokio::fs::write(&partial, &bytes).await?;
    tokio::fs::rename(&partial, &exe).await?;
    crate::logs::info(format!("cloudflared ready ({} MB)", bytes.len() / 1024 / 1024));
    Ok(exe)
}

/// Starts a quick tunnel onto the local server and waits for the address Cloudflare hands back.
pub async fn open(exe: &Path, port: u16) -> Result<Tunnel, BoxError> {
    let mut command = Command::new(exe);
    command
        .args([
            "tunnel",
            "--no-autoupdate",
            // Quick tunnels only carry what the local server serves, which is the invite-key-gated API.
            "--url",
            &format!("http://127.0.0.1:{port}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command.creation_flags(CREATE_NO_WINDOW);

    let mut child = command.spawn()?;
    adopt(&child);
    let stderr = child.stderr.take().ok_or("cloudflared gave us no output to read")?;
    let mut lines = BufReader::new(stderr).lines();

    let found = tokio::time::timeout(ADDRESS_TIMEOUT, async {
        while let Ok(Some(line)) = lines.next_line().await {
            debug_log!("cloudflared: {line}");
            if let Some(url) = address_in(&line) {
                return Some(url);
            }
        }
        None
    })
    .await;

    // Whatever happens next, the pipe has to keep being drained or cloudflared blocks on a full one.
    tauri::async_runtime::spawn(async move {
        while let Ok(Some(line)) = lines.next_line().await {
            debug_log!("cloudflared: {line}");
        }
    });

    match found {
        Ok(Some(url)) => {
            crate::logs::info(format!("internet link ready: {url}"));
            Ok(Tunnel { child, url })
        }
        Ok(None) => {
            let _ = child.kill().await;
            Err("cloudflared stopped before it gave us an address".into())
        }
        Err(_) => {
            let _ = child.kill().await;
            Err("Cloudflare didn't answer in time".into())
        }
    }
}

/// Windows kills every process in a job when the last handle to that job closes, and it closes the
/// handle however we die: quit, crash or Task Manager. Without this, cloudflared outlives GetRekt
/// and an address we've stopped telling anyone about keeps answering.
struct Job(windows::Win32::Foundation::HANDLE);
// The handle is only ever read, and Windows job handles are process-wide.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

static JOB: OnceLock<Option<Job>> = OnceLock::new();

fn job() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::System::JobObjects::{
        JobObjectExtendedLimitInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    JOB.get_or_init(|| unsafe {
        let handle = windows::Win32::System::JobObjects::CreateJobObjectW(None, None).ok()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        windows::Win32::System::JobObjects::SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .ok()?;
        Some(Job(handle))
    })
    .as_ref()
    .map(|job| job.0)
}

/// Ties cloudflared's life to ours. Failing is survivable: `kill_on_drop` still covers a clean exit.
fn adopt(child: &Child) {
    let (Some(job), Some(raw)) = (job(), child.raw_handle()) else {
        debug_log!("couldn't tie cloudflared to this process");
        return;
    };
    unsafe {
        if windows::Win32::System::JobObjects::AssignProcessToJobObject(job, windows::Win32::Foundation::HANDLE(raw)).is_err() {
            debug_log!("cloudflared wouldn't join our job object");
        }
    }
}

/// The address is announced in a banner, mixed in with box-drawing characters.
fn address_in(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let url: String = line[start..].chars().take_while(|c| !c.is_whitespace() && *c != '|').collect();
    url.trim_end_matches('/').ends_with(".trycloudflare.com").then_some(url.trim_end_matches('/').to_string())
}

impl Tunnel {
    /// Resolves if cloudflared exits on its own, so the caller can start it again.
    pub async fn wait(&mut self) {
        let _ = self.child.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::address_in;

    #[test]
    fn picks_the_address_out_of_the_banner() {
        let line = "2026-09-21T12:00:00Z INF |  https://small-brave-clips-42.trycloudflare.com  |";
        assert_eq!(address_in(line).as_deref(), Some("https://small-brave-clips-42.trycloudflare.com"));
    }

    #[test]
    fn ignores_the_other_links_it_prints() {
        assert_eq!(address_in("INF Thank you for trying Cloudflare Tunnel. See https://developers.cloudflare.com/"), None);
        assert_eq!(address_in("INF Requesting new quick Tunnel on trycloudflare.com..."), None);
    }
}
