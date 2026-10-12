//! Adding friends by name, like Jeay#1123, without handing your clips to anyone who guesses it.
//!
//! The phonebook only ever turns a name into an install id, and an id into an address. The key
//! that actually opens somebody's clips never goes near it. So adding by name is an ask, not a
//! take: your PC knocks on theirs, they see who it is and say yes, and only then do the two swap
//! keys. An invite link stays the way to do it when somebody's PC is off.
//!
//! What's kept here are the knocks — the ones waiting for an answer and the ones we've sent. Once
//! a request is accepted the pair move into the ordinary friends list and this forgets about them.
//!
//! Both halves of that used to be a PC talking straight to another PC, which meant both people had
//! to be at their desks at the same moment, twice: once to knock and once to answer. Now a knock
//! that finds nobody in, and an answer given while the asker is away, go in the directory's
//! mailbox instead, sealed to the other PC's published key. The directory carries bytes it can't
//! read; the key that opens somebody's clips is as private there as it ever was.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::config::debug_log;
use crate::settings::{AppSettings, Friend, SettingsStore};
use crate::share::phonebook::{self, Handle};
use crate::share::mail;

/// Told to the window when a knock arrives or is answered, so the friends panel can show it.
pub const CHANGED_EVENT: &str = "friends://requests";

/// A cap on how many knocks are kept, so nobody can fill the file up by knocking all night.
const MOST_KEPT: usize = 30;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// Their install id, which is what the answer is looked up by.
    pub id: String,
    pub name: String,
    /// What they go by, for showing in the panel.
    pub handle: String,
    /// Where their PC was when they knocked.
    pub url: String,
    /// Their key, so accepting is enough to see their clips. Only ever read after accepting.
    pub key: String,
    pub at: i64,
}

/// How a knock went out: straight to them, or left in the directory for them to find. Worth
/// telling apart, because one of them means waiting on somebody to next open GetRekt.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub handle: String,
    /// False when nobody was in and it went in their mailbox instead.
    pub delivered: bool,
}

/// One we sent, waiting on an answer.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub id: String,
    pub handle: String,
    pub url: String,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    /// Knocks waiting for an answer from us.
    #[serde(default)]
    pub waiting: Vec<Request>,
    /// Knocks we've made, waiting on them.
    #[serde(default)]
    pub sent: Vec<Sent>,
    /// Ids we've said yes to, so their PC can pick up our key when it next asks.
    #[serde(default)]
    pub accepted: Vec<String>,
}

static KEPT: Mutex<Option<Book>> = Mutex::new(None);

fn file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("friend-requests.json"))
}

pub fn load(app: &AppHandle) -> Book {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(book) = kept.as_ref() {
        return book.clone();
    }
    let book = file(app)
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|raw| serde_json::from_slice::<Book>(&raw).ok())
        .unwrap_or_default();
    *kept = Some(book.clone());
    book
}

fn store(app: &AppHandle, book: Book) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(&book).map_err(|e| e.to_string())?;
    std::fs::write(file(app)?, json).map_err(|e| e.to_string())?;
    *KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some(book);
    let _ = app.emit(CHANGED_EVENT, ());
    Ok(())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------------------------
// Being knocked on
// ---------------------------------------------------------------------------------------------

/// Someone's PC is asking to be friends. Kept until it's answered; knocking twice just refreshes.
pub fn knocked(app: &AppHandle, request: Request) -> Result<(), String> {
    let mut book = load(app);
    if book.waiting.len() >= MOST_KEPT && !book.waiting.iter().any(|one| one.id == request.id) {
        return Err("That inbox is full".into());
    }
    book.waiting.retain(|one| one.id != request.id);
    crate::logs::info(format!("{} wants to be friends", request.handle));
    book.waiting.push(request);
    store(app, book)
}

/// Yes. They go into the friends list, and our key goes to them: left in their mailbox so it
/// reaches them even if they've closed GetRekt since knocking, and left out for their PC to
/// collect directly as well, which is instant when they're still there.
pub async fn accept(app: &AppHandle, id: &str) -> Result<(), String> {
    let mut book = load(app);
    let Some(at) = book.waiting.iter().position(|one| one.id == id) else {
        return Err("That request has gone".into());
    };
    let request = book.waiting.remove(at);
    if !book.accepted.contains(&request.id) {
        book.accepted.push(request.id.clone());
    }

    let store_handle = app.state::<SettingsStore>();
    let mut settings = store_handle.get(app);
    settings.friends.retain(|friend| friend.id != request.id);
    settings.friends.push(Friend { id: request.id.clone(), name: request.name.clone(), base_url: request.url.clone(), key: request.key.clone() });
    store_handle.set(app, settings.clone())?;

    crate::logs::info(format!("{} is a friend now", request.handle));
    store(app, book)?;

    post_the_answer(app, &settings, &request).await;
    Ok(())
}

