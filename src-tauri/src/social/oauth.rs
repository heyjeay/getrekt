//! Shared plumbing for "sign in with…" on the desktop: a one-off loopback listener for the
//! redirect, PKCE helpers, and account storage encrypted for this Windows user (DPAPI).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{de::DeserializeOwned, Serialize};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Opens a URL in the default browser.
pub fn open_browser(url: &str) -> Result<(), String> {
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open the browser: {e}"))
}

/// Accepts connections on the loopback port until the service redirects back with a code (or an
/// error), answering the browser with a small "you can close this tab" page.
pub async fn wait_for_code(listener: tokio::net::TcpListener, state: &str, service: &str) -> Result<String, String> {
    loop {
        let (mut socket, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 8192];
        let n = socket.read(&mut buf).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let path = request.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or("/");
        let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{path}")) else { continue };
        let param = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());

        let outcome = match (param("code"), param("error")) {
            (Some(code), _) if param("state").as_deref() == Some(state) => Ok(code),
            (Some(_), _) => Err("Sign-in didn't match. Try Connect again.".to_string()),
            // Also what a not-yet-invited account gets while the app is in testing.
            (None, Some(error)) if error == "access_denied" => Err(format!(
                "Sign-in was cancelled or blocked. While GetRekt's {service} posting is in testing, only invited accounts can connect."
            )),
            (None, Some(error)) => Err(format!("{service} said: {}", param("error_description").unwrap_or(error))),
            // The browser asking for a favicon and so on.
            (None, None) => {
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                continue;
            }
        };
        let page = done_page(outcome.is_ok(), service);
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = socket.write_all(reply.as_bytes()).await;
        let _ = socket.shutdown().await;
        return outcome;
    }
}

fn done_page(ok: bool, service: &str) -> String {
    let (title, detail) = if ok {
        (format!("{service} connected"), "You can close this tab and go back to GetRekt.")
    } else {
        ("Sign-in didn't finish".to_string(), "Go back to GetRekt and try Connect again.")
    };
    format!(
        "<!doctype html><meta charset=utf-8><title>GetRekt</title><body style=\"margin:0;display:grid;place-items:center;height:100vh;background:#141110;color:#fff;font-family:Segoe UI,sans-serif\"><div style=\"text-align:center\"><h1 style=\"font-weight:900;margin:0 0 8px\">{title}</h1><p style=\"color:#a8a29e;margin:0\">{detail}</p></div>"
    )
}

// --- Stored accounts (DPAPI-encrypted for this Windows user) -----------------------------------

fn account_path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("accounts");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(format!("{name}.bin")))
}

pub fn load<T: DeserializeOwned>(app: &AppHandle, name: &str) -> Option<T> {
    let sealed = std::fs::read(account_path(app, name).ok()?).ok()?;
    serde_json::from_slice(&unprotect(&sealed)?).ok()
}

pub fn save<T: Serialize>(app: &AppHandle, name: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let sealed = protect(&json).ok_or("Couldn't secure the sign-in")?;
    std::fs::write(account_path(app, name)?, sealed).map_err(|e| e.to_string())
}

pub fn forget(app: &AppHandle, name: &str) {
    if let Ok(path) = account_path(app, name) {
        let _ = std::fs::remove_file(path);
    }
}

fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&input, None, None, None, None, 0, &mut output).ok()? };
    Some(take_blob(output))
}

fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&input, None, None, None, None, 0, &mut output).ok()? };
    Some(take_blob(output))
}

/// Copies a DPAPI result out and frees Windows' buffer.
fn take_blob(blob: windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let bytes = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(blob.pbData as _)));
    }
    bytes
}

// --- Helpers -------------------------------------------------------------------------------------

/// When an access token should be treated as expired: a minute early, so it never lapses mid-request.
pub fn expiry(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds.saturating_sub(60))
}

/// URL-safe random text from the OS's secure generator (via UUID v4). 48 bytes gives a 64-character
/// PKCE verifier, inside the 43-128 both Google and TikTok allow.
pub fn random_token(bytes: usize) -> String {
    let mut raw = Vec::with_capacity(bytes + 16);
    while raw.len() < bytes {
        raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    raw.truncate(bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(data).into()
}

/// PKCE S256 challenge the standard way (Google): base64url of the SHA-256.
pub fn challenge_base64(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha256(verifier.as_bytes()))
}

/// PKCE S256 challenge the way TikTok's desktop flow wants it: hex of the SHA-256.
pub fn challenge_hex(verifier: &str) -> String {
    sha256(verifier.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenges_match_known_values() {
        // RFC 7636 appendix B verifier.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(challenge_base64(verifier), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(challenge_hex(verifier), "13d31e961a1ad8ec2f16b10c4c982e0876a878ad6df144566ee1894acb70f9c3");
    }

    #[test]
    fn verifiers_are_long_enough_and_url_safe() {
        let v = random_token(48);
        assert!((43..=128).contains(&v.len()));
        assert!(v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn dpapi_round_trips() {
        let sealed = protect(b"refresh-token").unwrap();
        assert_ne!(sealed, b"refresh-token");
        assert_eq!(unprotect(&sealed).unwrap(), b"refresh-token");
    }
}
