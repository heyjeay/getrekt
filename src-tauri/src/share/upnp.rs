//! Asks the router to forward the sharing port to this PC, so friends outside the home network can
//! connect directly. Nothing is hosted anywhere else.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use igd_next::aio::tokio::{search_gateway, Tokio};
use igd_next::aio::Gateway;
use igd_next::{PortMappingProtocol, SearchOptions};
use serde::Serialize;

const LEASE_SECS: u32 = 60 * 60;
pub const RENEW_EVERY: Duration = Duration::from_secs(30 * 60);
const DESCRIPTION: &str = "GetRekt clip sharing";
/// A router that answers the search can still go quiet on what comes after. Without a limit on
/// every request, sharing would wait on it forever with nothing in the log.
const ROUTER_TIMEOUT: Duration = Duration::from_secs(10);

async fn within<T, E: std::fmt::Display>(what: &str, request: impl std::future::Future<Output = Result<T, E>>) -> Result<T, String> {
    match tokio::time::timeout(ROUTER_TIMEOUT, request).await {
        Ok(result) => result.map_err(|e| format!("{what}: {e}")),
        Err(_) => Err(format!("{what}: your router stopped answering")),
    }
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum UpnpState {
    Off,
    Working,
    Open { external_ip: String },
    Failed { message: String },
}

pub struct Mapping {
    gateway: Gateway<Tokio>,
    port: u16,
    local: SocketAddr,
    pub external_ip: IpAddr,
}

pub fn local_ip() -> Option<IpAddr> {
    local_ip_address::local_ip().ok()
}

/// 10/8, 172.16/12, 192.168/16 and carrier-grade NAT's 100.64/10: none of these are reachable from
/// the internet, so a router reporting one means the ISP has another NAT in front of it.
fn is_unroutable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_loopback() || v4.is_unspecified() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
    }
}

pub async fn open(port: u16) -> Result<Mapping, String> {
    let local_ip = local_ip().ok_or("Couldn't find this PC's network address")?;
    let options = SearchOptions { timeout: Some(Duration::from_secs(5)), ..Default::default() };
    let gateway = search_gateway(options)
        .await
        .map_err(|_| "Your router didn't answer. Turn on UPnP in its settings, or forward the port manually.".to_string())?;

    let local = SocketAddr::new(local_ip, port);
    within(
        &format!("Your router didn't open port {port}"),
        gateway.add_port(PortMappingProtocol::TCP, port, local, LEASE_SECS, DESCRIPTION),
    )
    .await?;

    let external_ip = within("Couldn't read your public address", gateway.get_external_ip()).await?;
    if is_unroutable(external_ip) {
        let _ = within("Closing the port again", gateway.remove_port(PortMappingProtocol::TCP, port)).await;
        return Err(format!(
            "Your internet provider shares one public address between customers ({external_ip}), so people \
             outside your network can't reach you. Friends on the same network still can."
        ));
    }
    Ok(Mapping { gateway, port, local, external_ip })
}

impl Mapping {
    pub async fn renew(&self) -> Result<(), String> {
        within("Renewing the port", self.gateway.add_port(PortMappingProtocol::TCP, self.port, self.local, LEASE_SECS, DESCRIPTION)).await
    }

    pub async fn close(self) {
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            self.gateway.remove_port(PortMappingProtocol::TCP, self.port),
        )
        .await;
    }
}
