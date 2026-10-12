//! P2P clip sharing: this PC is the server. Posted clips, their replies and the watch page are
//! served straight from here to friends' GetRekt apps and to browser viewers. Nothing is hosted
//! anywhere else.
//!
//! The server always runs so this app can use the same reply channel as everyone else. With sharing
//! off it only listens on 127.0.0.1; with sharing on it listens on the network and asks the router
//! (UPnP) to forward the port.

pub mod phonebook;
mod server;
pub mod mail;
pub mod thread;
mod tunnel;
mod upnp;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use tunnel::TunnelState;
use upnp::{Mapping, UpnpState};

use crate::config::debug_log;
use crate::settings::SettingsStore;

pub const STATUS_EVENT: &str = "share://status";
/// If the preferred port is taken, try the next few.
const PORT_ATTEMPTS: u16 = 10;
/// Wait between attempts at the internet link, and how many times to bother.
const TUNNEL_RETRY: Duration = Duration::from_secs(15);
const TUNNEL_ATTEMPTS: u32 = 5;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ShareStatus {
    pub running: bool,
    pub sharing: bool,
    pub port: u16,
    pub key: String,
    pub client_id: String,
    pub name: String,
    /// How this app reaches its own server.
    pub local_url: Option<String>,
    /// Same Wi-Fi / network.
    pub lan_url: Option<String>,
    /// Anywhere on the internet, once UPnP has opened the port.
    pub public_url: Option<String>,
    /// The invite link that keeps working after a restart, once the phonebook knows where we are.
    pub durable_url: Option<String>,
    pub upnp: UpnpState,
    /// The fallback route in, for the routers UPnP can't talk to.
    pub tunnel: TunnelState,
    pub error: Option<String>,
}

struct Running {
    sharing: bool,
    /// The port settings asked for; the bound one may be later if that was taken.
    requested_port: u16,
    shared: Arc<server::Shared>,
    shutdown: oneshot::Sender<()>,
    server: JoinHandle<()>,
    upnp: Option<JoinHandle<()>>,
    mapping: Arc<tokio::sync::Mutex<Option<Mapping>>>,
}

#[derive(Default)]
pub struct ShareService {
    running: tokio::sync::Mutex<Option<Running>>,
    status: Mutex<Option<ShareStatus>>,
}

/// Where friends can reach this PC right now: the tunnel if there is one, else the address the
/// router hands out, else nothing, which means there's no point knocking on anyone's door yet.
pub fn public_url(app: &AppHandle) -> Option<String> {
    let status = app.state::<ShareService>().status(app);
    status.durable_url.or(status.public_url).or(status.lan_url)
}

impl ShareService {
    pub fn status(&self, app: &AppHandle) -> ShareStatus {
        self.status.lock().unwrap().clone().unwrap_or_else(|| {
            let settings = app.state::<SettingsStore>().get(app);
            ShareStatus {
                running: false,
                sharing: settings.sharing_enabled,
                port: settings.share_port,
                key: settings.share_key,
                client_id: settings.client_id,
                name: settings.display_name,
                local_url: None,
                lan_url: None,
                public_url: None,
                durable_url: None,
                upnp: UpnpState::Off,
                tunnel: TunnelState::Off,
                error: None,
            }
        })
    }

    fn publish(&self, app: &AppHandle, update: impl FnOnce(&mut ShareStatus)) {
        let mut status = self.status(app);
        update(&mut status);
        *self.status.lock().unwrap() = Some(status.clone());
        let _ = app.emit(STATUS_EVENT, status);
    }

