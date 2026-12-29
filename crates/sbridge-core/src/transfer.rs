use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};

use tokio::fs::{self, File};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

use crate::discovery::MdnsAdvertiser;
use crate::error::{Result, SBridgeError};
use crate::identity::{
    random_nonce_hex, verify_auth_challenge, DeviceIdentity, LocalIdentity,
};
use crate::protocol::{
    ControlMessage, FileMetadata, MediaAction, MediaStatus, PointerAction, DEFAULT_CHUNK_SIZE,
};
use crate::store::TrustedPeerStore;

const PROTOCOL_VERSION: u16 = 1;
const MAX_CONTROL_FRAME_BYTES: usize = 16 * 1024 * 1024;
const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const TRANSFER_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const KEEPALIVE_IDLE: std::time::Duration = std::time::Duration::from_secs(20);
const KEEPALIVE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Configures OS-level TCP keepalive probes on `stream` so half-open connections
/// (e.g. a mobile peer switching networks without FIN/RST) are detected promptly.
pub fn enable_tcp_keepalive(
    stream: &TcpStream,
    idle: std::time::Duration,
    interval: std::time::Duration,
) -> std::io::Result<()> {
    let sock_ref = socket2::SockRef::from(stream);
    let mut keepalive = socket2::TcpKeepalive::new()
        .with_time(idle)
        .with_interval(interval);
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        keepalive = keepalive.with_retries(3);
    }
    sock_ref.set_tcp_keepalive(&keepalive)
}

/// A local file prepared for sending.
#[derive(Debug, Clone)]
pub struct PreparedFile {
    pub metadata: FileMetadata,
    pub local_path: PathBuf,
}

/// Progress snapshot emitted during send/receive transfers.
#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub file_name: String,
    pub file_bytes_transferred: u64,
    pub file_total_bytes: u64,
    pub total_bytes_transferred: u64,
    pub total_bytes: u64,
}

/// Outcome of handling an incoming connection.
#[derive(Debug)]
pub enum ReceiveOutcome {
    Paired(DeviceIdentity),
    Transferred {
        peer: DeviceIdentity,
        files: Vec<PathBuf>,
    },
    ClipboardPushed {
        peer: DeviceIdentity,
        text: String,
    },
    ClipboardImagePushed {
        peer: DeviceIdentity,
        mime: String,
        data_base64: String,
    },
    ClipboardSync {
        peer: DeviceIdentity,
        stream: TcpStream,
    },
    NotificationPushed {
        peer: DeviceIdentity,
        title: String,
        body: String,
        priority: crate::protocol::NotificationPriority,
    },
    MediaControlled {
        peer: DeviceIdentity,
        action: MediaAction,
    },
    MediaStatusRequested {
        peer: DeviceIdentity,
        stream: TcpStream,
    },
    PointerControlled {
        peer: DeviceIdentity,
        action: PointerAction,
    },
    Unpaired {
        peer: DeviceIdentity,
    },
    UrlOpened {
        peer: DeviceIdentity,
        url: String,
    },
}

