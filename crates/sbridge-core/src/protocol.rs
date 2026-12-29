use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::DeviceIdentity;

/// Default TCP/QUIC port for SBridge LAN transfers.
pub const DEFAULT_PORT: u16 = 53318;

/// Default chunk size (256 KiB) for streaming file transfers.
pub const DEFAULT_CHUNK_SIZE: usize = 256 * 1024;

/// mDNS service type advertised on the local network.
pub const MDNS_SERVICE_TYPE: &str = "_sbridge._tcp.local.";

/// Metadata for a single file included in a transfer offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMetadata {
    /// Relative path or file name (normalized with `/`).
    pub relative_path: String,
    /// Total size in bytes.
    pub size: u64,
    /// Optional BLAKE3 hex digest computed ahead of time or after streaming.
    pub blake3_hex: Option<String>,
}

/// Priority level for push notifications across platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPriority {
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

impl NotificationPriority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" | "baja" | "silent" | "silenciosa" | "min" => Some(Self::Low),
            "normal" | "default" | "media" | "medium" => Some(Self::Normal),
            "high" | "alta" | "important" | "importante" => Some(Self::High),
            "urgent" | "urgente" | "critical" | "critica" | "crítica" | "max" => {
                Some(Self::Urgent)
            }
            _ => None,
        }
    }
}

/// Control messages exchanged between sender and receiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Hello {
        device: DeviceIdentity,
        nonce_hex: String,
        protocol_version: u16,
        #[serde(default)]
        addrs: Vec<String>,
    },
    HelloAck {
        signature_hex: String,
    },
    PairRequest,
    PairAccept,
    PairReject {
        reason: Option<String>,
    },
    TransferOffer {
        transfer_id: Uuid,
        files: Vec<FileMetadata>,
        total_bytes: u64,
    },
    TransferAccept {
        transfer_id: Uuid,
        paired: bool,
    },
    TransferReject {
        transfer_id: Uuid,
        reason: Option<String>,
    },
    FileHash {
        transfer_id: Uuid,
        relative_path: String,
        blake3_hex: String,
    },
    TransferComplete {
        transfer_id: Uuid,
    },
    Cancel {
        transfer_id: Uuid,
    },
    ClipboardPush {
        text: String,
    },
    ClipboardImagePush {
        mime: String,
        data_base64: String,
    },
    ClipboardAck,
    ClipboardSyncStart,
    ClipboardSyncAccept,
    ClipboardSyncReject {
        reason: Option<String>,
    },
    ClipboardSyncUpdate {
        text: String,
    },
    ClipboardSyncImage {
        mime: String,
        data_base64: String,
    },
    ClipboardSyncStop,
    NotificationPush {
        title: String,
        body: String,
        #[serde(default)]
        priority: NotificationPriority,
    },
    NotificationAck,
    MediaControl {
        action: MediaAction,
    },
    MediaControlAck,
    MediaStatusRequest,
    MediaStatusResponse {
        status: MediaStatus,
    },
    PointerControl {
        action: PointerAction,
    },
    PointerControlAck,
    UnpairNotify,
    UnpairAck,
    OpenUrl {
        url: String,
    },
    OpenUrlAck,
}

/// Remote media playback and volume control actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
    Stop,
    VolumeUp,
    VolumeDown,
    Mute,
    Seek { position_ms: u64 },
}

/// Currently playing media metadata reported by a peer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaStatus {
    pub active: bool,
    pub is_playing: bool,
    pub title: String,
    pub artist: String,
    pub player: String,
    #[serde(default)]
    pub artwork_base64: Option<String>,
    #[serde(default)]
    pub position_ms: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// Mouse button identifiers for remote pointer control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Remote mouse/trackpad actions sent from mobile to PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PointerAction {
    Move { dx: i32, dy: i32 },
    Click { button: MouseButton },
    ButtonDown { button: MouseButton },
    ButtonUp { button: MouseButton },
    Scroll { dx: i32, dy: i32 },
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes raw bytes into standard base64 without line wrapping.
pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[(n >> 18) & 0x3f] as char);
        out.push(B64_TABLE[(n >> 12) & 0x3f] as char);
        out.push(if chunk.len() > 1 { B64_TABLE[(n >> 6) & 0x3f] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_TABLE[n & 0x3f] as char } else { '=' });
    }
    out
}

/// Decodes a standard base64 string (ignoring ASCII whitespace).
pub fn decode_base64(input: &str) -> std::result::Result<Vec<u8>, String> {
    let mut vals = Vec::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            vals.push(255u8);
            continue;
        }
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("carácter base64 inválido: {}", b as char)),
        };
        vals.push(v);
    }
    if vals.len() % 4 != 0 {
        return Err("longitud base64 inválida".to_string());
    }
    let mut out = Vec::with_capacity((vals.len() / 4) * 3);
    for chunk in vals.chunks(4) {
        let (a, b, c, d) = (chunk[0], chunk[1], chunk[2], chunk[3]);
        if a == 255 || b == 255 {
            return Err("padding base64 inválido".to_string());
        }
        out.push((a << 2) | (b >> 4));
        if c != 255 {
            out.push((b << 4) | (c >> 2));
            if d != 255 {
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::DevicePlatform;

    #[test]
    fn control_message_roundtrip() {
        let msg = ControlMessage::Hello {
            device: DeviceIdentity::new("workstation", DevicePlatform::Linux),
            nonce_hex: "abcd".to_string(),
            protocol_version: 1,
            addrs: vec!["192.168.1.10".to_string()],
        };

        let encoded = serde_json::to_string(&msg).unwrap();
        let decoded: ControlMessage = serde_json::from_str(&encoded).unwrap();
        assert_eq!(msg, decoded);
    }
}
