use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Result, SBridgeError};

/// Supported device platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DevicePlatform {
    Linux,
    Windows,
    Android,
    Unknown,
}

impl std::fmt::Display for DevicePlatform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Linux => write!(f, "linux"),
            Self::Windows => write!(f, "windows"),
            Self::Android => write!(f, "android"),
            Self::Unknown => write!(f, "unknown"),
        }
    }
}

/// Returns the platform detected at compile time.
pub fn current_platform() -> DevicePlatform {
    if cfg!(target_os = "android") {
        DevicePlatform::Android
    } else if cfg!(target_os = "linux") {
        DevicePlatform::Linux
    } else if cfg!(target_os = "windows") {
        DevicePlatform::Windows
    } else {
        DevicePlatform::Unknown
    }
}

/// Returns a best-effort local device name from environment variables or `/etc/hostname`.
pub fn local_hostname() -> String {
    if let Ok(name) = std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")) {
        let trimmed = name.trim();
        if !trimmed.is_empty() && trimmed != "localhost" {
            return trimmed.to_string();
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = name.trim();
        if !trimmed.is_empty() && trimmed != "localhost" {
            return trimmed.to_string();
        }
    }
    "sbridge-device".to_string()
}

/// Public identity of a device on the local network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceIdentity {
    pub id: Uuid,
    pub name: String,
    pub platform: DevicePlatform,
    #[serde(default)]
    pub public_key_hex: String,
}

impl DeviceIdentity {
    /// Creates an ephemeral device identity without a persistent signing key.
    pub fn new(name: impl Into<String>, platform: DevicePlatform) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            platform,
            public_key_hex: String::new(),
        }
    }

    /// Returns a short human-readable fingerprint derived from the public key (or UUID).
    pub fn short_fingerprint(&self) -> String {
        let source = if self.public_key_hex.len() >= 8 {
            self.public_key_hex.as_str()
        } else {
            return format_fingerprint(&self.id.simple().to_string());
        };
        format_fingerprint(source)
    }
}

fn format_fingerprint(hex_str: &str) -> String {
    format!("{}-{}", &hex_str[0..4], &hex_str[4..8]).to_uppercase()
}

/// Local device identity backed by a persistent Ed25519 signing key.
#[derive(Clone)]
pub struct LocalIdentity {
    pub device: DeviceIdentity,
    signing_key: SigningKey,
}

impl LocalIdentity {
    /// Generates a new random `LocalIdentity`.
    pub fn generate(name: impl Into<String>, platform: DevicePlatform) -> Result<Self> {
        let mut secret = [0u8; 32];
        getrandom::getrandom(&mut secret)
            .map_err(|e| SBridgeError::Auth(format!("failed to generate keypair: {e}")))?;
        Ok(Self::from_parts(Uuid::new_v4(), name.into(), platform, secret))
    }

    /// Reconstructs a `LocalIdentity` from persisted parts.
    pub fn from_parts(
        id: Uuid,
        name: String,
        platform: DevicePlatform,
        secret_bytes: [u8; 32],
    ) -> Self {
        let signing_key = SigningKey::from_bytes(&secret_bytes);
        let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
        Self {
            device: DeviceIdentity {
                id,
                name,
                platform,
                public_key_hex,
            },
            signing_key,
        }
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    /// Signs a mutual-authentication challenge binding the peer's nonce and both device IDs.
    pub fn sign_auth_challenge(&self, peer_nonce_hex: &str, peer_id: Uuid) -> String {
        let msg = auth_transcript(peer_nonce_hex, peer_id, self.device.id);
        let sig: Signature = self.signing_key.sign(&msg);
        hex::encode(sig.to_bytes())
    }

    /// Signs an arbitrary message with this device's Ed25519 identity key.
    pub fn sign_message(&self, msg: &[u8]) -> String {
        let sig: Signature = self.signing_key.sign(msg);
        hex::encode(sig.to_bytes())
    }

    /// Derives a symmetric 32-byte E2E key with a paired peer via Ed25519→X25519 DH + BLAKE3.
    pub fn derive_push_e2e_key(&self, peer_public_key_hex: &str) -> Result<[u8; 32]> {
        let pub_bytes = hex::decode(peer_public_key_hex.trim())
            .map_err(|e| SBridgeError::Auth(format!("invalid peer public key hex: {e}")))?;
        let pub_arr: [u8; 32] = pub_bytes
            .try_into()
            .map_err(|_| SBridgeError::Auth("peer public key must be 32 bytes".into()))?;
        let peer_vk = VerifyingKey::from_bytes(&pub_arr)
            .map_err(|e| SBridgeError::Auth(format!("invalid Ed25519 public key: {e}")))?;

        let shared = peer_vk
            .to_montgomery()
            .mul_clamped(self.signing_key.to_scalar_bytes());

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"sbridge-fcm-e2e-v2\0");
        hasher.update(shared.as_bytes());
        Ok(*hasher.finalize().as_bytes())
    }
}