/// Writes a length-prefixed JSON `ControlMessage` frame.
pub async fn write_control_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    msg: &ControlMessage,
) -> Result<()> {
    let payload = serde_json::to_vec(msg)?;
    let len: u32 = payload
        .len()
        .try_into()
        .map_err(|_| SBridgeError::Protocol("control message too large".into()))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(&payload).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads a length-prefixed JSON `ControlMessage` frame.
pub async fn read_control_message<R: AsyncRead + Unpin>(reader: &mut R) -> Result<ControlMessage> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_CONTROL_FRAME_BYTES {
        return Err(SBridgeError::Protocol(format!(
            "control frame exceeds limit ({len} bytes)"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Collects files (and directories recursively) into a flat list of `PreparedFile`s.
pub fn collect_files(paths: &[PathBuf]) -> Result<Vec<PreparedFile>> {
    let mut out = Vec::new();
    for path in paths {
        let meta = std::fs::metadata(path)?;
        let root_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| SBridgeError::Protocol(format!("invalid path: {}", path.display())))?;

        if meta.is_file() {
            out.push(PreparedFile {
                metadata: FileMetadata {
                    relative_path: root_name.to_string(),
                    size: meta.len(),
                    blake3_hex: None,
                },
                local_path: path.clone(),
            });
        } else if meta.is_dir() {
            collect_dir_recursive(path, Path::new(root_name), &mut out)?;
        }
    }

    if out.is_empty() {
        return Err(SBridgeError::Protocol("no files found to send".into()));
    }
    Ok(out)
}

fn collect_dir_recursive(
    dir: &Path,
    rel_prefix: &Path,
    out: &mut Vec<PreparedFile>,
) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name();
        let rel = rel_prefix.join(&file_name);
        let meta = entry.metadata()?;
        if meta.is_file() {
            let normalized = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push(PreparedFile {
                metadata: FileMetadata {
                    relative_path: normalized,
                    size: meta.len(),
                    blake3_hex: None,
                },
                local_path: path,
            });
        } else if meta.is_dir() {
            collect_dir_recursive(&path, &rel, out)?;
        }
    }
    Ok(())
}

/// Validates and joins a peer-supplied relative path onto `output_dir`, preventing traversal.
pub fn sanitize_relative_path(output_dir: &Path, relative_path: &str) -> Result<PathBuf> {
    if relative_path.is_empty() || relative_path.contains('\\') {
        return Err(SBridgeError::Protocol(format!(
            "invalid relative path: {relative_path}"
        )));
    }
    let rel = Path::new(relative_path);
    let mut clean = PathBuf::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            _ => {
                return Err(SBridgeError::Protocol(format!(
                    "unsafe path component in: {relative_path}"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(SBridgeError::Protocol("empty relative path".into()));
    }
    Ok(output_dir.join(clean))
}

/// Collects local non-loopback IPv4 addresses (LAN + Tailscale/VPN) to advertise in `Hello`.
pub fn collect_local_ip_strings() -> Vec<String> {
    let mut ips: Vec<std::net::Ipv4Addr> = Vec::new();
    let mut push_ip = |ip: std::net::Ipv4Addr| {
        if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !ips.contains(&ip) {
            ips.push(ip);
        }
    };

    for target in ["100.100.100.100:80", "1.1.1.1:80"] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(std::net::SocketAddr::V4(addr)) = sock.local_addr() {
                    push_ip(*addr.ip());
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    if let Ok(out) = std::process::Command::new("ip")
        .args(["-4", "-o", "addr", "show", "up"])
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                // Skip virtual/container bridge interfaces (docker0, br-*, veth*, virbr*).
                let iface = line.split_whitespace().nth(1).unwrap_or("");
                if iface.starts_with("docker")
                    || iface.starts_with("br-")
                    || iface.starts_with("veth")
                    || iface.starts_with("virbr")
                    || iface.starts_with("lxc")
                {
                    continue;
                }
                if let Some(inet_idx) = line.find("inet ") {
                    let rest = &line[inet_idx + 5..];
                    if let Some(ip_str) = rest.split(['/', ' ']).next() {
                        if let Ok(ip) = ip_str.parse::<std::net::Ipv4Addr>() {
                            push_ip(ip);
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let mut cmd = std::process::Command::new("tailscale");
        cmd.args(["ip", "-4"]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if let Ok(ip) = line.trim().parse::<std::net::Ipv4Addr>() {
                        push_ip(ip);
                    }
                }
            }
        }
    }

    ips.into_iter().map(|ip| ip.to_string()).collect()
}

/// Performs mutual Ed25519 challenge-response authentication over `stream`
/// and returns the peer identity along with any advertised IP addresses.
async fn perform_mutual_auth_with_addrs(
    stream: &mut TcpStream,
    local: &LocalIdentity,
    is_initiator: bool,
) -> Result<(DeviceIdentity, Vec<String>)> {
    let local_nonce = random_nonce_hex()?;
    let local_addrs = tokio::task::spawn_blocking(collect_local_ip_strings)
        .await
        .unwrap_or_default();

    let (peer, peer_nonce, peer_addrs) = if is_initiator {
        write_control_message(
            stream,
            &ControlMessage::Hello {
                device: local.device.clone(),
                nonce_hex: local_nonce.clone(),
                protocol_version: PROTOCOL_VERSION,
                addrs: local_addrs,
            },
        )
        .await?;
        read_hello(stream).await?
    } else {
        let hello = read_hello(stream).await?;
        write_control_message(
            stream,
            &ControlMessage::Hello {
                device: local.device.clone(),
                nonce_hex: local_nonce.clone(),
                protocol_version: PROTOCOL_VERSION,
                addrs: local_addrs,
            },
        )
        .await?;
        hello
    };

    let my_sig = local.sign_auth_challenge(&peer_nonce, peer.id);
    let peer_sig = if is_initiator {
        write_control_message(stream, &ControlMessage::HelloAck { signature_hex: my_sig }).await?;
        read_hello_ack(stream).await?
    } else {
        let sig = read_hello_ack(stream).await?;
        write_control_message(stream, &ControlMessage::HelloAck { signature_hex: my_sig }).await?;
        sig
    };

    verify_auth_challenge(&peer, &local_nonce, local.device.id, &peer_sig)?;
    Ok((peer, peer_addrs))
}

/// Connects to `addr` with a short timeout and exchanges `Hello` to identify an SBridge peer.
pub async fn probe_peer(
    addr: SocketAddr,
    local: &LocalIdentity,
    timeout: std::time::Duration,
) -> Result<DeviceIdentity> {
    let mut stream = tokio::time::timeout(timeout, TcpStream::connect(addr))
        .await
        .map_err(|_| SBridgeError::Protocol("probe timeout".into()))??;
    stream.set_nodelay(true)?;
    let nonce_hex = random_nonce_hex()?;
    write_control_message(
        &mut stream,
        &ControlMessage::Hello {
            device: local.device.clone(),
            nonce_hex,
            protocol_version: PROTOCOL_VERSION,
            addrs: collect_local_ip_strings(),
        },
    )
    .await?;
    let (peer, _, _) = tokio::time::timeout(timeout, read_hello(&mut stream))
        .await
        .map_err(|_| SBridgeError::Protocol("probe hello timeout".into()))??;
    Ok(peer)
}

async fn read_hello(stream: &mut TcpStream) -> Result<(DeviceIdentity, String, Vec<String>)> {
    match read_control_message(stream).await? {
        ControlMessage::Hello {
            device,
            nonce_hex,
            protocol_version,
            addrs,
        } => {
            if protocol_version != PROTOCOL_VERSION {
                return Err(SBridgeError::Protocol(format!(
                    "unsupported protocol version {protocol_version}"
                )));
            }
            let valid_addrs = addrs
                .into_iter()
                .filter(|s| {
                    s.parse::<std::net::IpAddr>()
                        .map(|ip| !ip.is_loopback() && !ip.is_unspecified())
                        .unwrap_or(false)
                })
                .collect();
            Ok((device, nonce_hex, valid_addrs))
        }
        other => Err(SBridgeError::Protocol(format!(
            "expected Hello, got {other:?}"
        ))),
    }
}

async fn read_hello_ack(stream: &mut TcpStream) -> Result<String> {
    match read_control_message(stream).await? {
        ControlMessage::HelloAck { signature_hex } => Ok(signature_hex),
        other => Err(SBridgeError::Protocol(format!(
            "expected HelloAck, got {other:?}"
        ))),
    }
}

/// Performs a one-time bidirectional pairing handshake with a peer at `addr`.
pub async fn pair_with_peer(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    store: &mut TrustedPeerStore,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer, peer_addrs) = perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::PairRequest).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::PairAccept => {
            store.trust_peer(&peer)?;
            store.update_peer_addrs(peer.id, &peer_addrs)?;
            Ok(peer)
        }
        ControlMessage::PairReject { .. } => Err(SBridgeError::TransferRejected),
        other => Err(SBridgeError::Protocol(format!(
            "expected PairAccept, got {other:?}"
        ))),
    }
}

/// Sends prepared files to a peer listening at `addr`.
/// If the peer pairs during this transfer, both sides persist the trust relationship.
pub async fn send_files<F>(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    store: &mut TrustedPeerStore,
    files: &[PreparedFile],
    mut on_progress: F,
) -> Result<DeviceIdentity>
where
    F: FnMut(TransferProgress),
{
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;

    let transfer_id = Uuid::new_v4();
    let total_bytes: u64 = files.iter().map(|f| f.metadata.size).sum();
    let metadata_list: Vec<FileMetadata> = files.iter().map(|f| f.metadata.clone()).collect();

    write_control_message(
        &mut stream,
        &ControlMessage::TransferOffer {
            transfer_id,
            files: metadata_list,
            total_bytes,
        },
    )
    .await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::TransferAccept {
            transfer_id: id,
            paired,
        } if id == transfer_id => {
            if paired {
                store.trust_peer(&peer_identity)?;
                store.update_peer_addrs(peer_identity.id, &peer_addrs)?;
            } else if store.is_trusted(peer_identity.id, &peer_identity.public_key_hex) {
                let _ = store.update_peer_addrs(peer_identity.id, &peer_addrs);
            }
        }
        ControlMessage::TransferReject { .. } => return Err(SBridgeError::TransferRejected),
        other => {
            return Err(SBridgeError::Protocol(format!(
                "expected TransferAccept, got {other:?}"
            )));
        }
    }

    let mut total_sent = 0u64;
    let mut buf = vec![0u8; DEFAULT_CHUNK_SIZE];

    for item in files {
        let mut file = File::open(&item.local_path).await?;
        let mut hasher = blake3::Hasher::new();
        let mut file_sent = 0u64;

        while file_sent < item.metadata.size {
            let to_read = ((item.metadata.size - file_sent) as usize).min(buf.len());
            let n = file.read(&mut buf[..to_read]).await?;
            if n == 0 {
                return Err(SBridgeError::Protocol(format!(
                    "unexpected EOF reading {}",
                    item.local_path.display()
                )));
            }
            hasher.update(&buf[..n]);
            stream.write_all(&buf[..n]).await?;
            file_sent += n as u64;
            total_sent += n as u64;
            on_progress(TransferProgress {
                file_name: item.metadata.relative_path.clone(),
                file_bytes_transferred: file_sent,
                file_total_bytes: item.metadata.size,
                total_bytes_transferred: total_sent,
                total_bytes,
            });
        }

        let blake3_hex = hasher.finalize().to_hex().to_string();
        write_control_message(
            &mut stream,
            &ControlMessage::FileHash {
                transfer_id,
                relative_path: item.metadata.relative_path.clone(),
                blake3_hex,
            },
        )
        .await?;
    }

    write_control_message(
        &mut stream,
        &ControlMessage::TransferComplete { transfer_id },
    )
    .await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::TransferComplete { transfer_id: id } if id == transfer_id => {}
        other => {
            return Err(SBridgeError::Protocol(format!(
                "expected TransferComplete ack, got {other:?}"
            )));
        }
    }

    Ok(peer_identity)
}

async fn send_clipboard_frame(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    msg: &ControlMessage,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, msg).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::ClipboardAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "clipboard push rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected ClipboardAck, got {other:?}"
        ))),
    }
}

