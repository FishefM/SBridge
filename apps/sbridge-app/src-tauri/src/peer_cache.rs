use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use sbridge_core::normalize_peer_ip;
use uuid::Uuid;

pub fn is_usable_addr(addr: &SocketAddr) -> bool {
    match normalize_peer_ip(addr.ip()) {
        IpAddr::V4(ip) => !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified(),
        IpAddr::V6(ip) => {
            !ip.is_loopback()
                && !ip.is_unspecified()
                // Link-local IPv6 (fe80::/10) without scope_id is not routable.
                && (ip.segments()[0] & 0xffc0) != 0xfe80
        }
    }
}

pub fn push_unique_addr(list: &mut Vec<SocketAddr>, addr: SocketAddr, prioritize: bool) {
    let addr = SocketAddr::new(normalize_peer_ip(addr.ip()), addr.port());
    if !is_usable_addr(&addr) {
        return;
    }
    if prioritize {
        list.retain(|a| *a != addr);
        list.insert(0, addr);
    } else if !list.contains(&addr) {
        list.push(addr);
    }
    // Keep IPv4 addresses ahead of IPv6 unless an IPv6 address was explicitly prioritized.
    if !prioritize {
        list.sort_by_key(|a| if a.is_ipv4() { 0 } else { 1 });
    }
    if list.len() > 8 {
        list.truncate(8);
    }
}

pub fn parse_peer_addrs_json(raw: &str) -> HashMap<Uuid, Vec<SocketAddr>> {
    if let Ok(mut multi) = serde_json::from_str::<HashMap<Uuid, Vec<SocketAddr>>>(raw) {
        for list in multi.values_mut() {
            let mut normalized = Vec::with_capacity(list.len());
            for addr in list.drain(..) {
                push_unique_addr(&mut normalized, addr, false);
            }
            *list = normalized;
        }
        return multi;
    }
    if let Ok(legacy) = serde_json::from_str::<HashMap<Uuid, SocketAddr>>(raw) {
        return legacy
            .into_iter()
            .filter_map(|(k, v)| {
                let norm = SocketAddr::new(normalize_peer_ip(v.ip()), v.port());
                is_usable_addr(&norm).then_some((k, vec![norm]))
            })
            .collect();
    }
    HashMap::new()
}

pub fn load_peer_addrs(data_dir: &Path) -> HashMap<Uuid, Vec<SocketAddr>> {
    let path = data_dir.join("peer_addrs.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    parse_peer_addrs_json(&raw)
}

pub fn save_peer_addrs(data_dir: &Path, addrs: &HashMap<Uuid, Vec<SocketAddr>>) {
    let path = data_dir.join("peer_addrs.json");
    if let Ok(json) = serde_json::to_string_pretty(addrs) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(not(target_os = "android"))]
pub fn record_peer_addr(data_dir: &Path, peer_id: Uuid, addr: SocketAddr) {
    let mut addrs = load_peer_addrs(data_dir);
    let entry = addrs.entry(peer_id).or_default();
    push_unique_addr(entry, addr, true);
    save_peer_addrs(data_dir, &addrs);
}
