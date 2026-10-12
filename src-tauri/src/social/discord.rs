//! Posting clips to Discord channels through webhooks: the channel's "Integrations → Webhooks" link,
//! pasted once in Settings. No bot, no sign-in; the file goes straight from this PC to Discord.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WebhookInfo {
    /// The webhook's own name, as set in Discord.
    pub name: String,
    pub channel_id: String,
    pub guild_id: Option<String>,
}

#[derive(Deserialize)]
struct RawWebhook {
    name: Option<String>,
    channel_id: String,
    guild_id: Option<String>,
}

/// Only real Discord webhook links, so a pasted link can't send clips anywhere else.
pub fn validate(url: &str) -> Result<(), String> {
    let ok = ["https://discord.com/api/webhooks/", "https://discordapp.com/api/webhooks/", "https://canary.discord.com/api/webhooks/", "https://ptb.discord.com/api/webhooks/"]
        .iter()
        .any(|prefix| url.starts_with(prefix));
    if ok { Ok(()) } else { Err("That isn't a Discord webhook link. In Discord: channel settings → Integrations → Webhooks → Copy Webhook URL.".into()) }
}

/// Checks a webhook link works and returns what it posts to.
pub async fn inspect(url: &str) -> Result<WebhookInfo, String> {
    validate(url)?;
    let raw: RawWebhook = reqwest::get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| if e.status().is_some_and(|s| s.as_u16() == 401 || s.as_u16() == 404) { "Discord doesn't know that webhook. It may have been deleted.".to_string() } else { format!("Couldn't reach Discord: {e}") })?
        .json()
        .await
        .map_err(|e| format!("Unexpected reply from Discord: {e}"))?;
    Ok(WebhookInfo { name: raw.name.unwrap_or_else(|| "Webhook".into()), channel_id: raw.channel_id, guild_id: raw.guild_id })
}

/// Uploads a video with a message.
pub async fn post(url: &str, file: &Path, message: &str) -> Result<(), String> {
    validate(url)?;
    let bytes = tokio::fs::read(file).await.map_err(|e| format!("Couldn't read the clip: {e}"))?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "clip.mp4".into());
    let payload = serde_json::json!({
        "content": message.chars().take(2000).collect::<String>(),
        // Nobody gets pinged by a clip title that happens to contain @everyone.
        "allowed_mentions": { "parse": [] },
    });
    let form = reqwest::multipart::Form::new()
        .text("payload_json", payload.to_string())
        .part("files[0]", reqwest::multipart::Part::bytes(bytes).file_name(name).mime_str("video/mp4").map_err(|e| e.to_string())?);
    let response = reqwest::Client::new()
        .post(format!("{url}?wait=true"))
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach Discord: {e}"))?;
    match response.status().as_u16() {
        200..=299 => Ok(()),
        413 => Err("The clip is too big for this Discord server. Use the Discord preset, which fits under 10 MB.".into()),
        401 | 404 => Err("Discord doesn't know that webhook anymore. Check it in Settings.".into()),
        429 => Err("Discord says slow down. Try again in a minute.".into()),
        code => Err(format!("Discord refused the upload ({code}): {}", response.text().await.unwrap_or_default().chars().take(200).collect::<String>())),
    }
}