/// Sends a one-shot clipboard text payload to a peer.
pub async fn push_clipboard(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    text: &str,
) -> Result<DeviceIdentity> {
    send_clipboard_frame(
        addr,
        local_identity,
        &ControlMessage::ClipboardPush {
            text: text.to_string(),
        },
    )
    .await
}

/// Sends a one-shot clipboard image payload (base64) to a peer.
pub async fn push_clipboard_image(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    mime: &str,
    data_base64: &str,
) -> Result<DeviceIdentity> {
    send_clipboard_frame(
        addr,
        local_identity,
        &ControlMessage::ClipboardImagePush {
            mime: mime.to_string(),
            data_base64: data_base64.to_string(),
        },
    )
    .await
}

/// Opens a bidirectional clipboard sync session with a peer.
pub async fn connect_clipboard_sync(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
) -> Result<(DeviceIdentity, TcpStream)> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    let _ = enable_tcp_keepalive(&stream, KEEPALIVE_IDLE, KEEPALIVE_INTERVAL);

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::ClipboardSyncStart).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::ClipboardSyncAccept => Ok((peer_identity, stream)),
        ControlMessage::ClipboardSyncReject { reason } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "clipboard sync rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected ClipboardSyncAccept, got {other:?}"
        ))),
    }
}

