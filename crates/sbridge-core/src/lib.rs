//! Core library for SBridge LAN file transfers.

pub mod discovery;
pub mod error;
pub mod identity;
pub mod protocol;
pub mod store;
pub mod transfer;

pub use discovery::{discover_peers, MdnsAdvertiser, PeerInfo};
pub use error::{Result, SBridgeError};
pub use identity::{
    current_platform, local_hostname, random_nonce_hex, verify_auth_challenge, DeviceIdentity,
    DevicePlatform, LocalIdentity,
};
pub use protocol::{
    decode_base64, encode_base64, ControlMessage, FileMetadata, MediaAction, MediaStatus,
    MouseButton, NotificationPriority, PointerAction, DEFAULT_CHUNK_SIZE, DEFAULT_PORT,
    MDNS_SERVICE_TYPE,
};
pub use store::{
    default_data_dir, load_or_create_identity, save_identity, TrustedPeer, TrustedPeerStore,
};
pub use transfer::{
    bind_lan_listener, collect_files, collect_local_ip_strings, connect_clipboard_sync,
    enable_tcp_keepalive, normalize_peer_ip, pair_with_peer, probe_peer, push_clipboard,
    push_clipboard_image, query_media_status, read_control_message, receive_connection,
    sanitize_relative_path, send_files, send_media_control, send_notification,
    send_notification_with_priority, send_open_url, send_pointer_control, send_unpair, serve_lan,
    write_control_message, PreparedFile, ReceiveOutcome, TransferProgress,
};
