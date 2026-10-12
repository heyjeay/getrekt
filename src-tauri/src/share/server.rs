//! The HTTP/WebSocket server that makes this PC the host for its own clips.
//!
//! - `GET /`                      watch page for browser viewers
//! - `GET /api/host`              who this is and which clips are posted
//! - `GET /api/clips/{id}/video`  the MP4, with range requests so viewers can seek
//! - `GET /api/clips/{id}/thumb`  thumbnail
//! - `GET /ws`                    replies, likes, typing and presence, stored on this PC
//!
//! Everything but the page and its assets needs the share key (`?k=`). Only posted clips are served.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;
use tower::ServiceExt;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeFile;

use super::thread::{self, Reply, Thread};
use crate::config::debug_log;
use crate::library::{self, RecordingMeta};
use crate::settings::SettingsStore;

const MAX_CONNECTIONS: usize = 64;
const MAX_MESSAGE_BYTES: usize = 8 * 1024;
/// Burst of 20 messages, refilling at 4 per second.
const BUCKET_SIZE: f64 = 20.0;
const BUCKET_REFILL_PER_SEC: f64 = 4.0;
const REPLY_GAP: Duration = Duration::from_millis(600);
const TYPING_GAP: Duration = Duration::from_millis(1500);

/// The built frontend. Debug builds read `../dist` from disk; release builds embed it.
#[derive(RustEmbed)]
#[folder = "../dist"]
struct Web;

pub struct Shared {
    pub app: AppHandle,
    pub key: RwLock<String>,
    rooms: Mutex<HashMap<String, HashMap<u64, Member>>>,
    threads: Mutex<HashMap<String, Thread>>,
    connections: AtomicUsize,
    next_connection: AtomicU64,
}