/// Sends a custom push notification to a paired peer.
pub async fn send_notification(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    title: &str,
    body: &str,
) -> Result<DeviceIdentity> {
    send_notification_with_priority(
        addr,
        local_identity,
        title,
        body,
        crate::protocol::NotificationPriority::Normal,
    )
    .await
}

/// Sends a push notification with an explicit priority level to a paired peer.
pub async fn send_notification_with_priority(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    title: &str,
    body: &str,
    priority: crate::protocol::NotificationPriority,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(
        &mut stream,
        &ControlMessage::NotificationPush {
            title: title.to_string(),
            body: body.to_string(),
            priority,
        },
    )
    .await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::NotificationAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "notification rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected NotificationAck, got {other:?}"
        ))),
    }
}

/// Sends a remote media control command to a paired peer.
pub async fn send_media_control(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    action: MediaAction,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::MediaControl { action }).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::MediaControlAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "media control rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected MediaControlAck, got {other:?}"
        ))),
    }
}

/// Sends an HTTP/HTTPS URL to a paired peer to open in its default browser.
pub async fn send_open_url(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    url: &str,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _) = perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(
        &mut stream,
        &ControlMessage::OpenUrl {
            url: url.to_string(),
        },
    )
    .await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::OpenUrlAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "open url rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected OpenUrlAck, got {other:?}"
        ))),
    }
}

/// Queries the currently playing media metadata from a paired peer.
pub async fn query_media_status(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
) -> Result<MediaStatus> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let _peer_identity = perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::MediaStatusRequest).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::MediaStatusResponse { status } => Ok(status),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "media status rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected MediaStatusResponse, got {other:?}"
        ))),
    }
}

/// Sends a remote pointer/trackpad command to a paired PC peer.
pub async fn send_pointer_control(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
    action: PointerAction,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::PointerControl { action }).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::PointerControlAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "pointer control rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected PointerControlAck, got {other:?}"
        ))),
    }
}