/// Puts our side of the swap in their mailbox. Best effort: they can still collect it by asking
/// us directly, so a directory that's having a bad day only costs them the wait.
async fn post_the_answer(app: &AppHandle, settings: &AppSettings, request: &Request) {
    let Ok((_, Some(theirs))) = phonebook::entry_for(&request.id).await else {
        debug_log!("{} has no mail key; they'll have to ask us directly", request.handle);
        return;
    };
    let yes = serde_json::json!({
        "kind": "yes",
        "id": phonebook::id_for(&settings.client_id),
        "name": settings.display_name,
        "url": crate::share::public_url(app).unwrap_or_default(),
        "key": settings.share_key,
    });
    let sealed = match mail::seal(&settings.mail_key, &theirs, yes.to_string().as_bytes()) {
        Ok(sealed) => sealed,
        Err(e) => return crate::logs::warn(format!("couldn't seal an answer for {}: {e}", request.handle)),
    };
    match phonebook::leave(&request.id, &sealed).await {
        Ok(()) => crate::logs::info(format!("left our answer for {} to pick up", request.handle)),
        Err(e) => crate::logs::warn(format!("couldn't leave an answer for {}: {e}", request.handle)),
    }
}

/// No. Forgotten entirely, so there's nothing to collect and nothing to show.
pub fn decline(app: &AppHandle, id: &str) -> Result<(), String> {
    let mut book = load(app);
    book.waiting.retain(|one| one.id != id);
    store(app, book)
}

/// What the knocker's PC is told when it asks how it went. The key only goes out after a yes.
pub fn answer_for(app: &AppHandle, id: &str) -> serde_json::Value {
    let book = load(app);
    let settings = app.state::<SettingsStore>().get(app);
    if book.accepted.iter().any(|one| one == id) {
        return serde_json::json!({
            "state": "accepted",
            "id": phonebook::id_for(&settings.client_id),
            "name": settings.display_name,
            "key": settings.share_key,
        });
    }
    let state = match book.waiting.iter().any(|one| one.id == id) {
        true => "waiting",
        false => "unknown",
    };
    serde_json::json!({ "state": state })
}

// ---------------------------------------------------------------------------------------------
// Knocking
// ---------------------------------------------------------------------------------------------

/// What a knock needs before it's worth sending: somewhere for the answer to come back to.
///
/// A request carries our own address, because saying yes means their PC reaching ours. With
/// sharing off — which is how GetRekt starts — there's no address to send, and the knock used to
/// go out with an empty one and be turned down at the far end as malformed. The error then blamed
/// their PC for something that was only ever missing at ours, which is why adding anybody by name
/// never worked for a new install.
pub const NO_ADDRESS: &str = "Turn on sharing first: your friend's GetRekt needs an address to answer on.";
/// The link is on its way up but not ready; worth saying so rather than sending nothing.
pub const NO_LINK_YET: &str = "Your internet link is still starting. Give it a few seconds and try again.";