    /// Brings the server in line with settings: starts it, restarts it when sharing or the port
    /// changed, or just swaps the key in place.
    pub async fn apply(&self, app: &AppHandle) -> ShareStatus {
        let settings = app.state::<SettingsStore>().get(app);
        let mut running = self.running.lock().await;

        if let Some(current) = running.as_ref() {
            if current.sharing == settings.sharing_enabled && current.requested_port == settings.share_port {
                *current.shared.key.write().unwrap() = settings.share_key.clone();
                self.publish(app, |s| {
                    s.key = settings.share_key.clone();
                    s.name = settings.display_name.clone();
                    s.client_id = settings.client_id.clone();
                });
                return self.status(app);
            }
        }
        if let Some(previous) = running.take() {
            stop(previous).await;
        }

        let bind_ip = if settings.sharing_enabled { IpAddr::V4(Ipv4Addr::UNSPECIFIED) } else { IpAddr::V4(Ipv4Addr::LOCALHOST) };
        let mut listener = None;
        let mut last_error = String::new();
        for offset in 0..PORT_ATTEMPTS {
            let port = settings.share_port.saturating_add(offset);
            match TcpListener::bind(SocketAddr::new(bind_ip, port)).await {
                Ok(l) => {
                    listener = Some((l, port));
                    break;
                }
                Err(e) => last_error = e.to_string(),
            }
        }
        let Some((listener, port)) = listener else {
            self.publish(app, |s| {
                s.running = false;
                s.error = Some(format!("Couldn't open a port for sharing: {last_error}"));
            });
            return self.status(app);
        };

        let shared = server::Shared::new(app.clone(), settings.share_key.clone());
        let (shutdown, shutdown_rx) = oneshot::channel();
        let router = server::router(shared.clone());
        let server = tauri::async_runtime::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let graceful = axum::serve(listener, service).with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            });
            if let Err(e) = graceful.await {
                debug_log!("share server stopped: {e}");
            }
        });
        debug_log!("share server on {bind_ip}:{port} (sharing: {})", settings.sharing_enabled);

        let lan_url = settings
            .sharing_enabled
            .then(upnp::local_ip)
            .flatten()
            .map(|ip| format!("http://{ip}:{port}"));
        self.publish(app, |s| {
            s.running = true;
            s.sharing = settings.sharing_enabled;
            s.port = port;
            s.key = settings.share_key.clone();
            s.client_id = settings.client_id.clone();
            s.name = settings.display_name.clone();
            s.local_url = Some(format!("http://127.0.0.1:{port}"));
            s.lan_url = lan_url;
            s.public_url = None;
            s.durable_url = None;
            s.upnp = if settings.sharing_enabled { UpnpState::Working } else { UpnpState::Off };
            s.tunnel = TunnelState::Off;
            s.error = None;
        });

        let mapping = Arc::new(tokio::sync::Mutex::new(None));
        let allow_tunnel = settings.tunnel_enabled;
        let upnp = settings.sharing_enabled.then(|| {
            let app = app.clone();
            let mapping = mapping.clone();
            tauri::async_runtime::spawn(async move { keep_reachable(app, port, mapping, allow_tunnel).await })
        });

        *running = Some(Running {
            sharing: settings.sharing_enabled,
            requested_port: settings.share_port,
            shared,
            shutdown,
            server,
            upnp,
            mapping,
        });
        self.status(app)
    }

    /// Closes the router port and stops serving. Called on quit so no mapping is left behind.
    pub async fn shutdown(&self) {
        if let Some(running) = self.running.lock().await.take() {
            stop(running).await;
        }
    }
}

/// Gets friends a way in. With "Reach friends anywhere" on, that's a Cloudflare tunnel: it works
/// from outside the home network and inside it alike, it's encrypted, and viewers never see the
/// home IP. A direct link through the router was tried first until the router in question said yes
/// and the link still didn't open from the same Wi-Fi (plenty of routers, eero among them, won't
/// loop a connection to their own public address back inside). The router is now only asked when
/// the tunnel is turned off, or can't start at all.
async fn keep_reachable(app: AppHandle, port: u16, slot: Arc<tokio::sync::Mutex<Option<Mapping>>>, allow_tunnel: bool) {
    if allow_tunnel {
        app.state::<ShareService>().publish(&app, |s| s.upnp = UpnpState::Off);
        keep_tunnel_open(app.clone(), port).await;
        crate::logs::warn("the internet link couldn't start; asking the router instead");
    }
    keep_router_open(app, port, slot).await;
}

/// The direct route: asks the router to forward the sharing port to this PC.
async fn keep_router_open(app: AppHandle, port: u16, slot: Arc<tokio::sync::Mutex<Option<Mapping>>>) {
    let service = app.state::<ShareService>();
    service.publish(&app, |s| s.upnp = UpnpState::Working);
    match upnp::open(port).await {
        Ok(mapping) => {
            let ip = mapping.external_ip.to_string();
            crate::logs::info(format!("reachable directly through the router on port {port} (may not open from this network itself)"));
            let direct = format!("http://{ip}:{port}");
            service.publish(&app, |s| {
                s.public_url = Some(direct.clone());
                s.upnp = UpnpState::Open { external_ip: ip.clone() };
            });
            *slot.lock().await = Some(mapping);
            announce(&app, direct.clone()).await;
            keep_mapping_open(app, slot, direct).await;
        }
        Err(message) => {
            crate::logs::warn(format!("upnp failed: {message}"));
            service.publish(&app, |s| s.upnp = UpnpState::Failed { message });
        }
    }
}

