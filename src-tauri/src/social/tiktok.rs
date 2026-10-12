//! Posting clips to TikTok with the official Content Posting API.
//!
//! Sign-in is TikTok's desktop Login Kit flow: the browser opens TikTok's own consent page, which
//! redirects to a one-off listener at `http://127.0.0.1:<port>/callback/` (PKCE with TikTok's
//! hex-encoded S256 challenge). Only the refresh token (valid a year) is kept, DPAPI-encrypted.
//!
//! Two ways to post:
//! - Drafts (`video.upload`): the clip lands in the creator's TikTok inbox; they finish in the app.
//!   Works before TikTok's app review. At most 5 pending in 24 hours.
//! - Direct Post (`video.publish`): straight to the profile, with the privacy and interaction
//!   settings the creator picks. Until TikTok audits the app, only "Only me" is allowed.
//!
//! The client key and secret are baked in at build time by `build.rs` from the file named by
//! `GETREKT_TIKTOK_CLIENT_FILE`; without them the feature stays hidden.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::oauth;

const CLIENT_KEY: &str = match option_env!("GETREKT_TIKTOK_CLIENT_KEY") {
    Some(key) => key,
    None => "",
};
const CLIENT_SECRET: &str = match option_env!("GETREKT_TIKTOK_CLIENT_SECRET") {
    Some(secret) => secret,
    None => "",
};

const AUTH_URL: &str = "https://www.tiktok.com/v2/auth/authorize/";
const API: &str = "https://open.tiktokapis.com/v2";
const SCOPES: &str = "user.info.basic,video.upload,video.publish";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
/// TikTok: chunks of 5-64 MB, the last may run up to 128 MB; files under 5 MB go in one piece.
const MIN_CHUNK: u64 = 5 * 1024 * 1024;
const CHUNK: u64 = 10 * 1024 * 1024;
const RETRIES: u32 = 4;
/// How long to wait for TikTok to finish processing before handing back "still processing".
const PROCESSING_WAIT: Duration = Duration::from_secs(90);
pub const PROGRESS_EVENT: &str = "tiktok://upload";
pub const SIGN_IN_EVENT: &str = "tiktok://signin";
const ACCOUNT: &str = "tiktok";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Built with a TikTok client, so the feature can be offered at all.
    pub available: bool,
    pub connected: bool,
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Account {
    refresh_token: String,
    open_id: String,
    name: Option<String>,
}

