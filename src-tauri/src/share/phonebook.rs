//! Tells GetRekt's phonebook where this PC can be reached right now.
//!
//! A tunnel address changes every time the app starts, which would quietly break every friend who
//! saved the old one. Friends look this up by install id and find the current address. Only the
//! address goes up: no clips, no replies, no invite key, and nothing that identifies a person.

use std::time::Duration;

use serde_json::json;

use crate::config::debug_log;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const BASE: &str = "https://s.grkt.workers.dev";
/// Entries last a fortnight up there; this keeps a PC that's left on from ever aging out.
pub const REFRESH_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The id friends know this PC by. Short, because it has to fit in a link someone will paste into
/// a chat: 48 bits of the install id, which no realistic number of GetRekt installs would collide on.
pub fn id_for(client_id: &str) -> String {
    client_id.replace('-', "").to_lowercase().chars().take(12).collect()
}

/// The invite link to hand out: it outlives any one address. Keys are hex, so nothing to escape.
pub fn link(client_id: &str, key: &str) -> String {
    format!("{BASE}/{}?k={key}", id_for(client_id))
}

pub async fn register(client_id: &str, secret: &str, url: &str) -> Result<(), BoxError> {
    put(client_id, &json!({ "url": url, "secret": secret })).await?;
    debug_log!("phonebook now points at {url}");
    Ok(())
}

/// Publishes the key friends seal mail to. Done whether or not sharing is on: a PC nobody can
/// reach can still be written to, which is the whole point of a mailbox.
pub async fn register_key(client_id: &str, secret: &str, pubkey: &str) -> Result<(), BoxError> {
    put(client_id, &json!({ "pubkey": pubkey, "secret": secret })).await?;
    debug_log!("phonebook now holds this PC's mail key");
    Ok(())
}

async fn put(client_id: &str, body: &serde_json::Value) -> Result<(), BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{}/a/{}", base(), id_for(client_id)))
        .json(body)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("phonebook said {}", response.status()).into());
    }
    Ok(())
}

/// One sealed message somebody left for us. The envelope is opaque until `mail::open` has it.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Waiting {
    pub mid: String,
    pub envelope: String,
}

/// Leaves a sealed message for a PC, whether or not it's on. Sealed before it gets here, so the
/// directory carries it without being able to read it.
pub async fn leave(id: &str, envelope: &str) -> Result<(), BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{}/m/{id}", base()))
        .json(&json!({ "envelope": envelope }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("the directory wouldn't take it: {}", response.status()).into());
    }
    Ok(())
}

/// What's been left for us. Stays there until `clear_mail` says it got through.
pub async fn collect_mail(client_id: &str, secret: &str) -> Result<Vec<Waiting>, BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .get(format!("{}/m/{}?s={secret}", base(), id_for(client_id)))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("phonebook said {}", response.status()).into());
    }
    let body: serde_json::Value = response.json().await?;
    Ok(serde_json::from_value(body.get("messages").cloned().unwrap_or_default()).unwrap_or_default())
}

/// Drops the ones we've taken in, now that they're safely on disk here.
pub async fn clear_mail(client_id: &str, secret: &str, ids: &[String]) -> Result<(), BoxError> {
    if ids.is_empty() {
        return Ok(());
    }
    let _ = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{}/m/{}/clear", base(), id_for(client_id)))
        .json(&json!({ "secret": secret, "ids": ids }))
        .send()
        .await?;
    Ok(())
}

/// A name people can type at each other, like Jeay#1123. Only ever leads to an install id: the
/// key that opens somebody's clips never goes near the phonebook, which is why adding a friend by
/// name has to be asked for and accepted rather than just taken.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Handle {
    pub name: String,
    pub tag: String,
}

impl Handle {
    /// Reads "Jeay#1123", or "jeay 1123", or anything close enough to mean the same thing.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('@');
        let (name, tag) = text.rsplit_once(['#', '-', ' '])?;
        let name = name.trim().to_lowercase();
        let tag = tag.trim();
        let named = name.len() >= 3 && name.len() <= 20 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        // Two digits for the first few people to take a name, more once those run out.
        let tagged = (2..=4).contains(&tag.len()) && tag.chars().all(|c| c.is_ascii_digit());
        (named && tagged).then(|| Self { name, tag: tag.to_string() })
    }

    /// Tidies a display name into something that can be claimed: the first word of it, which for
    /// "Jeay (PC)" is the part anybody would actually call them.
    pub fn from_display_name(display: &str) -> String {
        let word = display
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map(str::to_lowercase)
            .find(|word| word.len() >= 3)
            .unwrap_or_default();
        match word.is_empty() {
            true => "player".into(),
            false => word.chars().take(20).collect(),
        }
    }
}

impl std::fmt::Display for Handle {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}#{}", self.name, self.tag)
    }
}

/// Takes a name, with the directory handing out the number: the first Jeay is Jeay#01, the next
/// is #02. The code is what moves the name to another PC later, and only its hash goes up.
pub async fn claim(name: &str, client_id: &str, secret: &str, code: &str) -> Result<String, BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{}/h/{}", base(), name))
        .json(&json!({ "id": id_for(client_id), "secret": secret, "recovery": scramble(code) }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("the directory said {}", response.status()).into());
    }
    let body: serde_json::Value = response.json().await?;
    let taken = body.get("name").and_then(|n| n.as_str()).ok_or("the directory didn't say which name")?;
    debug_log!("this PC goes by {taken}");
    Ok(taken.to_string())
}