/// Notifies a paired peer that this device is unpairing from it.
pub async fn send_unpair(
    addr: SocketAddr,
    local_identity: &LocalIdentity,
) -> Result<DeviceIdentity> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;

    let (peer_identity, _peer_addrs) =
        perform_mutual_auth_with_addrs(&mut stream, local_identity, true).await?;
    write_control_message(&mut stream, &ControlMessage::UnpairNotify).await?;

    match read_control_message(&mut stream).await? {
        ControlMessage::UnpairAck => Ok(peer_identity),
        ControlMessage::TransferReject { reason, .. } => Err(SBridgeError::Protocol(
            reason.unwrap_or_else(|| "unpair rejected".into()),
        )),
        other => Err(SBridgeError::Protocol(format!(
            "expected UnpairAck, got {other:?}"
        ))),
    }
}

/// Handles a single incoming connection (pairing request or file transfer).
/// Already-paired peers are accepted automatically without calling `prompt_unpaired`.
pub async fn receive_connection<A, Fut, P>(
    stream: TcpStream,
    local_identity: &LocalIdentity,
    store: &mut TrustedPeerStore,
    output_dir: &Path,
    prompt_unpaired: A,
    on_progress: P,
) -> Result<ReceiveOutcome>
where
    A: FnOnce(&DeviceIdentity, Option<(&[FileMetadata], u64)>) -> Fut,
    Fut: std::future::Future<Output = bool>,
    P: FnMut(TransferProgress),
{
    receive_connection_with_timeouts(
        stream,
        local_identity,
        store,
        output_dir,
        prompt_unpaired,
        on_progress,
        HANDSHAKE_TIMEOUT,
        TRANSFER_READ_TIMEOUT,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn receive_connection_with_timeouts<A, Fut, P>(
    mut stream: TcpStream,
    local_identity: &LocalIdentity,
    store: &mut TrustedPeerStore,
    output_dir: &Path,
    prompt_unpaired: A,
    mut on_progress: P,
    handshake_timeout: std::time::Duration,
    transfer_read_timeout: std::time::Duration,
) -> Result<ReceiveOutcome>
where
    A: FnOnce(&DeviceIdentity, Option<(&[FileMetadata], u64)>) -> Fut,
    Fut: std::future::Future<Output = bool>,
    P: FnMut(TransferProgress),
{
    stream.set_nodelay(true)?;
    let _ = enable_tcp_keepalive(&stream, KEEPALIVE_IDLE, KEEPALIVE_INTERVAL);

    let (peer_identity, peer_addrs) = tokio::time::timeout(
        handshake_timeout,
        perform_mutual_auth_with_addrs(&mut stream, local_identity, false),
    )
    .await
    .map_err(|_| SBridgeError::Protocol("auth handshake timeout".into()))??;
    let already_trusted = store.is_trusted(peer_identity.id, &peer_identity.public_key_hex);
    if already_trusted {
        let _ = store.update_peer_addrs(peer_identity.id, &peer_addrs);
    }

    let first_msg = tokio::time::timeout(handshake_timeout, read_control_message(&mut stream))
        .await
        .map_err(|_| SBridgeError::Protocol("control message timeout".into()))??;

    match first_msg {
        ControlMessage::PairRequest => {
            let approved = if already_trusted {
                true
            } else {
                prompt_unpaired(&peer_identity, None).await
            };
            if !approved {
                write_control_message(
                    &mut stream,
                    &ControlMessage::PairReject {
                        reason: Some("pairing rejected by user".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            store.trust_peer(&peer_identity)?;
            store.update_peer_addrs(peer_identity.id, &peer_addrs)?;
            write_control_message(&mut stream, &ControlMessage::PairAccept).await?;
            Ok(ReceiveOutcome::Paired(peer_identity))
        }
        ControlMessage::ClipboardPush { text } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::ClipboardAck).await?;
            Ok(ReceiveOutcome::ClipboardPushed {
                peer: peer_identity,
                text,
            })
        }
        ControlMessage::ClipboardImagePush { mime, data_base64 } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::ClipboardAck).await?;
            Ok(ReceiveOutcome::ClipboardImagePushed {
                peer: peer_identity,
                mime,
                data_base64,
            })
        }
        ControlMessage::ClipboardSyncStart => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::ClipboardSyncReject {
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::ClipboardSyncAccept).await?;
            Ok(ReceiveOutcome::ClipboardSync {
                peer: peer_identity,
                stream,
            })
        }
        ControlMessage::NotificationPush {
            title,
            body,
            priority,
        } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::NotificationAck).await?;
            Ok(ReceiveOutcome::NotificationPushed {
                peer: peer_identity,
                title,
                body,
                priority,
            })
        }
        ControlMessage::MediaControl { action } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::MediaControlAck).await?;
            Ok(ReceiveOutcome::MediaControlled {
                peer: peer_identity,
                action,
            })
        }
        ControlMessage::MediaStatusRequest => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            Ok(ReceiveOutcome::MediaStatusRequested {
                peer: peer_identity,
                stream,
            })
        }
        ControlMessage::OpenUrl { url } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            let trimmed = url.trim().to_string();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("solo se permiten enlaces http/https".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::Protocol("invalid url scheme".into()));
            }
            write_control_message(&mut stream, &ControlMessage::OpenUrlAck).await?;
            Ok(ReceiveOutcome::UrlOpened {
                peer: peer_identity,
                url: trimmed,
            })
        }
        ControlMessage::PointerControl { action } => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            write_control_message(&mut stream, &ControlMessage::PointerControlAck).await?;
            Ok(ReceiveOutcome::PointerControlled {
                peer: peer_identity,
                action,
            })
        }
        ControlMessage::UnpairNotify => {
            if !already_trusted {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id: Uuid::nil(),
                        reason: Some("dispositivo no emparejado".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }
            let _ = store.remove_by_name_or_id(&peer_identity.id.to_string())?;
            write_control_message(&mut stream, &ControlMessage::UnpairAck).await?;
            Ok(ReceiveOutcome::Unpaired {
                peer: peer_identity,
            })
        }
        ControlMessage::TransferOffer {
            transfer_id,
            files,
            total_bytes,
        } => {
            let approved = if already_trusted {
                true
            } else {
                prompt_unpaired(&peer_identity, Some((&files, total_bytes))).await
            };
            if !approved {
                write_control_message(
                    &mut stream,
                    &ControlMessage::TransferReject {
                        transfer_id,
                        reason: Some("rejected by user".into()),
                    },
                )
                .await?;
                return Err(SBridgeError::TransferRejected);
            }

            if !already_trusted {
                store.trust_peer(&peer_identity)?;
            }

            write_control_message(
                &mut stream,
                &ControlMessage::TransferAccept {
                    transfer_id,
                    paired: true,
                },
            )
            .await?;

            fs::create_dir_all(output_dir).await?;
            let mut received_paths = Vec::with_capacity(files.len());
            let mut total_received = 0u64;
            let mut buf = vec![0u8; DEFAULT_CHUNK_SIZE];

            for meta in &files {
                let dest_path = sanitize_relative_path(output_dir, &meta.relative_path)?;
                if let Some(parent) = dest_path.parent() {
                    fs::create_dir_all(parent).await?;
                }

                let mut out_file = File::create(&dest_path).await?;
                let mut hasher = blake3::Hasher::new();
                let mut remaining = meta.size;
                let mut file_received = 0u64;

                while remaining > 0 {
                    let to_read = (remaining as usize).min(buf.len());
                    let n = tokio::time::timeout(
                        transfer_read_timeout,
                        stream.read(&mut buf[..to_read]),
                    )
                    .await
                    .map_err(|_| {
                        SBridgeError::Protocol(format!(
                            "timeout while receiving {}",
                            meta.relative_path
                        ))
                    })??;
                    if n == 0 {
                        return Err(SBridgeError::Protocol(format!(
                            "connection closed while receiving {}",
                            meta.relative_path
                        )));
                    }
                    hasher.update(&buf[..n]);
                    out_file.write_all(&buf[..n]).await?;
                    remaining -= n as u64;
                    file_received += n as u64;
                    total_received += n as u64;

                    on_progress(TransferProgress {
                        file_name: meta.relative_path.clone(),
                        file_bytes_transferred: file_received,
                        file_total_bytes: meta.size,
                        total_bytes_transferred: total_received,
                        total_bytes,
                    });
                }
                out_file.flush().await?;

                let actual_hash = hasher.finalize().to_hex().to_string();
                let hash_msg = tokio::time::timeout(
                    transfer_read_timeout,
                    read_control_message(&mut stream),
                )
                .await
                .map_err(|_| {
                    SBridgeError::Protocol(format!(
                        "timeout waiting FileHash for {}",
                        meta.relative_path
                    ))
                })??;
                match hash_msg {
                    ControlMessage::FileHash {
                        transfer_id: id,
                        relative_path,
                        blake3_hex,
                    } if id == transfer_id && relative_path == meta.relative_path => {
                        if blake3_hex != actual_hash {
                            let _ = fs::remove_file(&dest_path).await;
                            return Err(SBridgeError::IntegrityMismatch {
                                path: meta.relative_path.clone(),
                                expected: blake3_hex,
                                actual: actual_hash,
                            });
                        }
                    }
                    other => {
                        return Err(SBridgeError::Protocol(format!(
                            "expected FileHash for {}, got {other:?}",
                            meta.relative_path
                        )));
                    }
                }

                received_paths.push(dest_path);
            }

            let complete_msg = tokio::time::timeout(
                transfer_read_timeout,
                read_control_message(&mut stream),
            )
            .await
            .map_err(|_| SBridgeError::Protocol("timeout waiting TransferComplete".into()))??;
            match complete_msg {
                ControlMessage::TransferComplete { transfer_id: id } if id == transfer_id => {}
                other => {
                    return Err(SBridgeError::Protocol(format!(
                        "expected TransferComplete, got {other:?}"
                    )));
                }
            }

            write_control_message(
                &mut stream,
                &ControlMessage::TransferComplete { transfer_id },
            )
            .await?;

            Ok(ReceiveOutcome::Transferred {
                peer: peer_identity,
                files: received_paths,
            })
        }
        other => Err(SBridgeError::Protocol(format!(
            "expected PairRequest or TransferOffer, got {other:?}"
        ))),
    }
}