#[derive(Clone)]
struct Member {
    client_id: String,
    name: String,
    is_host: bool,
    tx: mpsc::Sender<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicClip {
    id: String,
    title: String,
    caption: String,
    created_at: i64,
    duration_ms: u64,
    width: u32,
    height: u32,
    source: String,
    is_game: bool,
    likes: usize,
    replies: usize,
    views: usize,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Incoming {
    Hello { client_id: String, name: String },
    Rename { name: String },
    Join { clip_id: String },
    Leave { clip_id: String },
    Reply { clip_id: String, body: String },
    Typing { clip_id: String },
    Like { clip_id: String, liked: bool },
}

impl Shared {
    pub fn new(app: AppHandle, key: String) -> Arc<Self> {
        Arc::new(Self {
            app,
            key: RwLock::new(key),
            rooms: Mutex::default(),
            threads: Mutex::default(),
            connections: AtomicUsize::new(0),
            next_connection: AtomicU64::new(1),
        })
    }

    fn authorized(&self, query: &HashMap<String, String>, headers: &HeaderMap) -> bool {
        let given = query
            .get("k")
            .map(String::as_str)
            .or_else(|| headers.get("x-getrekt-key").and_then(|v| v.to_str().ok()))
            .unwrap_or_default();
        let key = self.key.read().unwrap();
        // Constant-time: don't leak how much of a guessed key was right.
        given.len() == key.len() && given.bytes().zip(key.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }

    fn posted_clip(&self, id: &str) -> Option<RecordingMeta> {
        library::get(&self.app, id).ok().filter(|meta| meta.posted)
    }

    /// Whether friends are allowed in a room: posted clips and posted screenshots are. The host
    /// reaches their own either way, which is how a clip's own page opens before it's posted.
    fn room_allowed(&self, id: &str, is_host: bool) -> bool {
        match id.strip_prefix(thread::SHOT) {
            Some(share_id) => crate::screenshot::posted_by_share_id(&self.app, share_id).is_some(),
            None => library::get(&self.app, id).is_ok_and(|meta| meta.posted || is_host),
        }
    }

    /// Likes, replies and views for one room, from the copy in memory when somebody's in it.
    fn counts(&self, id: &str) -> (usize, usize, usize) {
        let tally = |t: &Thread| (t.likes.len(), t.replies.len(), t.viewers.len());
        let cached = self.threads.lock().unwrap().get(id).map(tally);
        cached.unwrap_or_else(|| tally(&thread::load(&self.app, id)))
    }

    fn with_thread<T>(&self, clip_id: &str, f: impl FnOnce(&mut Thread) -> T) -> T {
        let mut threads = self.threads.lock().unwrap();
        let thread = threads.entry(clip_id.to_string()).or_insert_with(|| thread::load(&self.app, clip_id));
        f(thread)
    }

    fn save_thread(&self, clip_id: &str) {
        let threads = self.threads.lock().unwrap();
        if let Some(thread) = threads.get(clip_id) {
            thread::save(&self.app, clip_id, thread);
        }
    }

    fn broadcast(&self, clip_id: &str, message: &serde_json::Value, except: Option<u64>) {
        let text = message.to_string();
        let rooms = self.rooms.lock().unwrap();
        for (id, member) in rooms.get(clip_id).into_iter().flatten() {
            if Some(*id) != except {
                // A viewer that can't keep up loses messages rather than growing memory without bound.
                let _ = member.tx.try_send(text.clone());
            }
        }
    }

    fn presence(&self, clip_id: &str) {
        let participants: Vec<_> = {
            let rooms = self.rooms.lock().unwrap();
            let mut seen = HashSet::new();
            rooms
                .get(clip_id)
                .into_iter()
                .flat_map(|members| members.values())
                .filter(|m| seen.insert(m.client_id.clone()))
                .map(|m| json!({ "clientId": m.client_id, "name": m.name, "isHost": m.is_host }))
                .collect()
        };
        self.broadcast(clip_id, &json!({ "type": "presence", "clipId": clip_id, "participants": participants }), None);
    }

    fn leave(&self, clip_id: &str, connection: u64) {
        let now_empty = {
            let mut rooms = self.rooms.lock().unwrap();
            let Some(members) = rooms.get_mut(clip_id) else { return };
            members.remove(&connection);
            let empty = members.is_empty();
            if empty {
                rooms.remove(clip_id);
            }
            empty
        };
        if now_empty {
            // Nobody is watching: drop the cached thread; it's already on disk.
            self.threads.lock().unwrap().remove(clip_id);
        } else {
            self.presence(clip_id);
        }
    }
}

pub fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/assets/{*path}", get(asset))
        .route("/api/host", get(host))
        // Knocking doesn't need the key: not having one is the whole reason to knock.
        .route("/api/friends/request", post(friend_request))
        .route("/api/friends/state", get(friend_state))
        .route("/api/clips/{id}/video", get(video))
        .route("/api/shots/{id}/image", get(shot_image))
        .route("/api/shots/{id}/thumb", get(shot_thumb))
        .route("/api/clips/{id}/thumb", get(thumb))
        .route("/ws", get(socket))
        // Friends' GetRekt apps fetch from a different origin; access is gated by the key, not origin.
        .layer(CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any))
        .with_state(shared)
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "This link is missing its key or it was reset." }))).into_response()
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "That clip isn't shared." }))).into_response()
}

fn embedded(path: &str, cache: &'static str) -> Response {
    match Web::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref().to_string()), (header::CACHE_CONTROL, cache.to_string())], file.data)
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not found. If you're developing, run `npm run build` to build the watch page.")
            .into_response(),
    }
}

async fn page() -> Response {
    embedded("watch.html", "no-cache")
}

async fn asset(Path(path): Path<String>) -> Response {
    // Hashed filenames, so they never change under the same name.
    embedded(&format!("assets/{path}"), "public, max-age=31536000, immutable")
}