/// Keeps the router's promise from expiring, and the phonebook entry with it.
async fn keep_mapping_open(app: AppHandle, slot: Arc<tokio::sync::Mutex<Option<Mapping>>>, url: String) {
    let mut since_announced = Duration::ZERO;
    loop {
        tokio::time::sleep(upnp::RENEW_EVERY).await;
        if let Some(mapping) = slot.lock().await.as_ref() {
            if let Err(e) = mapping.renew().await {
                crate::logs::warn(format!("upnp renew failed: {e}"));
            }
        }
        since_announced += upnp::RENEW_EVERY;
        if since_announced >= phonebook::REFRESH_EVERY {
            since_announced = Duration::ZERO;
            announce(&app, url.clone()).await;
        }
    }
}

/// Puts this PC's current address in the phonebook, so links handed out before a restart still
/// reach it. A failure here only costs the durable link; the address itself still works.
async fn announce(app: &AppHandle, url: String) {
    let settings = app.state::<SettingsStore>().get(app);
    let service = app.state::<ShareService>();
    match phonebook::register(&settings.client_id, &settings.phonebook_secret, &url).await {
        Ok(()) => {
            let link = phonebook::link(&settings.client_id, &settings.share_key);
            service.publish(app, |s| s.durable_url = Some(link));
        }
        Err(e) => {
            crate::logs::warn(format!("couldn't publish this PC's address: {e}"));
            service.publish(app, |s| s.durable_url = None);
        }
    }
}

/// Runs cloudflared for as long as sharing is on. Dropping this task kills it with the child.
async fn keep_tunnel_open(app: AppHandle, port: u16) {
    let service = app.state::<ShareService>();
    let Ok(dir) = app.path().app_local_data_dir().map(|d| d.join("bin")) else {
        crate::logs::warn("no app folder to keep cloudflared in; the internet link is off");
        return;
    };

    service.publish(&app, |s| s.tunnel = TunnelState::Fetching);
    let exe = match tunnel::ensure_binary(&dir).await {
        Ok(exe) => exe,
        Err(e) => {
            crate::logs::warn(format!("couldn't fetch cloudflared: {e}"));
            service.publish(&app, |s| s.tunnel = TunnelState::Failed { message: e.to_string() });
            return;
        }
    };

    // Only failures to start count towards giving up. A link that ran and later dropped is
    // cloudflared's quick tunnels being what they are, and starting another is the normal course
    // of a long session: counting those would quietly leave a PC with no address for the rest of
    // the day, with its old one still in the phonebook for friends to fail against.
    let mut failures = 0;
    while failures < TUNNEL_ATTEMPTS {
        service.publish(&app, |s| s.tunnel = TunnelState::Starting);
        match tunnel::open(&exe, port).await {
            Ok(mut open) => {
                failures = 0;
                let url = open.url.clone();
                service.publish(&app, |s| {
                    s.tunnel = TunnelState::Open { url: url.clone() };
                    s.public_url = Some(url.clone());
                });
                announce(&app, url.clone()).await;
                // Back to the top if cloudflared exits: the new address goes to the phonebook, and
                // friends find it there without anyone re-sending a link.
                let mut refresh = tokio::time::interval(phonebook::REFRESH_EVERY);
                refresh.tick().await;
                loop {
                    tokio::select! {
                        _ = open.wait() => break,
                        _ = refresh.tick() => announce(&app, url.clone()).await,
                    }
                }
                crate::logs::warn("the internet link dropped; starting it again");
                service.publish(&app, |s| s.public_url = None);
            }
            Err(e) => {
                failures += 1;
                crate::logs::warn(format!("internet link failed ({failures}/{TUNNEL_ATTEMPTS}): {e}"));
                service.publish(&app, |s| s.tunnel = TunnelState::Failed { message: e.to_string() });
                tokio::time::sleep(TUNNEL_RETRY).await;
            }
        }
    }
    // Out of attempts: say so, rather than leaving the UI showing a link that isn't there.
    crate::logs::warn("gave up on the internet link; friends can't reach this PC until sharing is turned off and on");
    service.publish(&app, |s| {
        s.public_url = None;
        s.tunnel = TunnelState::Failed { message: "The internet link kept failing. Turn sharing off and on to try again.".into() };
    });
}

async fn stop(running: Running) {
    if let Some(task) = running.upnp {
        task.abort();
    }
    if let Some(mapping) = running.mapping.lock().await.take() {
        mapping.close().await;
    }
    let _ = running.shutdown.send(());
    // Open WebSockets can hold graceful shutdown; don't let them hold the app.
    let mut server = running.server;
    if tokio::time::timeout(Duration::from_secs(2), &mut server).await.is_err() {
        server.abort();
    }
}