/// Normalizes an incoming peer IP address, converting IPv4-mapped IPv6 addresses
/// (e.g. `::ffff:192.168.1.10`) back into plain IPv4 addresses.
pub fn normalize_peer_ip(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(std::net::IpAddr::V4)
            .unwrap_or(ip),
        v4 => v4,
    }
}

/// Binds a TCP listener on `port` accepting both IPv4 and IPv6 connections when supported,
/// falling back to IPv4 (`0.0.0.0`) on IPv4-only systems.
pub fn bind_lan_listener(port: u16) -> Result<TcpListener> {
    let try_dual_stack = || -> std::io::Result<TcpListener> {
        let socket = socket2::Socket::new(
            socket2::Domain::IPV6,
            socket2::Type::STREAM,
            Some(socket2::Protocol::TCP),
        )?;
        socket.set_only_v6(false)?;
        #[cfg(not(target_os = "windows"))]
        let _ = socket.set_reuse_address(true);
        let addr = SocketAddr::new(std::net::IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), port);
        socket.bind(&addr.into())?;
        socket.listen(128)?;
        socket.set_nonblocking(true)?;
        TcpListener::from_std(socket.into())
    };

    match try_dual_stack() {
        Ok(listener) => Ok(listener),
        Err(_) => {
            let std_listener = std::net::TcpListener::bind(("0.0.0.0", port))?;
            std_listener.set_nonblocking(true)?;
            Ok(TcpListener::from_std(std_listener)?)
        }
    }
}