/// Moves a name that's already been claimed onto this PC. `Ok(false)` means the code didn't match.
pub async fn recover(handle: &Handle, client_id: &str, secret: &str, code: &str) -> Result<bool, BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{}/h/{}/{}/r", base(), handle.name, handle.tag))
        .json(&json!({ "id": id_for(client_id), "secret": secret, "code": code }))
        .send()
        .await?;
    match response.status() {
        s if s.is_success() => Ok(true),
        reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::NOT_FOUND => Ok(false),
        other => Err(format!("the directory said {other}").into()),
    }
}

/// The code as the directory stores it: hashed, so what's up there can't be used to take a name.
fn scramble(code: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("getrekt:{}", code.trim().to_uppercase()).as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A code somebody can write down: four groups of four, from letters and digits that can't be
/// mistaken for each other, so reading it back over voice chat works.
pub fn new_recovery_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let mut bytes = Vec::new();
    while bytes.len() < 16 {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    let letters: String = bytes[..16].iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect();
    letters.as_bytes().chunks(4).map(|group| String::from_utf8_lossy(group).into_owned()).collect::<Vec<_>>().join("-")
}

/// Who goes by that name, as an install id. Nobody does is `Ok(None)`.
pub async fn whois(handle: &Handle) -> Result<Option<String>, BoxError> {
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .get(format!("{}/h/{}/{}", base(), handle.name, handle.tag))
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("phonebook said {}", response.status()).into());
    }
    let body: serde_json::Value = response.json().await?;
    Ok(body.get("id").and_then(|id| id.as_str()).map(str::to_string))
}

/// Where this PC's address is looked up. A dev build can point at a worker running locally.
fn base() -> String {
    std::env::var("GETREKT_PHONEBOOK").unwrap_or_else(|_| BASE.to_string())
}

/// Where that PC is right now, by install id.
pub async fn address_of(id: &str) -> Result<Option<String>, BoxError> {
    Ok(entry_for(id).await?.0)
}

/// Where a PC is, and the key to seal mail to it. Either half can be missing: sharing off means
/// no address, and an install that hasn't updated yet has no key.
pub async fn entry_for(id: &str) -> Result<(Option<String>, Option<String>), BoxError> {
    let response =
        reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?.get(format!("{}/a/{id}", base())).send().await?;
    if !response.status().is_success() {
        return Ok((None, None));
    }
    let body: serde_json::Value = response.json().await?;
    let text = |field: &str| body.get(field).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_string);
    Ok((text("url"), text("pubkey")))
}

#[cfg(test)]
mod tests {
    use super::{id_for, link, Handle};

    #[test]
    fn a_name_is_read_however_it_was_typed() {
        let expected = Handle { name: "jeay".into(), tag: "01".into() };
        assert_eq!(Handle::parse("Jeay#01"), Some(expected.clone()));
        assert_eq!(Handle::parse("  @jeay#01 "), Some(expected.clone()));
        assert_eq!(Handle::parse("JEAY 01"), Some(expected));
        // Names that filled up their first hundred go wider.
        assert_eq!(Handle::parse("jeay#1123"), Some(Handle { name: "jeay".into(), tag: "1123".into() }));
    }

    #[test]
    fn nonsense_is_turned_down() {
        assert_eq!(Handle::parse("jeay"), None, "no digits");
        assert_eq!(Handle::parse("jeay#1"), None, "a single digit isn't a number we hand out");
        assert_eq!(Handle::parse("ab#1123"), None, "name too short");
        assert_eq!(Handle::parse("he!lo#1123"), None, "not a name we can store");
    }

    #[test]
    fn a_recovery_code_reads_back_cleanly() {
        let code = super::new_recovery_code();
        assert_eq!(code.len(), 19, "four groups of four and three dashes: {code}");
        assert_eq!(code.matches('-').count(), 3);
        // Nothing in it can be mistaken for something else when read aloud.
        for awkward in ['0', 'O', '1', 'I', 'L'] {
            assert!(!code.contains(awkward), "{awkward} is too easy to mishear: {code}");
        }
        assert_ne!(code, super::new_recovery_code(), "two codes in a row shouldn't match");
    }

    #[test]
    fn the_stored_code_is_a_hash_and_ignores_how_it_was_typed() {
        let upper = super::scramble("ABCD-EFGH-JKLM-NPQR");
        assert_eq!(upper, super::scramble(" abcd-efgh-jklm-npqr "), "case and spaces shouldn't matter");
        assert!(!upper.contains("ABCD"));
        assert_eq!(upper.len(), 64);
    }

    #[test]
    fn a_display_name_becomes_something_claimable() {
        assert_eq!(Handle::from_display_name("Jeay (PC)"), "jeay");
        assert_eq!(Handle::from_display_name("J"), "player", "too short to go by");
        assert_eq!(Handle::from_display_name("✨✨"), "player");
    }

    #[test]
    fn the_id_is_the_front_of_the_install_id() {
        assert_eq!(id_for("6f1b0e2a-9c3d-4f57-8a21-b4e7d9c05f13"), "6f1b0e2a9c3d");
    }

    #[test]
    fn the_link_stays_short_enough_to_paste() {
        let link = link("6f1b0e2a-9c3d-4f57-8a21-b4e7d9c05f13", "187d440a1bb945e2312700aa5b1f41ae");
        assert_eq!(link, "https://s.grkt.workers.dev/6f1b0e2a9c3d?k=187d440a1bb945e2312700aa5b1f41ae");
        assert!(link.len() < 75, "{} characters is too long to paste in a chat", link.len());
    }
}