/// What the creator allows, fetched right before a Direct Post (TikTok requires showing these).
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CreatorInfo {
    #[serde(alias = "creator_nickname")]
    pub nickname: String,
    #[serde(alias = "creator_username", default)]
    pub username: String,
    #[serde(alias = "creator_avatar_url", default)]
    pub avatar_url: String,
    #[serde(alias = "privacy_level_options")]
    pub privacy_options: Vec<String>,
    #[serde(alias = "comment_disabled", default)]
    pub comment_disabled: bool,
    #[serde(alias = "duet_disabled", default)]
    pub duet_disabled: bool,
    #[serde(alias = "stitch_disabled", default)]
    pub stitch_disabled: bool,
    #[serde(alias = "max_video_post_duration_sec", default)]
    pub max_duration_sec: u32,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub path: String,
    /// "draft" or "direct".
    pub mode: String,
    /// Direct Post: caption with hashtags. Drafts: ignored (written in the app).
    #[serde(default)]
    pub caption: String,
    /// Direct Post: one of the creator's `privacy_options`; the creator must pick it.
    pub privacy: Option<String>,
    #[serde(default)]
    pub allow_comments: bool,
    #[serde(default)]
    pub allow_duet: bool,
    #[serde(default)]
    pub allow_stitch: bool,
    /// Disclosure: promoting the creator's own business ("Your brand").
    #[serde(default)]
    pub brand_organic: bool,
    /// Disclosure: paid partnership / promoting a third party ("Branded content").
    #[serde(default)]
    pub branded: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Posted {
    pub publish_id: String,
    /// "inbox" (draft waiting in TikTok), "published", or "processing" (TikTok still working on it).
    pub state: String,
}

#[derive(Serialize, Clone)]
struct Progress {
    sent: u64,
    total: u64,
}

#[derive(Default)]
pub struct TikTokService {
    access: Mutex<Option<(String, Instant)>>,
    signing_in: AtomicBool,
    cancel: tokio::sync::Notify,
}

pub fn available() -> bool {
    !CLIENT_KEY.is_empty() && !CLIENT_SECRET.is_empty()
}

impl TikTokService {
    pub fn status(&self, app: &AppHandle) -> Status {
        let account: Option<Account> = oauth::load(app, ACCOUNT);
        Status { available: available(), connected: account.is_some(), name: account.and_then(|a| a.name) }
    }

    pub fn cancel_connect(&self) {
        if self.signing_in.load(Ordering::SeqCst) {
            self.cancel.notify_waiters();
        }
    }

    pub async fn connect(&self, app: &AppHandle) -> Result<Status, String> {
        if !available() {
            return Err("TikTok posting isn't set up in this build yet".into());
        }
        if self.signing_in.swap(true, Ordering::SeqCst) {
            return Err("Already signing in. Finish in your browser, or cancel and try again.".into());
        }
        let result = self.connect_inner(app).await;
        self.signing_in.store(false, Ordering::SeqCst);
        result
    }

    async fn connect_inner(&self, app: &AppHandle) -> Result<Status, String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("Couldn't start sign-in: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        // Matches the registered `http://127.0.0.1:*/callback/`.
        let redirect = format!("http://127.0.0.1:{port}/callback/");
        let verifier = oauth::random_token(48);
        let challenge = oauth::challenge_hex(&verifier);
        let state = oauth::random_token(16);
        let url = reqwest::Url::parse_with_params(
            AUTH_URL,
            &[
                ("client_key", CLIENT_KEY),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("redirect_uri", redirect.as_str()),
                ("state", state.as_str()),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
            ],
        )
        .map_err(|e| e.to_string())?;
        let _ = app.emit(SIGN_IN_EVENT, url.as_str());
        oauth::open_browser(url.as_str())?;

        let code = tokio::select! {
            waited = tokio::time::timeout(SIGN_IN_TIMEOUT, oauth::wait_for_code(listener, &state, "TikTok")) => {
                waited.map_err(|_| "Sign-in timed out. Try Connect again.".to_string())??
            }
            _ = self.cancel.notified() => return Err("Sign-in cancelled".into()),
        };

        let token = token_request(&[
            ("client_key", CLIENT_KEY),
            ("client_secret", CLIENT_SECRET),
            ("code", code.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
        .await?;
        if !token.scope.split(',').any(|s| s.trim() == "video.upload") {
            return Err("TikTok didn't grant permission to upload videos. Connect again and allow it.".into());
        }
        *self.access.lock().unwrap() = Some((token.access_token.clone(), oauth::expiry(token.expires_in)));
        let name = display_name(&token.access_token).await.ok();
        oauth::save(app, ACCOUNT, &Account { refresh_token: token.refresh_token, open_id: token.open_id, name })?;
        Ok(self.status(app))
    }

    pub async fn disconnect(&self, app: &AppHandle) -> Result<Status, String> {
        let token = self.access.lock().unwrap().take().map(|(t, _)| t);
        if let Some(token) = token {
            // Best effort: the local copy is gone either way.
            let _ = reqwest::Client::new()
                .post(format!("{API}/oauth/revoke/"))
                .form(&[("client_key", CLIENT_KEY), ("client_secret", CLIENT_SECRET), ("token", token.as_str())])
                .send()
                .await;
        }
        oauth::forget(app, ACCOUNT);
        Ok(self.status(app))
    }

    async fn access_token(&self, app: &AppHandle) -> Result<String, String> {
        if let Some((token, until)) = self.access.lock().unwrap().clone() {
            if Instant::now() < until {
                return Ok(token);
            }
        }
        let mut account: Account = oauth::load(app, ACCOUNT).ok_or("Connect TikTok in Settings → Social first")?;
        let token = token_request(&[
            ("client_key", CLIENT_KEY),
            ("client_secret", CLIENT_SECRET),
            ("grant_type", "refresh_token"),
            ("refresh_token", account.refresh_token.as_str()),
        ])
        .await
        .map_err(|_| "TikTok needs you to connect again: Settings → Social → TikTok".to_string())?;
        // TikTok may rotate the refresh token; the old one stops working.
        if token.refresh_token != account.refresh_token {
            account.refresh_token = token.refresh_token.clone();
            oauth::save(app, ACCOUNT, &account)?;
        }
        *self.access.lock().unwrap() = Some((token.access_token.clone(), oauth::expiry(token.expires_in)));
        Ok(token.access_token)
    }

    /// The creator's name and allowed settings, for the Direct Post screen.
    pub async fn creator_info(&self, app: &AppHandle) -> Result<CreatorInfo, String> {
        let token = self.access_token(app).await?;
        let data = api_post(&token, "/post/publish/creator_info/query/", &json!({})).await?;
        serde_json::from_value(data).map_err(|e| format!("Unexpected reply from TikTok: {e}"))
    }

    /// Sends an exported clip to TikTok, as a draft or a direct post.
    pub async fn upload(&self, app: &AppHandle, file: &Path, upload: &Upload) -> Result<Posted, String> {
        let token = self.access_token(app).await?;
        let total = tokio::fs::metadata(file).await.map_err(|e| format!("Couldn't read the clip: {e}"))?.len();
        let (chunk_size, chunks) = chunk_plan(total);
        let source = json!({ "source": "FILE_UPLOAD", "video_size": total, "chunk_size": chunk_size, "total_chunk_count": chunks });

        let direct = upload.mode == "direct";
        let (endpoint, body) = if direct {
            let privacy = upload.privacy.as_deref().ok_or("Choose who can see the post")?;
            (
                "/post/publish/video/init/",
                json!({
                    "post_info": {
                        "title": upload.caption.chars().take(2200).collect::<String>(),
                        "privacy_level": privacy,
                        "disable_comment": !upload.allow_comments,
                        "disable_duet": !upload.allow_duet,
                        "disable_stitch": !upload.allow_stitch,
                        "brand_organic_toggle": upload.brand_organic,
                        "brand_content_toggle": upload.branded,
                    },
                    "source_info": source,
                }),
            )
        } else {
            ("/post/publish/inbox/video/init/", json!({ "source_info": source }))
        };
        let data = api_post(&token, endpoint, &body).await?;
        let publish_id = data["publish_id"].as_str().ok_or("TikTok didn't start the upload")?.to_string();
        let upload_url = data["upload_url"].as_str().ok_or("TikTok didn't start the upload")?.to_string();

        send_chunks(&upload_url, file, total, chunk_size, chunks, |sent| {
            let _ = app.emit(PROGRESS_EVENT, Progress { sent, total });
        })
        .await?;

        let state = wait_for_processing(&token, &publish_id, direct).await?;
        Ok(Posted { publish_id, state })
    }
}

/// Chunk size and count as TikTok wants them: one piece under 5 MB, otherwise 10 MB chunks with the
/// remainder folded into the last one (count rounded down).
fn chunk_plan(total: u64) -> (u64, u64) {
    if total < MIN_CHUNK {
        (total, 1)
    } else {
        let chunk = CHUNK.min(total);
        (chunk, (total / chunk).max(1))
    }
}

/// Byte range of chunk `i` (0-based) under that plan.
fn chunk_range(i: u64, chunk_size: u64, chunks: u64, total: u64) -> (u64, u64) {
    let start = i * chunk_size;
    let end = if i + 1 == chunks { total } else { start + chunk_size };
    (start, end)
}

/// PUTs the file in order; 206 for each part, 201 once TikTok has it all. A failed chunk is retried.
async fn send_chunks(upload_url: &str, file: &Path, total: u64, chunk_size: u64, chunks: u64, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let client = reqwest::Client::new();
    let mut source = tokio::fs::File::open(file).await.map_err(|e| e.to_string())?;
    progress(0);
    for i in 0..chunks {
        let (start, end) = chunk_range(i, chunk_size, chunks, total);
        let mut bytes = vec![0u8; (end - start) as usize];
        source.seek(std::io::SeekFrom::Start(start)).await.map_err(|e| e.to_string())?;
        source.read_exact(&mut bytes).await.map_err(|e| e.to_string())?;
        let mut attempt = 0;
        loop {
            let reply = client
                .put(upload_url)
                .header(reqwest::header::CONTENT_TYPE, "video/mp4")
                .header(reqwest::header::CONTENT_RANGE, format!("bytes {start}-{}/{total}", end - 1))
                .body(bytes.clone())
                .send()
                .await;
            match reply {
                Ok(r) if r.status().is_success() => break,
                Ok(r) if r.status().is_client_error() => {
                    let status = r.status();
                    crate::logs::warn(format!("tiktok chunk {i} refused {status}: {}", r.text().await.unwrap_or_default()));
                    return Err(format!("TikTok refused the upload ({status})"));
                }
                failed => {
                    attempt += 1;
                    crate::logs::warn(format!("tiktok chunk {i} failed ({attempt}): {:?}", failed.map(|r| r.status())));
                    if attempt > RETRIES {
                        return Err("The upload kept failing. Check your connection and try again.".into());
                    }
                    tokio::time::sleep(Duration::from_millis(500 << attempt)).await;
                }
            }
        }
        progress(end);
    }
    Ok(())
}

/// Polls the post's status until TikTok has it in the inbox or published, or gives up waiting.
async fn wait_for_processing(token: &str, publish_id: &str, direct: bool) -> Result<String, String> {
    let deadline = Instant::now() + PROCESSING_WAIT;
    loop {
        let data = api_post(token, "/post/publish/status/fetch/", &json!({ "publish_id": publish_id })).await?;
        match data["status"].as_str().unwrap_or("") {
            "SEND_TO_USER_INBOX" => return Ok("inbox".into()),
            "PUBLISH_COMPLETE" => return Ok(if direct { "published" } else { "inbox" }.into()),
            "FAILED" => return Err(explain_code(data["fail_reason"].as_str().unwrap_or("failed"))),
            _ if Instant::now() > deadline => return Ok("processing".into()),
            _ => tokio::time::sleep(Duration::from_secs(3)).await,
        }
    }
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    expires_in: u64,
    refresh_token: String,
    open_id: String,
    #[serde(default)]
    scope: String,
}

async fn token_request(form: &[(&str, &str)]) -> Result<Token, String> {
    let reply = reqwest::Client::new()
        .post(format!("{API}/oauth/token/"))
        .form(form)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach TikTok: {e}"))?;
    let body: serde_json::Value = reply.json().await.map_err(|e| format!("Unexpected reply from TikTok: {e}"))?;
    if let Some(error) = body["error"].as_str().filter(|e| !e.is_empty()) {
        crate::logs::warn(format!("tiktok token error: {body}"));
        return Err(format!("TikTok didn't accept the sign-in: {}", body["error_description"].as_str().unwrap_or(error)));
    }
    serde_json::from_value(body).map_err(|e| format!("Unexpected reply from TikTok: {e}"))
}

async fn display_name(token: &str) -> Result<String, String> {
    let reply = reqwest::Client::new()
        .get(format!("{API}/user/info/?fields=open_id,display_name"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = reply.json().await.map_err(|e| e.to_string())?;
    body["data"]["user"]["display_name"].as_str().map(str::to_string).ok_or_else(|| "no name".into())
}

/// POSTs to the Content Posting API and returns `data`, or a readable error from `error.code`.
async fn api_post(token: &str, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    let reply = reqwest::Client::new()
        .post(format!("{API}{path}"))
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/json; charset=UTF-8")
        .json(body)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach TikTok: {e}"))?;
    let status = reply.status();
    let body: serde_json::Value = reply.json().await.map_err(|e| format!("Unexpected reply from TikTok ({status}): {e}"))?;
    let code = body["error"]["code"].as_str().unwrap_or("ok");
    if code != "ok" {
        crate::logs::warn(format!("tiktok {path} error: {body}"));
        return Err(explain_code(code));
    }
    Ok(body["data"].clone())
}

/// TikTok's error codes, in words a player can act on.
fn explain_code(code: &str) -> String {
    match code {
        "access_token_invalid" | "access_token_expired" => "TikTok needs you to connect again: Settings → Social → TikTok".into(),
        "scope_not_authorized" => "TikTok wasn't given permission for that. Disconnect and connect again, allowing everything.".into(),
        "spam_risk_too_many_pending_share" => "You already have 5 drafts waiting in TikTok. Post or delete them in the app, then try again.".into(),
        "spam_risk_too_many_posts" => "TikTok's daily posting limit for your account is reached. Try again tomorrow.".into(),
        "spam_risk_user_banned_from_posting" => "TikTok isn't letting this account post right now.".into(),
        "unaudited_client_can_only_post_to_private_accounts" => {
            "Until TikTok reviews GetRekt, direct posts can only be \"Only me\". Choose that, or send it as a draft instead.".into()
        }
        "privacy_level_option_mismatch" => "That privacy choice isn't available for this account. Pick another.".into(),
        "reached_active_user_cap" => "GetRekt has reached TikTok's daily user limit. Try again later.".into(),
        "rate_limit_exceeded" => "TikTok is rate limiting. Wait a minute and try again.".into(),
        "file_format_check_failed" | "frame_rate_check_failed" | "picture_size_check_failed" => "TikTok couldn't process that video format.".into(),
        "duration_check_failed" => "The clip is too long for your TikTok account.".into(),
        other => format!("TikTok said: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_follow_tiktoks_rules() {
        const MB: u64 = 1024 * 1024;
        // Under 5 MB: one piece.
        assert_eq!(chunk_plan(3 * MB), (3 * MB, 1));
        // 25 MB in 10 MB chunks: 2 chunks, the last one 15 MB.
        let (size, count) = chunk_plan(25 * MB);
        assert_eq!((size, count), (10 * MB, 2));
        assert_eq!(chunk_range(1, size, count, 25 * MB), (10 * MB, 25 * MB));
        // Exactly 5 MB and just under 10 MB: one chunk each.
        assert_eq!(chunk_plan(5 * MB), (5 * MB, 1));
        assert_eq!(chunk_plan(9 * MB), (9 * MB, 1));
        // Every plan covers the file with chunks in range.
        for total in [5 * MB, 7 * MB + 3, 64 * MB, 301 * MB + 17, 1024 * MB] {
            let (size, count) = chunk_plan(total);
            let mut covered = 0;
            for i in 0..count {
                let (start, end) = chunk_range(i, size, count, total);
                assert_eq!(start, covered);
                let len = end - start;
                assert!(len >= MIN_CHUNK || count == 1);
                assert!(len <= if i + 1 == count { 128 * MB } else { 64 * MB });
                covered = end;
            }
            assert_eq!(covered, total);
        }
    }

    #[test]
    fn creator_info_reads_tiktoks_field_names() {
        let info: CreatorInfo = serde_json::from_value(serde_json::json!({
            "creator_avatar_url": "https://x", "creator_username": "jeay", "creator_nickname": "Jeay",
            "privacy_level_options": ["PUBLIC_TO_EVERYONE", "SELF_ONLY"],
            "comment_disabled": false, "duet_disabled": true, "stitch_disabled": false,
            "max_video_post_duration_sec": 600
        }))
        .unwrap();
        assert_eq!(info.nickname, "Jeay");
        assert_eq!(info.privacy_options, vec!["PUBLIC_TO_EVERYONE", "SELF_ONLY"]);
        assert!(info.duet_disabled);
        assert_eq!(info.max_duration_sec, 600);
    }
}