/// Binds a TCP listener on `port`, advertises via mDNS, and accepts incoming connections.
pub async fn serve_lan<A, Fut, P>(
    port: u16,
    local_identity: LocalIdentity,
    store: &mut TrustedPeerStore,
    output_dir: PathBuf,
    mut prompt_unpaired: A,
    mut on_progress: P,
) -> Result<()>
where
    A: FnMut(&DeviceIdentity, Option<(&[FileMetadata], u64)>) -> Fut,
    Fut: std::future::Future<Output = bool>,
    P: FnMut(TransferProgress),
{
    let listener = bind_lan_listener(port)?;
    let bound_port = listener.local_addr()?.port();
    let _advertiser = MdnsAdvertiser::register(&local_identity.device, bound_port)?;

    loop {
        let (stream, peer_addr) = listener.accept().await?;
        if let Err(err) = receive_connection(
            stream,
            &local_identity,
            store,
            &output_dir,
            |peer, offer| prompt_unpaired(peer, offer),
            |progress| on_progress(progress),
        )
        .await
        {
            let is_probe_eof = matches!(
                &err,
                SBridgeError::Io(io) if io.kind() == std::io::ErrorKind::UnexpectedEof
            );
            if !is_probe_eof {
                eprintln!("[sbridge] Error en conexión desde {peer_addr}: {err}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::DevicePlatform;

    #[test]
    fn normalize_peer_ip_unwraps_ipv4_mapped_v6() {
        let mapped: std::net::IpAddr = "::ffff:192.168.1.22".parse().unwrap();
        let expected: std::net::IpAddr = "192.168.1.22".parse().unwrap();
        assert_eq!(normalize_peer_ip(mapped), expected);

        let v6: std::net::IpAddr = "2806:2f0:9780:c6dd::1".parse().unwrap();
        assert_eq!(normalize_peer_ip(v6), v6);
    }

    #[tokio::test]
    async fn silent_connection_times_out_instead_of_hanging() {
        let unique = Uuid::new_v4();
        let root = std::env::temp_dir().join(format!("sbridge-timeout-{unique}"));
        let id = LocalIdentity::generate("server", DevicePlatform::Linux).unwrap();
        let mut store = TrustedPeerStore::load(&root).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // Keep client open without sending any bytes (simulates half-open peer)
        let _silent_client = TcpStream::connect(addr).await.unwrap();
        let (stream, _) = listener.accept().await.unwrap();

        let res = receive_connection_with_timeouts(
            stream,
            &id,
            &mut store,
            &root,
            |_, _| async { false },
            |_| {},
            std::time::Duration::from_millis(120),
            std::time::Duration::from_millis(120),
        )
        .await;

        assert!(matches!(res, Err(SBridgeError::Protocol(msg)) if msg.contains("timeout")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn dual_stack_listener_accepts_ipv4_and_ipv6() {
        let listener = bind_lan_listener(0).unwrap();
        let port = listener.local_addr().unwrap().port();

        let accept_task = tokio::spawn(async move {
            let (_stream, addr) = listener.accept().await.unwrap();
            normalize_peer_ip(addr.ip())
        });

        let _client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let peer_ip = accept_task.await.unwrap();
        assert_eq!(peer_ip, std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    }

    #[test]
    fn sanitize_rejects_traversal() {
        let base = Path::new("/tmp/sbridge-out");
        assert!(sanitize_relative_path(base, "../etc/passwd").is_err());
        assert!(sanitize_relative_path(base, "/abs/path").is_err());
        assert!(sanitize_relative_path(base, "a\\b").is_err());
        assert_eq!(
            sanitize_relative_path(base, "docs/hello.txt").unwrap(),
            base.join("docs/hello.txt")
        );
    }

    #[tokio::test]
    async fn pair_once_allows_bidirectional_transfers_without_reprompting() {
        let unique = Uuid::new_v4();
        let root = std::env::temp_dir().join(format!("sbridge-bidir-{unique}"));
        let dir_a = root.join("a");
        let dir_b = root.join("b");
        let out_a = root.join("out_a");
        let out_b = root.join("out_b");
        let src_dir = root.join("src");
        std::fs::create_dir_all(src_dir.join("nested")).unwrap();

        let file_a = src_dir.join("hello.txt");
        let file_b = src_dir.join("nested/data.bin");
        let payload_a = b"Hola SBridge LAN transfer!".to_vec();
        let payload_b = vec![42u8; 300_000];
        std::fs::write(&file_a, &payload_a).unwrap();
        std::fs::write(&file_b, &payload_b).unwrap();

        let id_a = LocalIdentity::generate("device-a", DevicePlatform::Linux).unwrap();
        let id_b = LocalIdentity::generate("device-b", DevicePlatform::Android).unwrap();
        let mut store_a = TrustedPeerStore::load(&dir_a).unwrap();
        let mut store_b = TrustedPeerStore::load(&dir_b).unwrap();

        // 1. A -> B first transfer (prompts once on B and pairs both sides)
        let listener_b = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_b = listener_b.local_addr().unwrap();
        let id_b_clone = id_b.clone();
        let out_b_clone = out_b.clone();
        let recv_b = tokio::spawn(async move {
            let (stream, _) = listener_b.accept().await.unwrap();
            let outcome = receive_connection(
                stream,
                &id_b_clone,
                &mut store_b,
                &out_b_clone,
                |_, _| async { true },
                |_| {},
            )
            .await
            .unwrap();
            (outcome, store_b)
        });

        let prepared = collect_files(&[src_dir.clone()]).unwrap();
        let connected = send_files(addr_b, &id_a, &mut store_a, &prepared, |_| {})
            .await
            .unwrap();
        assert_eq!(connected.id, id_b.device.id);

        let (_outcome, store_b) = recv_b.await.unwrap();
        assert!(store_a.is_trusted(id_b.device.id, &id_b.device.public_key_hex));
        assert!(store_b.is_trusted(id_a.device.id, &id_a.device.public_key_hex));

        // 2. B -> A reverse transfer: must auto-accept without calling prompt_unpaired!
        let listener_a = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr_a = listener_a.local_addr().unwrap();
        let id_a_clone = id_a.clone();
        let out_a_clone = out_a.clone();
        let recv_a = tokio::spawn(async move {
            let (stream, _) = listener_a.accept().await.unwrap();
            receive_connection(
                stream,
                &id_a_clone,
                &mut store_a,
                &out_a_clone,
                |_, _| -> std::future::Ready<bool> { panic!("paired peer must not prompt again") },
                |_| {},
            )
            .await
            .unwrap()
        });

        let single = collect_files(&[file_a]).unwrap();
        let mut store_b = store_b;
        send_files(addr_a, &id_b, &mut store_b, &single, |_| {})
            .await
            .unwrap();

        let outcome_a = recv_a.await.unwrap();
        match outcome_a {
            ReceiveOutcome::Transferred { files, .. } => {
                assert_eq!(files.len(), 1);
                assert_eq!(std::fs::read(&files[0]).unwrap(), payload_a);
            }
            _ => panic!("expected Transferred"),
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
