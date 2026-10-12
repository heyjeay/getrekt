//! Posting clips to YouTube (and Shorts) with the official YouTube Data API.
//!
//! Sign-in is Google's "installed app" flow: the browser opens Google's own consent page, which
//! redirects back to a one-off listener on 127.0.0.1 (PKCE, so an intercepted code is useless).
//! Only the refresh token is kept, encrypted for this Windows user with DPAPI. Uploads use
//! YouTube's resumable protocol in 8 MB chunks, so a dropped connection picks up where it left off.
//!
//! The OAuth client is baked in at build time by `build.rs`, from the client JSON named by
//! `GETREKT_YOUTUBE_CLIENT_FILE` (kept outside the repo); without it the feature stays hidden.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::oauth;


const CLIENT_ID: &str = match option_env!("GETREKT_YOUTUBE_CLIENT_ID") {
    Some(id) => id,
    None => "",
};
// Google's installed-app clients ship this in the app; it isn't treated as a secret (PKCE is what
// protects the sign-in).
const CLIENT_SECRET: &str = match option_env!("GETREKT_YOUTUBE_CLIENT_SECRET") {
    Some(secret) => secret,
    None => "",
};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status";
const CHANNEL_URL: &str = "https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true";
/// Upload, plus read-only so we can show which channel is connected and catch accounts with no channel.
const SCOPES: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly";
/// How long the browser sign-in may take before giving up.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
/// Resumable upload chunk: a multiple of 256 KB, as YouTube requires.
const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
const RETRIES: u32 = 5;
/// "Gaming".
const CATEGORY_GAMING: &str = "20";
pub const PROGRESS_EVENT: &str = "youtube://upload";
/// The sign-in link, sent while waiting so it can be copied into another browser.
pub const SIGN_IN_EVENT: &str = "youtube://signin";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Built with a YouTube client, so the feature can be offered at all.
    pub available: bool,
    pub connected: bool,
    pub channel: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Account {
    refresh_token: String,
    channel: Option<String>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Privacy {
    Public,
    Unlisted,
    Private,
}

impl Privacy {
    fn as_str(self) -> &'static str {
        match self {
            Privacy::Public => "public",
            Privacy::Unlisted => "unlisted",
            Privacy::Private => "private",
        }
    }
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub path: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub privacy: Privacy,
    /// Vertical clip: link to it as a Short.
    pub shorts: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Posted {
    pub id: String,
    pub url: String,
    /// What YouTube actually set. Unverified apps' uploads are forced to private.
    pub privacy: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Progress {
    sent: u64,
    total: u64,
}

#[derive(Default)]
pub struct YouTubeService {
    access: Mutex<Option<(String, Instant)>>,
    signing_in: AtomicBool,
    /// Wakes a waiting sign-in so it gives up.
    cancel: tokio::sync::Notify,
}

impl YouTubeService {
    pub fn status(&self, app: &AppHandle) -> Status {
        let account = load_account(app);
        Status { available: available(), connected: account.is_some(), channel: account.and_then(|a| a.channel) }
    }

    /// Opens Google's sign-in in the browser and waits for the redirect back.
    pub async fn connect(&self, app: &AppHandle) -> Result<Status, String> {
        if !available() {
            return Err("YouTube posting isn't set up in this build yet".into());
        }
        if self.signing_in.swap(true, Ordering::SeqCst) {
            return Err("Already signing in. Finish in your browser, or wait a few minutes and try again.".into());
        }
        let result = self.connect_inner(app).await;
        self.signing_in.store(false, Ordering::SeqCst);
        result
    }

    /// Stops waiting for a sign-in (the browser page was closed, or it's being retried).
    pub fn cancel_connect(&self) {
        if self.signing_in.load(Ordering::SeqCst) {
            self.cancel.notify_waiters();
        }
    }

    async fn connect_inner(&self, app: &AppHandle) -> Result<Status, String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("Couldn't start sign-in: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}");
        let verifier = oauth::random_token(48);
        let challenge = oauth::challenge_base64(&verifier);
        let state = oauth::random_token(16);

        let url = reqwest::Url::parse_with_params(
            AUTH_URL,
            &[
                ("client_id", CLIENT_ID),
                ("redirect_uri", redirect.as_str()),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("access_type", "offline"),
                // Always ask, so Google always hands back a refresh token.
                ("prompt", "consent"),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("state", state.as_str()),
            ],
        )
        .map_err(|e| e.to_string())?;
        let _ = app.emit(SIGN_IN_EVENT, url.as_str());
        oauth::open_browser(url.as_str())?;

        let code = tokio::select! {
            waited = tokio::time::timeout(SIGN_IN_TIMEOUT, oauth::wait_for_code(listener, &state, "YouTube")) => {
                waited.map_err(|_| "Sign-in timed out. Try Connect again.".to_string())??
            }
            _ = self.cancel.notified() => return Err("Sign-in cancelled".into()),
        };

        #[derive(Deserialize)]
        struct TokenReply {
            access_token: String,
            expires_in: u64,
            refresh_token: Option<String>,
        }
        let reply: TokenReply = reqwest::Client::new()
            .post(TOKEN_URL)
            .form(&[
                ("client_id", CLIENT_ID),
                ("client_secret", CLIENT_SECRET),
                ("code", code.as_str()),
                ("code_verifier", verifier.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("Couldn't reach Google: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Google didn't accept the sign-in: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Unexpected reply from Google: {e}"))?;
        let refresh_token = reply.refresh_token.ok_or("Google didn't grant offline access. Try Connect again.")?;
        *self.access.lock().unwrap() = Some((reply.access_token.clone(), oauth::expiry(reply.expires_in)));

        let channel = channel_title(&reply.access_token).await?;
        save_account(app, &Account { refresh_token, channel: Some(channel) })?;
        Ok(self.status(app))
    }

    /// Forgets the account here and revokes GetRekt's access at Google.
    pub async fn disconnect(&self, app: &AppHandle) -> Result<Status, String> {
        if let Some(account) = load_account(app) {
            // Best effort: the local copy is gone either way.
            let _ = reqwest::Client::new().post(REVOKE_URL).form(&[("token", account.refresh_token.as_str())]).send().await;
        }
        *self.access.lock().unwrap() = None;
        oauth::forget(app, ACCOUNT);
        Ok(self.status(app))
    }

    async fn access_token(&self, app: &AppHandle) -> Result<String, String> {
        if let Some((token, until)) = self.access.lock().unwrap().clone() {
            if Instant::now() < until {
                return Ok(token);
            }
        }
        let account = load_account(app).ok_or("Connect YouTube in Settings → Social first")?;
        #[derive(Deserialize)]
        struct Refreshed {
            access_token: String,
            expires_in: u64,
        }
        let response = reqwest::Client::new()
            .post(TOKEN_URL)
            .form(&[
                ("client_id", CLIENT_ID),
                ("client_secret", CLIENT_SECRET),
                ("refresh_token", account.refresh_token.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .map_err(|e| format!("Couldn't reach Google: {e}"))?;
        if response.status().as_u16() == 400 || response.status().as_u16() == 401 {
            // Revoked from the Google account page, or expired (test-mode tokens last 7 days).
            return Err("YouTube needs you to connect again: Settings → Social → YouTube".into());
        }
        let refreshed: Refreshed = response
            .error_for_status()
            .map_err(|e| format!("Google refused the token: {e}"))?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        *self.access.lock().unwrap() = Some((refreshed.access_token.clone(), oauth::expiry(refreshed.expires_in)));
        Ok(refreshed.access_token)
    }

    /// Uploads an exported clip. Progress goes out as `youtube://upload` events.
    pub async fn upload(&self, app: &AppHandle, file: &Path, upload: &Upload) -> Result<Posted, String> {
        let token = self.access_token(app).await?;
        let total = tokio::fs::metadata(file).await.map_err(|e| format!("Couldn't read the clip: {e}"))?.len();
        let client = reqwest::Client::new();

        let metadata = serde_json::json!({
            "snippet": {
                "title": clean(&upload.title, 100),
                "description": clean(&upload.description, 4900),
                "tags": clean_tags(&upload.tags),
                "categoryId": CATEGORY_GAMING,
            },
            "status": { "privacyStatus": upload.privacy.as_str(), "selfDeclaredMadeForKids": false },
        });
        let start = client
            .post(UPLOAD_URL)
            .bearer_auth(&token)
            .header("X-Upload-Content-Type", "video/mp4")
            .header("X-Upload-Content-Length", total)
            .json(&metadata)
            .send()
            .await
            .map_err(|e| format!("Couldn't reach YouTube: {e}"))?;
        if !start.status().is_success() {
            return Err(explain(start).await);
        }
        let session = start
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or("YouTube didn't start the upload")?
            .to_string();

        let _ = app.emit(PROGRESS_EVENT, Progress { sent: 0, total });
        let resumable = Resumable { client: &client, session: &session, token: &token, chunk_bytes: CHUNK_BYTES, retry_base: Duration::from_secs(1) };
        let done = resumable
            .send(file, total, |sent| {
                let _ = app.emit(PROGRESS_EVENT, Progress { sent, total });
            })
            .await?;
        finished(done, upload.shorts).await
    }
}

/// One resumable upload session: sends the file in chunks and recovers from failures by asking
/// YouTube how much it has, as its protocol describes.
struct Resumable<'a> {
    client: &'a reqwest::Client,
    session: &'a str,
    token: &'a str,
    chunk_bytes: u64,
    /// First retry wait; doubles each time.
    retry_base: Duration,
}

impl Resumable<'_> {
    /// Returns YouTube's final reply (the created video) once every byte is in.
    async fn send(&self, file: &Path, total: u64, mut progress: impl FnMut(u64)) -> Result<reqwest::Response, String> {
        let mut source = tokio::fs::File::open(file).await.map_err(|e| e.to_string())?;
        let mut sent = 0u64;
        let mut failures = 0u32;
        loop {
            let end = (sent + self.chunk_bytes).min(total);
            let mut chunk = vec![0u8; (end - sent) as usize];
            source.seek(std::io::SeekFrom::Start(sent)).await.map_err(|e| e.to_string())?;
            source.read_exact(&mut chunk).await.map_err(|e| e.to_string())?;

            let reply = self
                .client
                .put(self.session)
                .bearer_auth(self.token)
                .header(reqwest::header::CONTENT_RANGE, format!("bytes {sent}-{}/{total}", end - 1))
                .body(chunk)
                .send()
                .await;
            match reply {
                // 308 "Resume Incomplete": more to send, from wherever YouTube says it's up to.
                Ok(r) if r.status().as_u16() == 308 => {
                    sent = next_byte(&r);
                    failures = 0;
                    progress(sent);
                }
                Ok(r) if r.status().is_success() => {
                    progress(total);
                    return Ok(r);
                }
                Ok(r) if !r.status().is_server_error() => return Err(explain(r).await),
                // A 5xx or a dropped connection: ask where it got to and carry on from there.
                failed => {
                    failures += 1;
                    crate::logs::warn(format!("youtube chunk failed ({failures}): {:?}", failed.map(|r| r.status())));
                    if failures > RETRIES {
                        return Err("The upload kept failing. Check your connection and try again.".into());
                    }
                    tokio::time::sleep(self.retry_base * (1 << (failures - 1).min(5))).await;
                    let probe = self
                        .client
                        .put(self.session)
                        .bearer_auth(self.token)
                        .header(reqwest::header::CONTENT_RANGE, format!("bytes */{total}"))
                        .header(reqwest::header::CONTENT_LENGTH, 0)
                        .send()
                        .await;
                    match probe {
                        Ok(r) if r.status().as_u16() == 308 => sent = next_byte(&r),
                        Ok(r) if r.status().is_success() => return Ok(r),
                        _ => {}
                    }
                }
            }
        }
    }
}

pub fn available() -> bool {
    !CLIENT_ID.is_empty()
}

async fn finished(reply: reqwest::Response, shorts: bool) -> Result<Posted, String> {
    #[derive(Deserialize)]
    struct Video {
        id: String,
        status: Option<VideoStatus>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct VideoStatus {
        privacy_status: Option<String>,
    }
    let video: Video = reply.json().await.map_err(|e| format!("Unexpected reply from YouTube: {e}"))?;
    let url = if shorts { format!("https://www.youtube.com/shorts/{}", video.id) } else { format!("https://youtu.be/{}", video.id) };
    let privacy = video.status.and_then(|s| s.privacy_status).unwrap_or_else(|| "private".into());
    Ok(Posted { id: video.id, url, privacy })
}

/// Where to continue from a 308 reply's `Range: bytes=0-N` header.
fn next_byte(reply: &reqwest::Response) -> u64 {
    reply
        .headers()
        .get(reqwest::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('-').next())
        .and_then(|n| n.parse::<u64>().ok())
        .map_or(0, |last| last + 1)
}

/// Turns YouTube's error reasons into something a player can act on.
async fn explain(reply: reqwest::Response) -> String {
    let status = reply.status().as_u16();
    let body = reply.text().await.unwrap_or_default();
    crate::logs::warn(format!("youtube error {status}: {body}"));
    let reason = |r: &str| body.contains(r);
    if status == 401 {
        "YouTube needs you to connect again: Settings → Social → YouTube".into()
    } else if reason("quotaExceeded") || reason("rateLimitExceeded") {
        "YouTube's daily upload limit for GetRekt is used up. Try again tomorrow.".into()
    } else if reason("uploadLimitExceeded") {
        "Your YouTube channel has hit its upload limit for today.".into()
    } else if reason("youtubeSignupRequired") {
        "That Google account doesn't have a YouTube channel yet. Create one on youtube.com, then connect again.".into()
    } else if reason("invalidTitle") {
        "YouTube didn't accept the title. Try a shorter one without < or >.".into()
    } else if reason("accessNotConfigured") {
        "The YouTube API isn't enabled for GetRekt's Google project yet.".into()
    } else {
        format!("YouTube refused the upload ({status})")
    }
}

async fn channel_title(token: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Channels {
        items: Option<Vec<Channel>>,
    }
    #[derive(Deserialize)]
    struct Channel {
        snippet: Snippet,
    }
    #[derive(Deserialize)]
    struct Snippet {
        title: String,
    }
    let reply = reqwest::Client::new().get(CHANNEL_URL).bearer_auth(token).send().await.map_err(|e| format!("Couldn't reach YouTube: {e}"))?;
    if !reply.status().is_success() {
        return Err(explain(reply).await);
    }
    let channels: Channels = reply.json().await.map_err(|e| e.to_string())?;
    channels
        .items
        .and_then(|items| items.into_iter().next())
        .map(|c| c.snippet.title)
        .ok_or_else(|| "That Google account doesn't have a YouTube channel yet. Create one on youtube.com, then connect again.".to_string())
}

// --- Stored account ---------------------------------------------------------------------------

const ACCOUNT: &str = "youtube";

fn load_account(app: &AppHandle) -> Option<Account> {
    oauth::load(app, ACCOUNT)
}

fn save_account(app: &AppHandle, account: &Account) -> Result<(), String> {
    oauth::save(app, ACCOUNT, account)
}

/// YouTube rejects `<` and `>` in titles and descriptions, and has length limits.
fn clean(text: &str, max_chars: usize) -> String {
    text.replace(['<', '>'], "").trim().chars().take(max_chars).collect()
}

/// Tags: no `#`, no angle brackets, 500 characters in total.
fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut used = 0;
    for tag in tags {
        let tag = clean(tag.trim_start_matches('#'), 100);
        if tag.is_empty() || used + tag.len() + 1 > 500 {
            continue;
        }
        used += tag.len() + 1;
        out.push(tag);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_trimmed_to_youtube_rules() {
        let tags = vec!["#fps".to_string(), "<bad>".into(), "".into(), "gaming".into()];
        assert_eq!(clean_tags(&tags), vec!["fps", "bad", "gaming"]);
    }

    /// A fake YouTube session: fails one chunk with a 503, then must resume from what it kept.
    #[tokio::test]
    async fn resumable_upload_survives_a_failed_chunk() {
        use axum::{extract::State, http::HeaderMap, http::StatusCode, response::IntoResponse, routing::put, Router};
        use std::sync::{Arc, Mutex as StdMutex};

        #[derive(Clone, Default)]
        struct Fake {
            received: Arc<StdMutex<Vec<u8>>>,
            failed_once: Arc<StdMutex<bool>>,
        }
        async fn session(State(fake): State<Fake>, headers: HeaderMap, body: axum::body::Bytes) -> axum::response::Response {
            let range = headers.get("content-range").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let total: usize = range.rsplit('/').next().unwrap().parse().unwrap();
            let mut received = fake.received.lock().unwrap();
            let kept = |len: usize| {
                let mut h = HeaderMap::new();
                if len > 0 {
                    h.insert("range", format!("bytes=0-{}", len - 1).parse().unwrap());
                }
                (StatusCode::PERMANENT_REDIRECT, h).into_response()
            };
            if range.starts_with("bytes */") {
                return kept(received.len());
            }
            let first: usize = range["bytes ".len()..].split('-').next().unwrap().parse().unwrap();
            let mut failed = fake.failed_once.lock().unwrap();
            if first > 0 && !*failed {
                *failed = true;
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            assert_eq!(first, received.len(), "chunks must continue where the server is");
            received.extend_from_slice(&body);
            if received.len() == total {
                axum::Json(serde_json::json!({ "id": "abc123", "status": { "privacyStatus": "private" } })).into_response()
            } else {
                kept(received.len())
            }
        }

        crate::net_init();
        let fake = Fake::default();
        let app = Router::new().route("/session", put(session)).with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let data: Vec<u8> = (0..700_000u32).map(|i| (i * 31 % 251) as u8).collect();
        let path = std::env::temp_dir().join(format!("getrekt-yt-test-{}.bin", std::process::id()));
        std::fs::write(&path, &data).unwrap();

        let client = reqwest::Client::new();
        let url = format!("http://{addr}/session");
        let resumable = Resumable { client: &client, session: &url, token: "t", chunk_bytes: 256 * 1024, retry_base: Duration::from_millis(1) };
        let mut seen = Vec::new();
        let reply = resumable.send(&path, data.len() as u64, |sent| seen.push(sent)).await.unwrap();
        let posted = finished(reply, true).await.unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(*fake.received.lock().unwrap(), data, "every byte arrived once, in order");
        assert!(*fake.failed_once.lock().unwrap(), "the failure path ran");
        assert_eq!(posted.url, "https://www.youtube.com/shorts/abc123");
        assert_eq!(posted.privacy, "private");
        assert_eq!(seen.last(), Some(&(data.len() as u64)));
    }
}