/// Looks a name up, knocks on that PC, and remembers that we did.
pub async fn ask(app: &AppHandle, typed: &str) -> Result<Asked, String> {
    let handle = Handle::parse(typed).ok_or("A name looks like Jeay#1123")?;
    let settings = app.state::<SettingsStore>().get(app);
    if settings.handle.eq_ignore_ascii_case(&handle.to_string()) {
        return Err("That's you".into());
    }

    // Our own address first: without it there's nothing to send and no point looking them up.
    let mine = crate::share::public_url(app).unwrap_or_default();
    if mine.is_empty() {
        let reason = if settings.sharing_enabled { NO_LINK_YET } else { NO_ADDRESS };
        crate::logs::warn(format!("didn't knock on {handle}: {reason}"));
        return Err(reason.into());
    }

    let id = phonebook::whois(&handle).await.map_err(|e| {
        crate::logs::warn(format!("looking up {handle} failed: {e}"));
        format!("Couldn't reach the directory: {e}")
    })?;
    let id = id.ok_or_else(|| {
        crate::logs::info(format!("nobody goes by {handle}"));
        format!("Nobody goes by {handle}")
    })?;
    let (address, their_key) = phonebook::entry_for(&id).await.map_err(|e| {
        crate::logs::warn(format!("looking up where {handle} is failed: {e}"));
        format!("Couldn't reach the directory: {e}")
    })?;

    let me = serde_json::json!({
        "kind": "knock",
        "id": phonebook::id_for(&settings.client_id),
        "name": settings.display_name,
        "handle": settings.handle,
        "url": mine,
        "key": settings.share_key,
    });

    // Straight to their PC first, because that puts it in front of them while they're looking.
    let delivered = match &address {
        Some(url) => knock_directly(url, &me, &handle).await,
        None => {
            crate::logs::info(format!("{handle} ({id}) has no address in the directory"));
            false
        }
    };

    // Nobody in. Leave it in their mailbox, sealed to the key they published, and their GetRekt
    // picks it up whenever it next opens.
    if !delivered {
        let Some(their_key) = their_key else {
            return Err(match address.is_some() {
                true => "Their PC didn't answer. It may have just gone off.".to_string(),
                false => "Their PC hasn't been seen in a while. Ask them to open GetRekt.".to_string(),
            });
        };
        let sealed = mail::seal(&settings.mail_key, &their_key, me.to_string().as_bytes())
            .map_err(|e| format!("Couldn't seal that request: {e}"))?;
        phonebook::leave(&id, &sealed).await.map_err(|e| {
            crate::logs::warn(format!("couldn't leave a knock for {handle}: {e}"));
            "Couldn't leave a request for them. Try again in a minute.".to_string()
        })?;
        crate::logs::info(format!("left a request for {handle} to pick up when they're next on"));
    }

    let mut book = load(app);
    book.sent.retain(|one| one.id != id);
    book.sent.push(Sent { id, handle: handle.to_string(), url: address.unwrap_or_default(), at: now() });
    store(app, book)?;
    if delivered {
        crate::logs::info(format!("asked {handle} to be friends"));
    }
    Ok(Asked { handle: handle.to_string(), delivered })
}

/// Knocks on a PC that says it's at this address. False means nobody answered, which is a reason
/// to leave a message rather than a reason to give up.
async fn knock_directly(url: &str, me: &serde_json::Value, handle: &Handle) -> bool {
    let client = match reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build() {
        Ok(client) => client,
        Err(e) => {
            crate::logs::warn(format!("no http client to knock with: {e}"));
            return false;
        }
    };
    let response = client.post(format!("{}/api/friends/request", url.trim_end_matches('/'))).json(me).send().await;
    match response {
        Ok(response) if response.status().is_success() => true,
        Ok(response) => {
            let status = response.status();
            let said = response.text().await.unwrap_or_default();
            crate::logs::warn(format!("{handle} turned the knock down: {status} {}", said.trim()));
            false
        }
        Err(e) => {
            crate::logs::warn(format!("knocking on {handle} at {url} failed: {e}"));
            false
        }
    }
}

/// Everything that came in while we weren't looking: knocks left in our mailbox, answers left
/// there, and answers from PCs we can still ask directly. Returns how many friends that made.
pub async fn collect(app: &AppHandle) -> Result<usize, String> {
    let from_mail = read_the_mailbox(app).await;
    let asked = ask_who_said_yes(app).await?;
    Ok(from_mail + asked)
}