async fn host(
    State(shared): State<Arc<Shared>>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if !shared.authorized(&query, &headers) {
        return unauthorized();
    }
    let settings = shared.app.state::<SettingsStore>().get(&shared.app);
    let clips: Vec<PublicClip> = library::list(&shared.app)
        .unwrap_or_default()
        .into_iter()
        .filter(|clip| clip.posted)
        .map(|clip| {
            let (likes, replies, views) = shared.counts(&clip.id);
            PublicClip {
                id: clip.id,
                title: clip.title,
                caption: clip.caption,
                created_at: clip.created_at,
                duration_ms: clip.duration_ms,
                width: clip.width,
                height: clip.height,
                source: clip.source,
                is_game: clip.is_game,
                likes,
                replies,
                views,
            }
        })
        .collect();
    // Screenshots somebody has put in their feed, described the same way clips are.
    let shots: Vec<serde_json::Value> = crate::screenshot::posted_shots(&shared.app)
        .into_iter()
        .map(|shot| {
            // Screenshots have likes and replies the same as clips; their room is `s:<share id>`.
            let (likes, replies, views) = shared.counts(&format!("{}{}", thread::SHOT, shot.share_id));
            json!({
                "id": shot.share_id,
                "app": shot.app,
                "title": shot.title,
                "caption": shot.caption,
                "width": shot.width,
                "height": shot.height,
                "createdAt": shot.taken_at,
                "likes": likes,
                "replies": replies,
                "views": views,
            })
        })
        .collect();

    Json(json!({
        "id": settings.client_id,
        "name": settings.display_name,
        "clips": clips,
        "shots": shots,
        "activity": activity(&shared.app),
    }))
    .into_response()
}

/// What to tell friends we're up to: the game being played, and whether it's being recorded.
///
/// Only games are ever named, the same rule the Discord status follows — a window title can be a
/// browser tab or a private chat. Turning "Let friends see what you're playing" off sends nothing
/// at all rather than sending a blank, so there's nothing to read either way.
fn activity(app: &AppHandle) -> serde_json::Value {
    use crate::recorder::{Phase, Recorder};
    use crate::replay::ReplayService;

    if !app.state::<SettingsStore>().get(app).share_activity {
        return serde_json::Value::Null;
    }
    let named = |source: Option<(String, bool)>| -> Option<String> {
        source.filter(|(_, is_game)| *is_game).map(|(name, _)| name.trim().chars().take(60).collect())
    };
    let recorder = app.state::<Recorder>();
    let recording = matches!(recorder.status().phase, Phase::Recording);
    let playing = match recording {
        true => named(recorder.source()),
        false => named(app.state::<ReplayService>().source()),
    };
    json!({ "playing": playing, "recording": recording })
}

/// Somebody's GetRekt asking to be friends. No key needed — they haven't got one yet, which is
/// exactly what they're asking for. Nothing here grants anything: it shows up in the friends panel
/// and waits for a person to say yes.
async fn friend_request(State(shared): State<Arc<Shared>>, Json(body): Json<serde_json::Value>) -> Response {
    let text = |field: &str| body.get(field).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    let request = crate::friends::Request {
        id: text("id").chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect(),
        name: text("name").chars().take(40).collect(),
        handle: text("handle").chars().take(30).collect(),
        url: text("url").chars().take(200).collect(),
        key: text("key").chars().filter(|c| c.is_ascii_alphanumeric()).take(64).collect(),
        at: chrono::Utc::now().timestamp_millis(),
    };
    if request.id.is_empty() || request.url.is_empty() || request.key.is_empty() {
        // Worth a line: a knock that never lands is otherwise invisible at both ends, which is
        // exactly how adding by name came to look like it was failing on this side.
        let missing = if request.url.is_empty() { "no address to answer on" } else { "not enough to go on" };
        crate::logs::warn(format!("turned down a knock from {:?}: {missing}", request.handle));
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": missing }))).into_response();
    }
    match crate::friends::knocked(&shared.app, request) {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": e }))).into_response(),
    }
}

/// How a knock went, asked by the PC that made it. Our key only comes back after a yes.
async fn friend_state(State(shared): State<Arc<Shared>>, Query(query): Query<HashMap<String, String>>) -> Response {
    let id: String = query.get("id").cloned().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect();
    if id.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "Who's asking?" }))).into_response();
    }
    Json(crate::friends::answer_for(&shared.app, &id)).into_response()
}

/// A screenshot somebody put in their feed. Only posted ones resolve, and the id is never
/// treated as a path: it's matched against the posted list and nothing else.
async fn shot_image(
    State(shared): State<Arc<Shared>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    request: Request,
) -> Response {
    serve_shot(shared, id, query, request, false).await
}

async fn shot_thumb(
    State(shared): State<Arc<Shared>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    request: Request,
) -> Response {
    serve_shot(shared, id, query, request, true).await
}

