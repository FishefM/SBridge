use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use uuid::Uuid;

use crate::error::{Result, SBridgeError};
use crate::identity::{DeviceIdentity, DevicePlatform};
use crate::protocol::MDNS_SERVICE_TYPE;

/// Discovered peer on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerInfo {
    pub id: Uuid,
    pub name: String,
    pub platform: DevicePlatform,
    pub addrs: Vec<IpAddr>,
    pub port: u16,
}

/// Active mDNS advertisement handle. Shuts down the daemon when dropped.
pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    /// Registers the local device as an SBridge mDNS service on `port`.
    pub fn register(identity: &DeviceIdentity, port: u16) -> Result<Self> {
        let daemon = ServiceDaemon::new()
            .map_err(|e| SBridgeError::Discovery(format!("failed to start mDNS daemon: {e}")))?;

        let instance_name = format!("sbridge-{}", identity.short_fingerprint());
        let host_label = format!("{}.local.", instance_name);

        let id_str = identity.id.to_string();
        let platform_str = identity.platform.to_string();
        let properties = [
            ("id", id_str.as_str()),
            ("name", identity.name.as_str()),
            ("platform", platform_str.as_str()),
            ("v", "1"),
        ];

        let service_info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance_name,
            &host_label,
            "",
            port,
            &properties[..],
        )
        .map_err(|e| SBridgeError::Discovery(format!("invalid mDNS service info: {e}")))?
        .enable_addr_auto();

        let fullname = service_info.get_fullname().to_string();
        daemon
            .register(service_info)
            .map_err(|e| SBridgeError::Discovery(format!("failed to register mDNS service: {e}")))?;

        Ok(Self { daemon, fullname })
    }

    /// Unregisters the service and stops the mDNS daemon.
    pub fn shutdown(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

/// Browses the local network for SBridge peers until `timeout` elapses.
pub fn discover_peers(local_id: Option<Uuid>, timeout: Duration) -> Result<Vec<PeerInfo>> {
    let daemon = ServiceDaemon::new()
        .map_err(|e| SBridgeError::Discovery(format!("failed to start mDNS daemon: {e}")))?;

    let receiver = daemon
        .browse(MDNS_SERVICE_TYPE)
        .map_err(|e| SBridgeError::Discovery(format!("failed to browse mDNS: {e}")))?;

    let mut peers: HashMap<Uuid, PeerInfo> = HashMap::new();
    let deadline = Instant::now() + timeout;

    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        match receiver.recv_timeout(remaining) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                if let Some(peer) = peer_from_resolved(&info) {
                    if Some(peer.id) != local_id {
                        peers
                            .entry(peer.id)
                            .and_modify(|existing| {
                                for ip in &peer.addrs {
                                    if !existing.addrs.contains(ip) {
                                        existing.addrs.push(*ip);
                                    }
                                }
                                existing.addrs.sort_by_key(|ip| match ip {
                                    IpAddr::V4(_) => 0,
                                    IpAddr::V6(_) => 1,
                                });
                                existing.port = peer.port;
                                if !peer.name.is_empty() {
                                    existing.name = peer.name.clone();
                                }
                            })
                            .or_insert(peer);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }

    let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
    let _ = daemon.shutdown();

    let mut list: Vec<PeerInfo> = peers.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

fn peer_from_resolved(info: &mdns_sd::ResolvedService) -> Option<PeerInfo> {
    let props = info.get_properties();
    let id_str = props.get_property_val_str("id")?;
    let id = Uuid::parse_str(id_str).ok()?;
    let name = props
        .get_property_val_str("name")
        .unwrap_or_else(|| info.get_fullname())
        .to_string();
    let platform = match props.get_property_val_str("platform") {
        Some("linux") => DevicePlatform::Linux,
        Some("windows") => DevicePlatform::Windows,
        Some("android") => DevicePlatform::Android,
        _ => DevicePlatform::Unknown,
    };

    let mut addrs: Vec<IpAddr> = Vec::new();
    for raw in info.get_addresses() {
        let ip = match raw.to_ip_addr() {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
            v4 => v4,
        };
        let usable = match ip {
            IpAddr::V4(v4) => !v4.is_loopback() && !v4.is_link_local() && !v4.is_unspecified(),
            IpAddr::V6(v6) => {
                !v6.is_loopback()
                    && !v6.is_unspecified()
                    && (v6.segments()[0] & 0xffc0) != 0xfe80
            }
        };
        if usable && !addrs.contains(&ip) {
            addrs.push(ip);
        }
    }
    addrs.sort_by_key(|ip| match ip {
        IpAddr::V4(_) => 0,
        IpAddr::V6(_) => 1,
    });

    if addrs.is_empty() {
        return None;
    }

    Some(PeerInfo {
        id,
        name,
        platform,
        addrs,
        port: info.get_port(),
    })
}
