use std::net::{IpAddr, SocketAddr};

use sbridge_core::{LocalIdentity, PeerInfo, DEFAULT_PORT};

/// Generates Tailscale MagicDNS-compatible hostname candidates from a device display name.
pub fn magicdns_candidates(name: &str) -> Vec<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut push_unique = |s: String| {
        if !s.is_empty() && !out.iter().any(|x| x == &s) {
            out.push(s);
        }
    };

    push_unique(trimmed.to_string());

    let lower = trimmed.to_lowercase();
    let stripped: String = lower
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                Some(c)
            } else if c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .collect();
    push_unique(stripped.trim_matches('-').to_string());

    let hyphenated: String = lower
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                Some(c)
            } else if c == ' ' || c == '_' {
                Some('-')
            } else {
                None
            }
        })
        .collect();
    push_unique(hyphenated.trim_matches('-').to_string());

    out
}

/// Resolves an IP, `IP:port`, hostname, or `hostname:port` (e.g. Tailscale MagicDNS) to a `SocketAddr`.
pub async fn resolve_target_addr(target: &str) -> Result<SocketAddr, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("La dirección o nombre de host está vacío".to_string());
    }
    if let Ok(sock) = trimmed.parse::<SocketAddr>() {
        return Ok(sock);
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, DEFAULT_PORT));
    }

    let host_port = if has_explicit_port(trimmed) {
        trimmed.to_string()
    } else {
        format!("{trimmed}:{DEFAULT_PORT}")
    };

    let addrs: Vec<SocketAddr> = tokio::net::lookup_host(&host_port)
        .await
        .map_err(|e| format!("No se pudo resolver '{trimmed}': {e}"))?
        .collect();

    addrs
        .iter()
        .find(|a| a.is_ipv4())
        .copied()
        .or_else(|| addrs.into_iter().next())
        .ok_or_else(|| format!("No se encontraron direcciones para '{trimmed}'"))
}

fn has_explicit_port(s: &str) -> bool {
    let Some((_, port_part)) = s.rsplit_once(':') else {
        return false;
    };
    let valid_host = !s.contains(']') || s.ends_with(&format!("]:{port_part}"));
    valid_host && port_part.parse::<u16>().is_ok()
}

/// Discovers online SBridge peers across Tailscale (desktop only).
pub async fn discover_tailscale_peers(local_identity: &LocalIdentity) -> Vec<PeerInfo> {
    #[cfg(target_os = "android")]
    {
        let _ = local_identity;
        Vec::new()
    }

    #[cfg(not(target_os = "android"))]
    {
        use std::time::Duration;
        use sbridge_core::probe_peer;

        let mut ts_cmd = tokio::process::Command::new("tailscale");
        ts_cmd.args(["status", "--json"]);
        #[cfg(target_os = "windows")]
        ts_cmd.creation_flags(0x08000000);

        let output = match tokio::time::timeout(
            Duration::from_millis(1200),
            ts_cmd.output(),
        )
        .await
        {
            Ok(Ok(out)) if out.status.success() => out.stdout,
            _ => return Vec::new(),
        };

        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output) else {
            return Vec::new();
        };
        let Some(peers_map) = json.get("Peer").and_then(|v| v.as_object()) else {
            return Vec::new();
        };

        let mut candidate_ips = Vec::new();
        for peer_val in peers_map.values() {
            let online = peer_val
                .get("Online")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !online {
                continue;
            }
            let Some(ips) = peer_val.get("TailscaleIPs").and_then(|v| v.as_array()) else {
                continue;
            };
            if let Some(ipv4) = ips
                .iter()
                .filter_map(|v| v.as_str())
                .filter_map(|s| s.parse::<IpAddr>().ok())
                .find(|ip| ip.is_ipv4())
            {
                candidate_ips.push(ipv4);
            }
        }

        let mut set = tokio::task::JoinSet::new();
        for ip in candidate_ips {
            let id_clone = local_identity.clone();
            set.spawn(async move {
                let sock = SocketAddr::new(ip, DEFAULT_PORT);
                probe_peer(sock, &id_clone, Duration::from_millis(500))
                    .await
                    .ok()
                    .map(|dev| PeerInfo {
                        id: dev.id,
                        name: dev.name,
                        platform: dev.platform,
                        addrs: vec![ip],
                        port: DEFAULT_PORT,
                    })
            });
        }

        let mut found = Vec::new();
        while let Some(res) = set.join_next().await {
            if let Ok(Some(peer)) = res {
                if peer.id != local_identity.device.id {
                    found.push(peer);
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn resolves_ip_without_port_to_default_port() {
        let addr = resolve_target_addr("100.64.0.10").await.unwrap();
        assert_eq!(addr, "100.64.0.10:53318".parse::<SocketAddr>().unwrap());
    }

    #[tokio::test]
    async fn resolves_ip_with_explicit_port() {
        let addr = resolve_target_addr("100.64.0.10:54000").await.unwrap();
        assert_eq!(addr, "100.64.0.10:54000".parse::<SocketAddr>().unwrap());
    }
}