/// Opens what the directory was holding for us. Each envelope was sealed to this PC's key before
/// it was left, so nothing could read it on the way, and only what opens cleanly is acted on.
async fn read_the_mailbox(app: &AppHandle) -> usize {
    let settings = app.state::<SettingsStore>().get(app);
    if settings.mail_key.is_empty() {
        return 0;
    }
    let waiting = match phonebook::collect_mail(&settings.client_id, &settings.phonebook_secret).await {
        Ok(waiting) => waiting,
        Err(e) => {
            debug_log!("couldn't collect the mailbox: {e}");
            return 0;
        }
    };
    if waiting.is_empty() {
        return 0;
    }

    let mut handled = Vec::new();
    let mut added = 0;
    let mut knocks = 0;
    for one in &waiting {
        match mail::open(&settings.mail_key, &one.envelope) {
            Ok((_, plain)) => {
                match serde_json::from_slice::<serde_json::Value>(&plain) {
                    Ok(message) => match message.get("kind").and_then(|k| k.as_str()) {
                        Some("knock") => {
                            if took_a_knock(app, &message) {
                                knocks += 1;
                            }
                            handled.push(one.mid.clone());
                        }
                        Some("yes") => {
                            if took_an_answer(app, &message).await {
                                added += 1;
                            }
                            handled.push(one.mid.clone());
                        }
                        _ => handled.push(one.mid.clone()),
                    },
                    // Opened but not something we understand: a newer GetRekt, most likely.
                    Err(_) => handled.push(one.mid.clone()),
                }
            }
            // Not for us, or damaged. Dropping it is right either way: nobody else can open it.
            Err(e) => {
                crate::logs::warn(format!("a message in our mailbox wouldn't open: {e}"));
                handled.push(one.mid.clone());
            }
        }
    }

    let _ = phonebook::clear_mail(&settings.client_id, &settings.phonebook_secret, &handled).await;
    if knocks > 0 || added > 0 {
        crate::logs::info(format!("mailbox: {knocks} request(s) waiting, {added} friend(s) added"));
        let _ = app.emit(CHANGED_EVENT, ());
    }
    added
}

/// A knock somebody left while we were off. Same shape as one that arrived over the wire.
fn took_a_knock(app: &AppHandle, message: &serde_json::Value) -> bool {
    let text = |field: &str| message.get(field).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let request = Request {
        id: text("id").chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect(),
        name: text("name").chars().take(40).collect(),
        handle: text("handle").chars().take(30).collect(),
        url: text("url").chars().take(200).collect(),
        key: text("key").chars().filter(|c| c.is_ascii_alphanumeric()).take(64).collect(),
        at: now(),
    };
    if request.id.is_empty() || request.url.is_empty() || request.key.is_empty() {
        return false;
    }
    // Somebody we already have is a knock that crossed with an answer; nothing to show.
    if app.state::<SettingsStore>().get(app).friends.iter().any(|friend| friend.id == request.id) {
        return false;
    }
    knocked(app, request).is_ok()
}

/// Somebody said yes while we were away, and left their key for us.
async fn took_an_answer(app: &AppHandle, message: &serde_json::Value) -> bool {
    let text = |field: &str| message.get(field).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let (id, key) = (text("id"), text("key"));
    if id.is_empty() || key.is_empty() {
        return false;
    }
    // Only from somebody we actually knocked on: an answer nobody asked for isn't an answer.
    let book = load(app);
    let Some(sent) = book.sent.iter().find(|one| one.id == id).cloned() else { return false };

    // Their address may have moved since they wrote; the directory knows better than the letter.
    let url = match phonebook::address_of(&id).await {
        Ok(Some(moved)) => moved,
        _ => match text("url").is_empty() {
            false => text("url"),
            true => sent.url.clone(),
        },
    };
    if url.is_empty() {
        return false;
    }
    let name = match text("name").is_empty() {
        false => text("name"),
        true => sent.handle.clone(),
    };

    let store_handle = app.state::<SettingsStore>();
    let mut settings = store_handle.get(app);
    settings.friends.retain(|friend| friend.id != id);
    settings.friends.push(Friend { id: id.clone(), name, base_url: url, key });
    if store_handle.set(app, settings).is_err() {
        return false;
    }

    let mut book = load(app);
    book.sent.retain(|one| one.id != id);
    let _ = store(app, book);
    crate::logs::info(format!("{} said yes", sent.handle));
    true
}