/// Verifies a peer's Ed25519 authentication signature against its advertised public key.
pub fn verify_auth_challenge(
    peer: &DeviceIdentity,
    local_nonce_hex: &str,
    local_id: Uuid,
    signature_hex: &str,
) -> Result<()> {
    let pub_bytes = hex::decode(&peer.public_key_hex)
        .map_err(|e| SBridgeError::Auth(format!("invalid peer public key hex: {e}")))?;
    let pub_arr: [u8; 32] = pub_bytes
        .try_into()
        .map_err(|_| SBridgeError::Auth("peer public key must be 32 bytes".into()))?;
    let verifying_key = VerifyingKey::from_bytes(&pub_arr)
        .map_err(|e| SBridgeError::Auth(format!("invalid Ed25519 public key: {e}")))?;

    let sig_bytes = hex::decode(signature_hex)
        .map_err(|e| SBridgeError::Auth(format!("invalid signature hex: {e}")))?;
    let sig = Signature::from_slice(&sig_bytes)
        .map_err(|e| SBridgeError::Auth(format!("invalid Ed25519 signature: {e}")))?;

    let msg = auth_transcript(local_nonce_hex, local_id, peer.id);
    verifying_key
        .verify(&msg, &sig)
        .map_err(|_| SBridgeError::Auth(format!("authentication failed for peer '{}'", peer.name)))
}

/// Generates a random 32-byte nonce encoded as hex.
pub fn random_nonce_hex() -> Result<String> {
    let mut nonce = [0u8; 32];
    getrandom::getrandom(&mut nonce)
        .map_err(|e| SBridgeError::Auth(format!("failed to generate nonce: {e}")))?;
    Ok(hex::encode(nonce))
}

fn auth_transcript(nonce_hex: &str, challenger_id: Uuid, responder_id: Uuid) -> Vec<u8> {
    format!("sbridge-auth-v1:{nonce_hex}:{challenger_id}:{responder_id}").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_fingerprint_format() {
        let id = Uuid::parse_str("a1b2c3d4-e5f6-4789-abcd-0123456789ef").unwrap();
        let device = DeviceIdentity {
            id,
            name: "test-pc".to_string(),
            platform: DevicePlatform::Linux,
            public_key_hex: String::new(),
        };
        assert_eq!(device.short_fingerprint(), "A1B2-C3D4");
    }

    #[test]
    fn mutual_auth_sign_and_verify() {
        let alice = LocalIdentity::generate("alice", DevicePlatform::Linux).unwrap();
        let bob = LocalIdentity::generate("bob", DevicePlatform::Android).unwrap();
        let nonce = random_nonce_hex().unwrap();

        let sig = bob.sign_auth_challenge(&nonce, alice.device.id);
        verify_auth_challenge(&bob.device, &nonce, alice.device.id, &sig).unwrap();

        // Wrong nonce must fail
        assert!(verify_auth_challenge(&bob.device, "0000", alice.device.id, &sig).is_err());
    }

    #[test]
    fn x25519_push_e2e_key_is_symmetric_and_unique_per_pair() {
        let alice = LocalIdentity::generate("alice", DevicePlatform::Linux).unwrap();
        let bob = LocalIdentity::generate("bob", DevicePlatform::Android).unwrap();
        let carol = LocalIdentity::generate("carol", DevicePlatform::Windows).unwrap();

        let ab = alice.derive_push_e2e_key(&bob.device.public_key_hex).unwrap();
        let ba = bob.derive_push_e2e_key(&alice.device.public_key_hex).unwrap();
        let ac = alice.derive_push_e2e_key(&carol.device.public_key_hex).unwrap();

        assert_eq!(ab, ba);
        assert_ne!(ab, ac);
    }
}
