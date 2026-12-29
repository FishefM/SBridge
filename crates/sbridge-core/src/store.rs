use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Result, SBridgeError};
use crate::identity::{DeviceIdentity, DevicePlatform, LocalIdentity};

const IDENTITY_FILE: &str = "identity.json";
const TRUSTED_PEERS_FILE: &str = "trusted_peers.json";

#[derive(Debug, Serialize, Deserialize)]
struct PersistedIdentity {
    id: Uuid,
    name: String,
    platform: DevicePlatform,
    secret_key_hex: String,
}

/// A permanently paired peer device trusted for bidirectional transfers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedPeer {
    pub id: Uuid,
    pub name: String,
    pub platform: DevicePlatform,
    pub public_key_hex: String,
    pub paired_at_unix: u64,
    #[serde(default)]
    pub addrs: Vec<String>,
}

/// Persistent store of paired devices (`trusted_peers.json`).
#[derive(Debug, Clone, Default)]
pub struct TrustedPeerStore {
    path: PathBuf,
    peers: Vec<TrustedPeer>,
}

impl TrustedPeerStore {
    /// Loads `trusted_peers.json` from `dir`, or initializes an empty store if missing.
    pub fn load(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(TRUSTED_PEERS_FILE);
        if !path.exists() {
            return Ok(Self {
                path,
                peers: Vec::new(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let peers: Vec<TrustedPeer> = serde_json::from_str(&raw)?;
        Ok(Self { path, peers })
    }

    pub fn list(&self) -> &[TrustedPeer] {
        &self.peers
    }

    /// Returns `true` if a peer with matching `id` and `public_key_hex` is already paired.
    pub fn is_trusted(&self, id: Uuid, public_key_hex: &str) -> bool {
        !public_key_hex.is_empty()
            && self
                .peers
                .iter()
                .any(|p| p.id == id && p.public_key_hex == public_key_hex)
    }

    /// Adds or updates a paired peer and persists the store to disk.
    pub fn trust_peer(&mut self, peer: &DeviceIdentity) -> Result<()> {
        if peer.public_key_hex.is_empty() {
            return Err(SBridgeError::Auth(
                "cannot trust peer without a public key".into(),
            ));
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        if let Some(existing) = self.peers.iter_mut().find(|p| p.id == peer.id) {
            existing.name = peer.name.clone();
            existing.platform = peer.platform;
            existing.public_key_hex = peer.public_key_hex.clone();
        } else {
            self.peers.push(TrustedPeer {
                id: peer.id,
                name: peer.name.clone(),
                platform: peer.platform,
                public_key_hex: peer.public_key_hex.clone(),
                paired_at_unix: now,
                addrs: Vec::new(),
            });
        }
        self.save()
    }

    /// Merges discovered or advertised IP addresses into an existing trusted peer.
    pub fn update_peer_addrs(&mut self, id: Uuid, new_addrs: &[String]) -> Result<()> {
        if new_addrs.is_empty() {
            return Ok(());
        }
        let Some(existing) = self.peers.iter_mut().find(|p| p.id == id) else {
            return Ok(());
        };
        let mut changed = false;
        for addr in new_addrs {
            if !addr.is_empty() && !existing.addrs.iter().any(|a| a == addr) {
                existing.addrs.push(addr.clone());
                changed = true;
            }
        }
        if existing.addrs.len() > 8 {
            let excess = existing.addrs.len() - 8;
            existing.addrs.drain(0..excess);
            changed = true;
        }
        if changed {
            self.save()?;
        }
        Ok(())
    }

    /// Removes a paired peer by name (case-insensitive) or UUID string.
    pub fn remove_by_name_or_id(&mut self, query: &str) -> Result<Option<TrustedPeer>> {
        let parsed_uuid = Uuid::parse_str(query).ok();
        let idx = self.peers.iter().position(|p| {
            Some(p.id) == parsed_uuid || p.name.eq_ignore_ascii_case(query)
        });
        let removed = idx.map(|i| self.peers.remove(i));
        if removed.is_some() {
            self.save()?;
        }
        Ok(removed)
    }

    fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.peers)?;
        fs::write(&self.path, json)?;
        Ok(())
    }
}

/// Returns the default per-user configuration directory for SBridge.
pub fn default_data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("sbridge");
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("sbridge");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("sbridge");
        }
    }
    PathBuf::from(".sbridge")
}

/// Persists `LocalIdentity` to `dir/identity.json` with restrictive permissions on Unix.
pub fn save_identity(dir: &Path, local: &LocalIdentity) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(IDENTITY_FILE);
    let persisted = PersistedIdentity {
        id: local.device.id,
        name: local.device.name.clone(),
        platform: local.device.platform,
        secret_key_hex: hex::encode(local.secret_bytes()),
    };
    let json = serde_json::to_string_pretty(&persisted)?;
    fs::write(&path, json)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

/// Loads the persistent `LocalIdentity` from `dir/identity.json` or creates a new one.
pub fn load_or_create_identity(
    dir: &Path,
    default_name: &str,
    platform: DevicePlatform,
) -> Result<LocalIdentity> {
    fs::create_dir_all(dir)?;
    let path = dir.join(IDENTITY_FILE);
    if path.exists() {
        let raw = fs::read_to_string(&path)?;
        let saved: PersistedIdentity = serde_json::from_str(&raw)?;
        let secret_bytes = hex::decode(&saved.secret_key_hex)
            .map_err(|e| SBridgeError::Auth(format!("corrupt identity key: {e}")))?;
        let secret_arr: [u8; 32] = secret_bytes
            .try_into()
            .map_err(|_| SBridgeError::Auth("identity key must be 32 bytes".into()))?;
        return Ok(LocalIdentity::from_parts(
            saved.id,
            saved.name,
            platform,
            secret_arr,
        ));
    }

    let local = LocalIdentity::generate(default_name, platform)?;
    save_identity(dir, &local)?;
    Ok(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_trusted_store_persist() {
        let dir = std::env::temp_dir().join(format!("sbridge-store-{}", Uuid::new_v4()));
        let first = load_or_create_identity(&dir, "my-pc", DevicePlatform::Linux).unwrap();
        let second = load_or_create_identity(&dir, "my-pc", DevicePlatform::Linux).unwrap();
        assert_eq!(first.device, second.device);

        let peer = LocalIdentity::generate("my-phone", DevicePlatform::Android).unwrap();
        let mut store = TrustedPeerStore::load(&dir).unwrap();
        assert!(!store.is_trusted(peer.device.id, &peer.device.public_key_hex));

        store.trust_peer(&peer.device).unwrap();

        let reloaded = TrustedPeerStore::load(&dir).unwrap();
        assert!(reloaded.is_trusted(peer.device.id, &peer.device.public_key_hex));

        let _ = fs::remove_dir_all(&dir);
    }
}