/// Asks each PC we've knocked on how it went, for the ones still reachable directly.
async fn ask_who_said_yes(app: &AppHandle) -> Result<usize, String> {
    let book = load(app);
    if book.sent.is_empty() {
        return Ok(0);
    }
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build().map_err(|e| e.to_string())?;
    let me = phonebook::id_for(&app.state::<SettingsStore>().get(app).client_id);

    let mut added = 0;
    for sent in book.sent.clone() {
        // Their address changes every time their PC restarts, so look again before giving up.
        let url = match phonebook::address_of(&sent.id).await {
            Ok(Some(moved)) => moved,
            _ => sent.url.clone(),
        };
        let asked = client.get(format!("{}/api/friends/state?id={me}", url.trim_end_matches('/'))).send().await;
        let Ok(response) = asked else { continue };
        let Ok(answer) = response.json::<serde_json::Value>().await else { continue };
        if answer.get("state").and_then(|s| s.as_str()) != Some("accepted") {
            continue;
        }
        let (Some(id), Some(key)) = (
            answer.get("id").and_then(|v| v.as_str()).map(str::to_string),
            answer.get("key").and_then(|v| v.as_str()).map(str::to_string),
        ) else {
            continue;
        };
        let name = answer.get("name").and_then(|v| v.as_str()).unwrap_or(&sent.handle).to_string();

        let store_handle = app.state::<SettingsStore>();
        let mut settings = store_handle.get(app);
        settings.friends.retain(|friend| friend.id != id);
        settings.friends.push(Friend { id, name, base_url: url, key });
        store_handle.set(app, settings)?;

        let mut book = load(app);
        book.sent.retain(|one| one.id != sent.id);
        store(app, book)?;
        crate::logs::info(format!("{} said yes", sent.handle));
        added += 1;
    }
    Ok(added)
}

// ---------------------------------------------------------------------------------------------
// Having a name of our own
// ---------------------------------------------------------------------------------------------

/// Takes a name for this PC. The directory hands out the number, so the first Jeay is Jeay#01.
///
/// The recovery code is made here and kept with the settings, because its whole job is to be read
/// off this screen and typed into another PC later. Only its hash ever leaves.
pub async fn claim_name(app: &AppHandle, wanted: Option<String>) -> Result<String, String> {
    let settings = app.state::<SettingsStore>().get(app);
    let name = match &wanted {
        Some(asked) => Handle::parse(asked).map(|h| h.name).unwrap_or_else(|| Handle::from_display_name(asked)),
        None => Handle::from_display_name(&settings.display_name),
    };
    let code = match settings.handle_recovery.is_empty() {
        true => phonebook::new_recovery_code(),
        false => settings.handle_recovery.clone(),
    };

    let taken = phonebook::claim(&name, &settings.client_id, &settings.phonebook_secret, &code)
        .await
        .map_err(|e| format!("Couldn't reach the directory: {e}"))?;

    let store_handle = app.state::<SettingsStore>();
    let mut settings = store_handle.get(app);
    settings.handle = taken.clone();
    settings.handle_recovery = code;
    store_handle.set(app, settings)?;
    crate::logs::info(format!("this PC goes by {taken}"));
    Ok(taken)
}

/// Moves a name from another PC onto this one, which is what the recovery code is for.
pub async fn recover_name(app: &AppHandle, typed: &str, code: &str) -> Result<String, String> {
    let handle = Handle::parse(typed).ok_or("A name looks like Jeay#01")?;
    let settings = app.state::<SettingsStore>().get(app);
    let moved = phonebook::recover(&handle, &settings.client_id, &settings.phonebook_secret, code)
        .await
        .map_err(|e| format!("Couldn't reach the directory: {e}"))?;
    if !moved {
        return Err("That code doesn't match that name".into());
    }

    let store_handle = app.state::<SettingsStore>();
    let mut settings = store_handle.get(app);
    settings.handle = handle.to_string();
    settings.handle_recovery = code.trim().to_uppercase();
    store_handle.set(app, settings)?;
    crate::logs::info(format!("{handle} moved to this PC"));
    Ok(handle.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_survives_a_round_trip() {
        let book = Book {
            waiting: vec![Request {
                id: "abc123".into(),
                name: "Jeay".into(),
                handle: "jeay#1123".into(),
                url: "https://example.invalid".into(),
                key: "secret".into(),
                at: 1,
            }],
            sent: vec![Sent { id: "def456".into(), handle: "arin#4242".into(), url: "https://example.invalid".into(), at: 2 }],
            accepted: vec!["ghi789".into()],
        };
        let json = serde_json::to_string(&book).unwrap();
        let back: Book = serde_json::from_str(&json).unwrap();
        assert_eq!(back.waiting.len(), 1);
        assert_eq!(back.sent[0].handle, "arin#4242");
        assert_eq!(back.accepted, vec!["ghi789".to_string()]);
    }

    /// The number comes from the directory now, so what matters here is that a name reads back
    /// the way somebody would type it at a friend.
    #[test]
    fn the_first_of_a_name_reads_as_hash_oh_one() {
        let handle = crate::share::phonebook::Handle::parse("Jeay#01").expect("a name with a number");
        assert_eq!(handle.to_string(), "jeay#01");
    }
}