async fn serve_shot(
    shared: Arc<Shared>,
    id: String,
    query: HashMap<String, String>,
    request: Request,
    small: bool,
) -> Response {
    if !shared.authorized(&query, request.headers()) {
        return unauthorized();
    }
    let Some(shot) = crate::screenshot::posted_by_share_id(&shared.app, &id) else { return not_found() };
    let path = match small && !shot.thumb_path.is_empty() {
        true => shot.thumb_path,
        false => shot.path,
    };
    match ServeFile::new(path).oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(_) => not_found(),
    }
}

/// Remote viewers only ever get posted clips. This app on the same PC may play any of its own clips
/// through here too: a real HTTP range server plays large videos far more smoothly than the webview's
/// custom file protocol.
async fn serve_file(
    shared: &Shared,
    id: &str,
    loopback: bool,
    which: fn(&std::path::PathBuf, &str) -> std::path::PathBuf,
    request: Request,
) -> Response {
    let allowed = if loopback { library::get(&shared.app, id).is_ok() } else { shared.posted_clip(id).is_some() };
    if !allowed {
        return not_found();
    }
    let Ok(dir) = library::recordings_dir(&shared.app) else { return not_found() };
    // ServeFile handles Range and conditional requests, which is what makes seeking work.
    match ServeFile::new(which(&dir, id)).oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(_) => not_found(),
    }
}

async fn video(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    request: Request,
) -> Response {
    if !shared.authorized(&query, request.headers()) {
        return unauthorized();
    }
    serve_file(&shared, &id, addr.ip().is_loopback(), library::video_path, request).await
}

async fn thumb(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    request: Request,
) -> Response {
    if !shared.authorized(&query, request.headers()) {
        return unauthorized();
    }
    serve_file(&shared, &id, addr.ip().is_loopback(), library::thumb_path, request).await
}

async fn socket(
    State(shared): State<Arc<Shared>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !shared.authorized(&query, &headers) {
        return unauthorized();
    }
    if shared.connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
        return (StatusCode::SERVICE_UNAVAILABLE, "Too many viewers right now").into_response();
    }
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |ws| session(shared, ws, addr.ip().is_loopback()))
}

struct Identity {
    client_id: String,
    name: String,
    is_host: bool,
}

async fn session(shared: Arc<Shared>, ws: WebSocket, loopback: bool) {
    shared.connections.fetch_add(1, Ordering::Relaxed);
    let connection = shared.next_connection.fetch_add(1, Ordering::Relaxed);
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::channel::<String>(128);

    let writer = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    let host_id = shared.app.state::<SettingsStore>().get(&shared.app).client_id;
    let mut identity: Option<Identity> = None;
    let mut joined: HashSet<String> = HashSet::new();
    let mut tokens = BUCKET_SIZE;
    let mut refilled = Instant::now();
    let mut last_reply = Instant::now() - REPLY_GAP;
    let mut last_typing = Instant::now() - TYPING_GAP;
    let reply_to = |tx: &mpsc::Sender<String>, value: serde_json::Value| {
        let _ = tx.try_send(value.to_string());
    };

    while let Some(Ok(message)) = stream.next().await {
        let text = match message {
            Message::Text(text) => text,
            Message::Close(_) => break,
            _ => continue,
        };

        tokens = (tokens + refilled.elapsed().as_secs_f64() * BUCKET_REFILL_PER_SEC).min(BUCKET_SIZE);
        refilled = Instant::now();
        if tokens < 1.0 {
            reply_to(&tx, json!({ "type": "error", "message": "Slow down a little." }));
            continue;
        }
        tokens -= 1.0;

        let Ok(incoming) = serde_json::from_str::<Incoming>(text.as_str()) else { continue };
        match incoming {
            Incoming::Hello { client_id, name } => {
                let client_id = thread::clean(&client_id, 64);
                let name = thread::clean(&name, thread::MAX_NAME);
                // Only this PC's own app, over loopback, is the host. A copied id from elsewhere isn't.
                let is_host = loopback && client_id == host_id;
                identity = Some(Identity {
                    name: if name.is_empty() { "Viewer".into() } else { name },
                    client_id,
                    is_host,
                });
                reply_to(&tx, json!({ "type": "welcome", "isHost": is_host }));
            }

            Incoming::Rename { name } => {
                let Some(me) = identity.as_mut() else { continue };
                let name = thread::clean(&name, thread::MAX_NAME);
                if name.is_empty() {
                    continue;
                }
                me.name = name.clone();
                {
                    let mut rooms = shared.rooms.lock().unwrap();
                    for clip in &joined {
                        if let Some(member) = rooms.get_mut(clip).and_then(|m| m.get_mut(&connection)) {
                            member.name = name.clone();
                        }
                    }
                }
                for clip in &joined {
                    shared.presence(clip);
                }
            }

            Incoming::Join { clip_id } => {
                let Some(me) = identity.as_ref() else { continue };
                if !shared.room_allowed(&clip_id, me.is_host) {
                    let what = if clip_id.starts_with(thread::SHOT) { "screenshot" } else { "clip" };
                    reply_to(&tx, json!({ "type": "error", "clipId": clip_id, "message": format!("That {what} isn't shared.") }));
                    continue;
                }
                shared.rooms.lock().unwrap().entry(clip_id.clone()).or_default().insert(
                    connection,
                    Member { client_id: me.client_id.clone(), name: me.name.clone(), is_host: me.is_host, tx: tx.clone() },
                );
                joined.insert(clip_id.clone());

                let (snapshot, counted) = shared.with_thread(&clip_id, |t| {
                    let counted = !me.is_host && t.viewers.insert(me.client_id.clone());
                    (
                        json!({
                            "type": "thread",
                            "clipId": clip_id,
                            "replies": t.replies,
                            "likes": t.likes.len(),
                            "liked": t.likes.contains(&me.client_id),
                            "views": t.viewers.len(),
                        }),
                        counted,
                    )
                });
                if counted {
                    shared.save_thread(&clip_id);
                }
                reply_to(&tx, snapshot);
                shared.presence(&clip_id);
            }

            Incoming::Leave { clip_id } => {
                if joined.remove(&clip_id) {
                    shared.leave(&clip_id, connection);
                }
            }

            Incoming::Reply { clip_id, body } => {
                let Some(me) = identity.as_ref() else { continue };
                if !joined.contains(&clip_id) || last_reply.elapsed() < REPLY_GAP {
                    continue;
                }
                let body = thread::clean(&body, thread::MAX_BODY);
                if body.is_empty() {
                    continue;
                }
                last_reply = Instant::now();
                let reply = Reply {
                    id: uuid::Uuid::new_v4().to_string(),
                    author_id: me.client_id.clone(),
                    author: me.name.clone(),
                    body,
                    sent_at: chrono::Utc::now().timestamp_millis(),
                    is_host: me.is_host,
                };
                let count = shared.with_thread(&clip_id, |t| {
                    t.push(reply.clone());
                    t.replies.len()
                });
                shared.save_thread(&clip_id);
                shared.broadcast(&clip_id, &json!({ "type": "reply", "clipId": clip_id, "reply": reply, "count": count }), None);
            }

            Incoming::Typing { clip_id } => {
                let Some(me) = identity.as_ref() else { continue };
                if !joined.contains(&clip_id) || last_typing.elapsed() < TYPING_GAP {
                    continue;
                }
                last_typing = Instant::now();
                shared.broadcast(
                    &clip_id,
                    &json!({ "type": "typing", "clipId": clip_id, "clientId": me.client_id, "name": me.name }),
                    Some(connection),
                );
            }

            Incoming::Like { clip_id, liked } => {
                let Some(me) = identity.as_ref() else { continue };
                if !joined.contains(&clip_id) {
                    continue;
                }
                let (changed, likes, views) = shared.with_thread(&clip_id, |t| {
                    let changed =
                        if liked { t.likes.insert(me.client_id.clone()) } else { t.likes.remove(&me.client_id) };
                    (changed, t.likes.len(), t.viewers.len())
                });
                if changed {
                    shared.save_thread(&clip_id);
                    shared.broadcast(&clip_id, &json!({ "type": "stats", "clipId": clip_id, "likes": likes, "views": views }), None);
                }
            }
        }
    }

    for clip in joined {
        shared.leave(&clip, connection);
    }
    drop(tx);
    writer.abort();
    shared.connections.fetch_sub(1, Ordering::Relaxed);
    debug_log!("share connection {connection} closed");
}
