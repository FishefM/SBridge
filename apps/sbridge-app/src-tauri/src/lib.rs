#[cfg(target_os = "android")]
mod android_bridge;
#[cfg(not(target_os = "android"))]
pub mod cli;
mod autostart;
mod clipboard;
mod clipboard_history;
mod downloads;
#[cfg(not(target_os = "android"))]
mod ipc;
mod lan_listener;
mod media;
#[cfg(target_os = "android")]
mod media_poller;
mod network;
mod peer_cache;
mod pointer;
mod relay;
mod updater;

use clipboard_history::{load_clipboard_history, save_clipboard_history, ClipboardHistoryEntry};
#[cfg(not(target_os = "android"))]
use downloads::collect_received_files_recursive;
use downloads::ReceivedFileDto;
use peer_cache::{is_usable_addr, load_peer_addrs, push_unique_addr, save_peer_addrs};

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sbridge_core::{
    collect_files, collect_local_ip_strings, connect_clipboard_sync, current_platform,
    discover_peers, encode_base64, load_or_create_identity, local_hostname, pair_with_peer,
    probe_peer, push_clipboard, push_clipboard_image, query_media_status, save_identity,
    send_files, send_media_control, send_notification_with_priority, send_open_url,
    send_pointer_control, send_unpair, LocalIdentity, MdnsAdvertiser, MediaAction, MediaStatus,
    NotificationPriority, PeerInfo, PointerAction, TrustedPeerStore, DEFAULT_PORT,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;
use uuid::Uuid;

pub(crate) struct AppState {
    identity: Arc<Mutex<LocalIdentity>>,
    data_dir: PathBuf,
    store: Arc<Mutex<TrustedPeerStore>>,
    pending_offers: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    peer_addrs: Arc<Mutex<HashMap<Uuid, Vec<SocketAddr>>>>,
    advertiser: Arc<Mutex<Option<MdnsAdvertiser>>>,
    active_clipboard_sync: Arc<Mutex<Option<clipboard::ClipboardSyncSession>>>,
    active_media_peer_id: Arc<Mutex<Option<Uuid>>>,
    default_peer_id: Arc<Mutex<Option<Uuid>>>,
    clipboard_history: Arc<Mutex<Vec<ClipboardHistoryEntry>>>,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    download_dir: Arc<Mutex<PathBuf>>,
}

#[cfg(target_os = "android")]
static ANDROID_APP_HANDLE: std::sync::OnceLock<AppHandle> = std::sync::OnceLock::new();

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceInfoDto {
    id: String,
    name: String,
    platform: String,
    fingerprint: String,
    port: u16,
    version: String,
    lan_ip: Option<String>,
    tailscale_ip: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PeerDto {
    id: String,
    name: String,
    platform: String,
    addrs: Vec<String>,
    port: u16,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrustedPeerDto {
    id: String,
    name: String,
    platform: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProgressEvent {
    file_name: String,
    total_transferred: u64,
    total_bytes: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IncomingOfferEvent {
    offer_id: String,
    peer_name: String,
    peer_platform: String,
    peer_fingerprint: String,
    file_count: usize,
    total_bytes: u64,
    is_pair_only: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TransferReceivedEvent {
    peer_name: String,
    file_count: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NotificationReceivedEvent {
    peer_name: String,
    title: String,
    body: String,
    priority: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaControlReceivedEvent {
    peer_name: String,
    action: MediaAction,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UrlOpenedEvent {
    peer_name: String,
    url: String,
}

#[cfg(target_os = "android")]
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteMediaStatusEvent {
    peer_id: String,
    status: MediaStatus,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PeerUnpairedEvent {
    peer_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UnpairResultDto {
    removed: bool,
    remote_confirmed: bool,
}

fn detect_device_name() -> String {
    #[cfg(target_os = "android")]
    {
        if let Ok(name) = get_device_name_android() {
            let trimmed = name.trim();
            if !trimmed.is_empty() && trimmed != "localhost" {
                return trimmed.to_string();
            }
        }
    }
    local_hostname()
}

#[cfg(target_os = "android")]
fn get_device_name_android() -> Result<String, String> {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let res = env
        .call_static_method(
            JClass::from(class_obj),
            "getDeviceName",
            "(Landroid/content/Context;)Ljava/lang/String;",
            &[JValue::Object(&context)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let j_str = JString::from(res);
    let name: String = env.get_string(&j_str).map_err(|e| e.to_string())?.into();
    Ok(name)
}

fn is_tailscale_ipv4(ip: &std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xC0) == 64
}

fn local_lan_and_tailscale_ips() -> (Option<String>, Option<String>) {
    let ips = collect_local_ip_strings();
    let mut lan_ip = None;
    let mut tailscale_ip = None;
    for s in ips {
        if let Ok(ip) = s.parse::<std::net::Ipv4Addr>() {
            if is_tailscale_ipv4(&ip) {
                if tailscale_ip.is_none() {
                    tailscale_ip = Some(s);
                }
            } else if lan_ip.is_none() {
                lan_ip = Some(s);
            }
        }
    }
    (lan_ip, tailscale_ip)
}

#[tauri::command]
fn get_device_info(app: AppHandle, state: State<'_, AppState>) -> Result<DeviceInfoDto, String> {
    let identity = state.identity.lock().map_err(|e| e.to_string())?;
    let (lan_ip, tailscale_ip) = local_lan_and_tailscale_ips();
    Ok(DeviceInfoDto {
        id: identity.device.id.to_string(),
        name: identity.device.name.clone(),
        platform: identity.device.platform.to_string(),
        fingerprint: identity.device.short_fingerprint(),
        port: DEFAULT_PORT,
        version: app.package_info().version.to_string(),
        lan_ip,
        tailscale_ip,
    })
}

#[tauri::command]
fn rename_device(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<DeviceInfoDto, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("El nombre del dispositivo no puede estar vacío".to_string());
    }
    let mut identity = state.identity.lock().map_err(|e| e.to_string())?;
    identity.device.name = trimmed.to_string();
    save_identity(&state.data_dir, &identity).map_err(|e| e.to_string())?;

    if let Ok(mut adv_guard) = state.advertiser.lock() {
        *adv_guard = MdnsAdvertiser::register(&identity.device, DEFAULT_PORT).ok();
    }

    let (lan_ip, tailscale_ip) = local_lan_and_tailscale_ips();
    Ok(DeviceInfoDto {
        id: identity.device.id.to_string(),
        name: identity.device.name.clone(),
        platform: identity.device.platform.to_string(),
        fingerprint: identity.device.short_fingerprint(),
        port: DEFAULT_PORT,
        version: app.package_info().version.to_string(),
        lan_ip,
        tailscale_ip,
    })
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<updater::UpdateInfo, String> {
    let current = app.package_info().version.to_string();
    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_updater::UpdaterExt;
        let updater = app
            .updater()
            .map_err(|e| format!("Error inicializando updater: {e}"))?;
        return match updater
            .check()
            .await
            .map_err(|e| format!("Error buscando actualizaciones: {e}"))?
        {
            Some(update) => Ok(updater::UpdateInfo {
                current_version: current,
                latest_version: update.version.clone(),
                update_available: true,
                file_name: Some(format!("SBridge_{}", update.version)),
                download_url: Some(update.download_url.to_string()),
            }),
            None => Ok(updater::UpdateInfo {
                current_version: current.clone(),
                latest_version: current,
                update_available: false,
                file_name: None,
                download_url: None,
            }),
        };
    }
    #[cfg(target_os = "android")]
    {
        updater::check_for_update(&current).await
    }
}

#[tauri::command]
async fn download_and_install_update(
    app: AppHandle,
    download_url: String,
    file_name: String,
) -> Result<updater::InstallResult, String> {
    #[cfg(not(target_os = "android"))]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        use tauri_plugin_updater::UpdaterExt;
        let _ = (download_url, file_name);
        let updater = app
            .updater()
            .map_err(|e| format!("Error inicializando updater: {e}"))?;
        let update = updater
            .check()
            .await
            .map_err(|e| format!("Error buscando actualizaciones: {e}"))?
            .ok_or_else(|| "No hay actualizaciones disponibles.".to_string())?;
        let downloaded = Arc::new(AtomicU64::new(0));
        let downloaded_cb = downloaded.clone();
        let app_cb = app.clone();
        update
            .download_and_install(
                move |chunk_len, content_len| {
                    let prev = downloaded_cb.fetch_add(chunk_len as u64, Ordering::Relaxed);
                    let _ = app_cb.emit(
                        "sbridge://update-progress",
                        updater::UpdateProgressEvent {
                            downloaded_bytes: prev + chunk_len as u64,
                            total_bytes: content_len.unwrap_or(0),
                        },
                    );
                },
                || {},
            )
            .await
            .map_err(|e| format!("Error instalando actualización: {e}"))?;
        return Ok(updater::InstallResult {
            saved_path: format!("v{}", update.version),
            installer_launched: true,
        });
    }
    #[cfg(target_os = "android")]
    {
        updater::download_and_install(&app, &download_url, &file_name).await
    }
}

pub(crate) fn record_peer_addr(
    data_dir: &PathBuf,
    peer_addrs: &Arc<Mutex<HashMap<Uuid, Vec<SocketAddr>>>>,
    peer_id: Uuid,
    addr: SocketAddr,
) {
    if let Ok(mut guard) = peer_addrs.lock() {
        let entry = guard.entry(peer_id).or_default();
        push_unique_addr(entry, addr, true);
        save_peer_addrs(data_dir, &guard);
    }
}

pub(crate) fn record_peer_addr_list(
    data_dir: &PathBuf,
    peer_addrs: &Arc<Mutex<HashMap<Uuid, Vec<SocketAddr>>>>,
    peer_id: Uuid,
    addrs: &[SocketAddr],
) {
    if addrs.is_empty() {
        return;
    }
    if let Ok(mut guard) = peer_addrs.lock() {
        let entry = guard.entry(peer_id).or_default();
        for addr in addrs {
            push_unique_addr(entry, *addr, false);
        }
        save_peer_addrs(data_dir, &guard);
    }
}

async fn probe_trusted_candidates(
    identity: &LocalIdentity,
    trusted_peers: &[sbridge_core::TrustedPeer],
    cached_map: &HashMap<Uuid, Vec<SocketAddr>>,
) -> Vec<PeerInfo> {
    let mut set = tokio::task::JoinSet::new();
    for tp in trusted_peers {
        let id_clone = identity.clone();
        let tp_id = tp.id;
        let tp_name = tp.name.clone();
        let mut candidates: Vec<SocketAddr> = cached_map.get(&tp_id).cloned().unwrap_or_default();
        for ip_str in &tp.addrs {
            if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
                let s = SocketAddr::new(ip, DEFAULT_PORT);
                if !candidates.contains(&s) {
                    candidates.push(s);
                }
            }
        }
        set.spawn(async move {
            for host_candidate in network::magicdns_candidates(&tp_name) {
                if let Ok(magic_sock) = network::resolve_target_addr(&host_candidate).await {
                    if is_usable_addr(&magic_sock) && !candidates.contains(&magic_sock) {
                        candidates.push(magic_sock);
                    }
                }
            }
            let mut inner = tokio::task::JoinSet::new();
            for sock in candidates {
                if !is_usable_addr(&sock) {
                    continue;
                }
                let id_inner = id_clone.clone();
                inner.spawn(async move {
                    probe_peer(sock, &id_inner, Duration::from_millis(1800))
                        .await
                        .ok()
                        .filter(|dev| dev.id == tp_id)
                        .map(|dev| PeerInfo {
                            id: dev.id,
                            name: dev.name,
                            platform: dev.platform,
                            addrs: vec![sock.ip()],
                            port: sock.port(),
                        })
                });
            }
            while let Some(res) = inner.join_next().await {
                if let Ok(Some(peer)) = res {
                    return Some(peer);
                }
            }
            None
        });
    }

    let mut found = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(Some(peer)) = res {
            found.push(peer);
        }
    }
    found
}

#[tauri::command]
async fn check_trusted_peers_online(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let trusted_snapshot = state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .list()
        .to_vec();
    let cached_snapshot = state
        .peer_addrs
        .lock()
        .map_err(|e| e.to_string())?
        .clone();

    let reachable = probe_trusted_candidates(&identity, &trusted_snapshot, &cached_snapshot).await;
    if let Ok(mut addrs) = state.peer_addrs.lock() {
        for p in &reachable {
            let entry = addrs.entry(p.id).or_default();
            for ip in &p.addrs {
                push_unique_addr(entry, SocketAddr::new(*ip, p.port), true);
            }
        }
        save_peer_addrs(&state.data_dir, &addrs);
    }

    Ok(reachable.into_iter().map(|p| p.id.to_string()).collect())
}

#[tauri::command]
async fn scan_peers(state: State<'_, AppState>) -> Result<Vec<PeerDto>, String> {
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let local_id = identity.device.id;
    let trusted_snapshot = state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .list()
        .to_vec();
    let cached_snapshot = state
        .peer_addrs
        .lock()
        .map_err(|e| e.to_string())?
        .clone();

    let mdns_fut = tokio::task::spawn_blocking(move || {
        discover_peers(Some(local_id), Duration::from_secs(3))
    });
    let ts_fut = network::discover_tailscale_peers(&identity);
    let known_fut = probe_trusted_candidates(&identity, &trusted_snapshot, &cached_snapshot);

    let (mdns_res, ts_peers, known_peers) = tokio::join!(mdns_fut, ts_fut, known_fut);
    let mut peers = mdns_res.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;

    for extra in ts_peers.into_iter().chain(known_peers.into_iter()) {
        if let Some(existing) = peers.iter_mut().find(|p| p.id == extra.id) {
            for ip in extra.addrs {
                if !existing.addrs.contains(&ip) {
                    existing.addrs.push(ip);
                }
            }
        } else {
            peers.push(extra);
        }
    }

    if let Ok(mut addrs) = state.peer_addrs.lock() {
        for p in &peers {
            let entry = addrs.entry(p.id).or_default();
            for ip in &p.addrs {
                push_unique_addr(entry, SocketAddr::new(*ip, p.port), false);
            }
        }
        save_peer_addrs(&state.data_dir, &addrs);
    }

    Ok(peers
        .into_iter()
        .map(|p| PeerDto {
            id: p.id.to_string(),
            name: p.name,
            platform: p.platform.to_string(),
            addrs: p.addrs.into_iter().map(|a| a.to_string()).collect(),
            port: p.port,
        })
        .collect())
}

fn default_peer_file(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("default_peer.txt")
}

fn load_default_peer_id(data_dir: &std::path::Path) -> Option<Uuid> {
    let raw = std::fs::read_to_string(default_peer_file(data_dir)).ok()?;
    Uuid::parse_str(raw.trim()).ok()
}

fn save_default_peer_id(data_dir: &std::path::Path, peer_id: Option<Uuid>) {
    let path = default_peer_file(data_dir);
    match peer_id {
        Some(id) => {
            let _ = std::fs::write(path, id.to_string());
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[tauri::command]
fn get_default_peer(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let guard = state.default_peer_id.lock().map_err(|e| e.to_string())?;
    Ok(guard.map(|id| id.to_string()))
}

#[tauri::command]
fn set_default_peer(
    state: State<'_, AppState>,
    peer_id: Option<String>,
) -> Result<Option<String>, String> {
    let parsed = match peer_id {
        Some(id) if !id.trim().is_empty() => Some(Uuid::parse_str(&id).map_err(|e| e.to_string())?),
        _ => None,
    };
    {
        let mut guard = state.default_peer_id.lock().map_err(|e| e.to_string())?;
        *guard = parsed;
    }
    save_default_peer_id(&state.data_dir, parsed);
    if let Some(id) = parsed {
        if let Ok(mut media_guard) = state.active_media_peer_id.lock() {
            *media_guard = Some(id);
        }
    }
    Ok(parsed.map(|id| id.to_string()))
}

#[tauri::command]
fn list_trusted_peers(state: State<'_, AppState>) -> Result<Vec<TrustedPeerDto>, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    Ok(guard
        .list()
        .iter()
        .map(|p| TrustedPeerDto {
            id: p.id.to_string(),
            name: p.name.clone(),
            platform: p.platform.to_string(),
        })
        .collect())
}

#[tauri::command]
async fn unpair_peer(
    app: AppHandle,
    state: State<'_, AppState>,
    target: String,
) -> Result<UnpairResultDto, String> {
    let target_peer = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let trimmed = target.trim();
        let target_uuid = Uuid::parse_str(trimmed).ok();
        guard
            .list()
            .iter()
            .find(|p| Some(p.id) == target_uuid || p.name.eq_ignore_ascii_case(trimmed))
            .map(|p| p.id)
    };

    let mut remote_confirmed = false;
    if let Some(peer_uuid) = target_peer {
        if let Ok(mut def_guard) = state.default_peer_id.lock() {
            if *def_guard == Some(peer_uuid) {
                *def_guard = None;
                save_default_peer_id(&state.data_dir, None);
            }
        }
        let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
        if let Ok(sock) = resolve_trusted_peer_addr(&state, peer_uuid).await {
            if tokio::time::timeout(Duration::from_secs(3), send_unpair(sock, &identity))
                .await
                .is_ok_and(|res| res.is_ok())
            {
                remote_confirmed = true;
            }
        }
        if !remote_confirmed {
            if let Ok(fresh_sock) = discover_and_cache_peer_addr(&state, peer_uuid).await {
                if tokio::time::timeout(
                    Duration::from_secs(3),
                    send_unpair(fresh_sock, &identity),
                )
                .await
                .is_ok_and(|res| res.is_ok())
                {
                    remote_confirmed = true;
                }
            }
        }
    }

    let removed = {
        let mut guard = state.store.lock().map_err(|e| e.to_string())?;
        guard
            .remove_by_name_or_id(&target)
            .map_err(|e| e.to_string())?
            .is_some()
    };

    #[cfg(target_os = "android")]
    if removed {
        let id_for_fcm = state.identity.clone();
        let store_for_fcm = state.store.clone();
        tauri::async_runtime::spawn(async move {
            android_bridge::register_fcm_signed(id_for_fcm, store_for_fcm).await;
        });
    }

    if let Some(peer_uuid) = target_peer {
        let peer_id_str = peer_uuid.to_string();
        let should_stop_sync = state
            .active_clipboard_sync
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.peer_id == peer_id_str))
            .unwrap_or(false);
        if should_stop_sync {
            let _ = stop_sync_for_app(&app);
        }
    }

    Ok(UnpairResultDto {
        removed,
        remote_confirmed,
    })
}

#[tauri::command]
async fn pair_peer(state: State<'_, AppState>, addr: String) -> Result<String, String> {
    let sock = network::resolve_target_addr(&addr).await?;
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let mut store = state.store.lock().map_err(|e| e.to_string())?.clone();
    let peer = pair_with_peer(sock, &identity, &mut store)
        .await
        .map_err(|e| e.to_string())?;
    record_peer_addr(&state.data_dir, &state.peer_addrs, peer.id, sock);
    if let Some(tp) = store.list().iter().find(|p| p.id == peer.id) {
        let extra: Vec<SocketAddr> = tp
            .addrs
            .iter()
            .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
            .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
            .collect();
        record_peer_addr_list(&state.data_dir, &state.peer_addrs, peer.id, &extra);
    }
    {
        let mut guard = state.store.lock().map_err(|e| e.to_string())?;
        *guard = store;
    }
    #[cfg(target_os = "android")]
    {
        let id_for_fcm = state.identity.clone();
        let store_for_fcm = state.store.clone();
        tauri::async_runtime::spawn(async move {
            android_bridge::register_fcm_signed(id_for_fcm, store_for_fcm).await;
        });
    }
    Ok(peer.name)
}

async fn send_files_to_socket(
    app: &AppHandle,
    state: &State<'_, AppState>,
    sock: SocketAddr,
    paths: Vec<String>,
) -> Result<(), String> {
    let (resolved_paths, temp_dir) = resolve_outgoing_paths(app, &paths)?;
    let prepared = match collect_files(&resolved_paths) {
        Ok(p) => p,
        Err(e) => {
            if let Some(dir) = temp_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            return Err(e.to_string());
        }
    };
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let mut store = state.store.lock().map_err(|e| e.to_string())?.clone();

    let send_res = send_files(sock, &identity, &mut store, &prepared, |progress| {
        let _ = app.emit(
            "sbridge://progress",
            ProgressEvent {
                file_name: progress.file_name,
                total_transferred: progress.total_bytes_transferred,
                total_bytes: progress.total_bytes,
            },
        );
    })
    .await;

    if let Some(dir) = temp_dir {
        let _ = std::fs::remove_dir_all(dir);
    }

    send_res.map_err(|e| e.to_string())?;

    let mut guard = state.store.lock().map_err(|e| e.to_string())?;
    *guard = store;
    Ok(())
}

#[tauri::command]
async fn send_files_to_peer(
    app: AppHandle,
    state: State<'_, AppState>,
    addr: String,
    paths: Vec<String>,
) -> Result<(), String> {
    let sock = network::resolve_target_addr(&addr).await?;
    send_files_to_socket(&app, &state, sock, paths).await
}

#[tauri::command]
async fn send_files_to_trusted_peer(
    app: AppHandle,
    state: State<'_, AppState>,
    peer_id: String,
    paths: Vec<String>,
) -> Result<(), String> {
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    if let Ok(sock) = resolve_trusted_peer_addr(&state, target_uuid).await {
        if send_files_to_socket(&app, &state, sock, paths.clone()).await.is_ok() {
            return Ok(());
        }
    }

    if let Ok(fresh_sock) = discover_and_cache_peer_addr(&state, target_uuid).await {
        if send_files_to_socket(&app, &state, fresh_sock, paths.clone()).await.is_ok() {
            return Ok(());
        }
    }

    let peer_opt = state
        .store
        .lock()
        .map_err(|_| "Mutex poisoned".to_string())?
        .list()
        .iter()
        .find(|p| p.id == target_uuid)
        .cloned();
    if let Some(peer) = peer_opt {
        if peer.platform == sbridge_core::DevicePlatform::Android {
            let (resolved_paths, _temp_dir) = resolve_outgoing_paths(&app, &paths)?;
            let prepared = collect_files(&resolved_paths).map_err(|e| e.to_string())?;
            let identity = state
                .identity
                .lock()
                .map_err(|_| "Mutex poisoned".to_string())?
                .clone();
            relay::send_files_via_fcm_relay(&state.data_dir, &identity, &peer, &prepared)
                .await?;
            return Ok(());
        }
    }

    Err("No se pudo conectar al dispositivo en LAN ni por VPN/Tailscale.".to_string())
}

fn resolve_outgoing_paths(
    app: &AppHandle,
    paths: &[String],
) -> Result<(Vec<PathBuf>, Option<PathBuf>), String> {
    let has_content_uri = paths.iter().any(|p| p.starts_with("content://"));
    if !has_content_uri {
        return Ok((paths.iter().map(PathBuf::from).collect(), None));
    }

    #[cfg(target_os = "android")]
    {
        let cache_dir = app
            .path()
            .app_cache_dir()
            .map_err(|e| format!("No se pudo obtener directorio caché: {e}"))?;
        let temp_dir = cache_dir.join("outgoing").join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&temp_dir)
            .map_err(|e| format!("No se pudo crear directorio temporal: {e}"))?;
        let out_dir_str = temp_dir
            .to_str()
            .ok_or_else(|| "Ruta temporal inválida".to_string())?;

        let mut resolved = Vec::with_capacity(paths.len());
        for p in paths {
            if p.starts_with("content://") {
                let local = resolve_content_uri_android(p, out_dir_str)?;
                resolved.push(PathBuf::from(local));
            } else {
                resolved.push(PathBuf::from(p));
            }
        }
        Ok((resolved, Some(temp_dir)))
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("Las URIs content:// solo son soportadas en Android".to_string())
    }
}

#[cfg(target_os = "android")]
fn resolve_content_uri_android(uri: &str, out_dir: &str) -> Result<String, String> {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| format!("Error obteniendo ClassLoader: {e}"))?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| format!("No se encontró MainActivity: {e}"))?
        .l()
        .map_err(|e| e.to_string())?;

    let j_uri = env.new_string(uri).map_err(|e| e.to_string())?;
    let j_out = env.new_string(out_dir).map_err(|e| e.to_string())?;

    let res = env
        .call_static_method(
            JClass::from(class_obj),
            "resolveContentUri",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[
                JValue::Object(&context),
                JValue::Object(&j_uri),
                JValue::Object(&j_out),
            ],
        )
        .map_err(|e| format!("Error leyendo archivo de Android: {e}"))?
        .l()
        .map_err(|e| e.to_string())?;

    let j_str = JString::from(res);
    let path: String = env
        .get_string(&j_str)
        .map_err(|e| e.to_string())?
        .into();
    Ok(path)
}

async fn resolve_trusted_peer_addr(
    state: &State<'_, AppState>,
    target_uuid: Uuid,
) -> Result<SocketAddr, String> {
    let mut candidates: Vec<SocketAddr> = state
        .peer_addrs
        .lock()
        .map_err(|e| e.to_string())?
        .get(&target_uuid)
        .cloned()
        .unwrap_or_default();

    if let Ok(store_guard) = state.store.lock() {
        if let Some(tp) = store_guard.list().iter().find(|p| p.id == target_uuid) {
            for ip_str in &tp.addrs {
                if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
                    push_unique_addr(&mut candidates, SocketAddr::new(ip, DEFAULT_PORT), false);
                }
            }
        }
    }

    if candidates.len() == 1 {
        return Ok(candidates[0]);
    }

    if candidates.len() > 1 {
        let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
        let mut set = tokio::task::JoinSet::new();
        for sock in &candidates {
            let s = *sock;
            let id_clone = identity.clone();
            set.spawn(async move {
                probe_peer(s, &id_clone, Duration::from_millis(1800))
                    .await
                    .ok()
                    .filter(|dev| dev.id == target_uuid)
                    .map(|_| s)
            });
        }
        while let Some(res) = set.join_next().await {
            if let Ok(Some(reachable)) = res {
                record_peer_addr(&state.data_dir, &state.peer_addrs, target_uuid, reachable);
                return Ok(reachable);
            }
        }
    }

    discover_and_cache_peer_addr(state, target_uuid).await
}

async fn discover_and_cache_peer_addr(
    state: &State<'_, AppState>,
    target_uuid: Uuid,
) -> Result<SocketAddr, String> {
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let local_id = identity.device.id;
    let trusted_snapshot = state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .list()
        .to_vec();
    let cached_snapshot = state
        .peer_addrs
        .lock()
        .map_err(|e| e.to_string())?
        .clone();

    let target_trusted: Vec<_> = trusted_snapshot
        .into_iter()
        .filter(|p| p.id == target_uuid)
        .collect();

    let mdns_fut = tokio::task::spawn_blocking(move || {
        discover_peers(Some(local_id), Duration::from_secs(2))
    });
    let ts_fut = network::discover_tailscale_peers(&identity);
    let known_fut = probe_trusted_candidates(&identity, &target_trusted, &cached_snapshot);

    let (mdns_res, ts_peers, known_peers) = tokio::join!(mdns_fut, ts_fut, known_fut);
    let mut peers = mdns_res.unwrap_or_else(|_| Ok(Vec::new())).unwrap_or_default();
    // Put verified-reachable known_peers and Tailscale peers first, and prefer IPv4 over IPv6.
    let mut merged = known_peers;
    merged.extend(ts_peers);
    merged.extend(peers);
    peers = merged;

    let mut candidate_socks: Vec<SocketAddr> = Vec::new();
    for p in &peers {
        let mut socks: Vec<SocketAddr> = p
            .addrs
            .iter()
            .map(|ip| SocketAddr::new(*ip, p.port))
            .filter(is_usable_addr)
            .collect();
        socks.sort_by_key(|a| if a.is_ipv4() { 0 } else { 1 });
        record_peer_addr_list(&state.data_dir, &state.peer_addrs, p.id, &socks);
        if p.id == target_uuid {
            for s in socks {
                if !candidate_socks.contains(&s) {
                    candidate_socks.push(s);
                }
            }
        }
    }

    candidate_socks.sort_by_key(|a| if a.is_ipv4() { 0 } else { 1 });
    let mut probe_set = tokio::task::JoinSet::new();
    for sock in candidate_socks {
        let id_clone = identity.clone();
        probe_set.spawn(async move {
            probe_peer(sock, &id_clone, Duration::from_millis(1800))
                .await
                .ok()
                .filter(|dev| dev.id == target_uuid)
                .map(|_| sock)
        });
    }
    while let Some(res) = probe_set.join_next().await {
        if let Ok(Some(reachable)) = res {
            record_peer_addr(&state.data_dir, &state.peer_addrs, target_uuid, reachable);
            return Ok(reachable);
        }
    }

    Err("Dispositivo no encontrado en LAN ni por VPN/Tailscale. Asegúrate de que SBridge esté abierto en el otro dispositivo.".to_string())
}

async fn send_clipboard_content_to_addr(
    sock: SocketAddr,
    identity: &LocalIdentity,
    content: &clipboard::ClipboardContent,
) -> std::result::Result<(), String> {
    match content {
        clipboard::ClipboardContent::Text(t) => push_clipboard(sock, identity, t)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string()),
        clipboard::ClipboardContent::Image { mime, bytes } => {
            let b64 = encode_base64(bytes);
            push_clipboard_image(sock, identity, mime, &b64)
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
}

#[tauri::command]
async fn push_clipboard_to_peer(
    state: State<'_, AppState>,
    peer_id: String,
    text: Option<String>,
) -> Result<(), String> {
    let content = match text.filter(|t| !t.is_empty()) {
        Some(t) => clipboard::ClipboardContent::Text(t),
        None => clipboard::get_clipboard_content()?
            .ok_or_else(|| "El portapapeles está vacío".to_string())?,
    };

    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;

    if send_clipboard_content_to_addr(sock, &identity, &content)
        .await
        .is_ok()
    {
        return Ok(());
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    send_clipboard_content_to_addr(fresh_sock, &identity, &content).await
}

pub(crate) async fn start_sync_for_peer(app: &AppHandle, target_uuid: Uuid) -> Result<String, String> {
    let state = app.state::<AppState>();
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;

    let (peer, stream) = match connect_clipboard_sync(sock, &identity).await {
        Ok(res) => res,
        Err(_) => {
            let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
            connect_clipboard_sync(fresh_sock, &identity)
                .await
                .map_err(|e| e.to_string())?
        }
    };

    let peer_name = peer.name.clone();
    clipboard::start_clipboard_sync_loop(
        app.clone(),
        state.active_clipboard_sync.clone(),
        peer.id.to_string(),
        peer.name,
        stream,
    );
    Ok(peer_name)
}

pub(crate) fn stop_sync_for_app(app: &AppHandle) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let mut guard = state.active_clipboard_sync.lock().map_err(|e| e.to_string())?;
    if let Some(mut session) = guard.take() {
        session.stop();
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
async fn start_clipboard_sync(
    app: AppHandle,
    peer_id: String,
) -> Result<(), String> {
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    start_sync_for_peer(&app, target_uuid).await.map(|_| ())
}

#[tauri::command]
fn stop_clipboard_sync(app: AppHandle) -> Result<(), String> {
    stop_sync_for_app(&app).map(|_| ())
}

#[tauri::command]
fn get_clipboard_sync_status(
    state: State<'_, AppState>,
) -> Result<clipboard::ClipboardSyncStatusEvent, String> {
    let guard = state.active_clipboard_sync.lock().map_err(|e| e.to_string())?;
    Ok(match guard.as_ref() {
        Some(s) => clipboard::ClipboardSyncStatusEvent {
            active: true,
            peer_id: Some(s.peer_id.clone()),
            peer_name: Some(s.peer_name.clone()),
        },
        None => clipboard::ClipboardSyncStatusEvent {
            active: false,
            peer_id: None,
            peer_name: None,
        },
    })
}

pub(crate) fn record_clipboard_history(app: &AppHandle, peer_name: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let entry = ClipboardHistoryEntry {
        id: Uuid::new_v4().to_string(),
        peer_name: peer_name.to_string(),
        text: text.to_string(),
        received_ms: now_ms,
    };
    if let Ok(mut guard) = state.clipboard_history.lock() {
        if guard.first().is_some_and(|e| e.text == text) {
            return;
        }
        guard.insert(0, entry);
        if guard.len() > 200 {
            guard.truncate(200);
        }
        save_clipboard_history(&state.data_dir, &guard);
    }
    let _ = app.emit("sbridge://clipboard-history-updated", ());
}

#[tauri::command]
fn list_clipboard_history(state: State<'_, AppState>) -> Result<Vec<ClipboardHistoryEntry>, String> {
    let guard = state.clipboard_history.lock().map_err(|e| e.to_string())?;
    Ok(guard.clone())
}

#[tauri::command]
fn copy_clipboard_history_item(text: String) -> Result<(), String> {
    clipboard::set_clipboard_text(&text)
}

#[tauri::command]
fn clear_clipboard_history(state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut guard = state.clipboard_history.lock().map_err(|e| e.to_string())?;
        guard.clear();
        save_clipboard_history(&state.data_dir, &guard);
    }
    Ok(())
}

#[tauri::command]
async fn send_push_notification(
    state: State<'_, AppState>,
    peer_id: String,
    title: String,
    body: String,
    priority: Option<String>,
) -> Result<(), String> {
    let trimmed_body = body.trim();
    if trimmed_body.is_empty() {
        return Err("El mensaje de la notificación no puede estar vacío".to_string());
    }

    let prio = priority
        .as_deref()
        .and_then(NotificationPriority::parse)
        .unwrap_or(NotificationPriority::Normal);

    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    let final_title = if title.trim().is_empty() {
        format!("SBridge • {}", identity.device.name)
    } else {
        title.trim().to_string()
    };

    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;
    if send_notification_with_priority(sock, &identity, &final_title, trimmed_body, prio)
        .await
        .is_ok()
    {
        return Ok(());
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    send_notification_with_priority(fresh_sock, &identity, &final_title, trimmed_body, prio)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_url_on_peer(
    state: State<'_, AppState>,
    peer_id: String,
    url: String,
) -> Result<(), String> {
    let trimmed = url.trim().to_string();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Solo se permiten enlaces http:// o https://".to_string());
    }
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();

    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;
    if send_open_url(sock, &identity, &trimmed).await.is_ok() {
        return Ok(());
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    send_open_url(fresh_sock, &identity, &trimmed)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(crate) fn open_url_in_browser(url: &str) {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(trimmed).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "android")]
    {
        use jni::objects::{JClass, JObject, JValue};
        use jni::JavaVM;

        let ctx = ndk_context::android_context();
        let Ok(vm) = (unsafe { JavaVM::from_raw(ctx.vm().cast()) }) else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        let context = unsafe { JObject::from_raw(ctx.context().cast()) };
        let Ok(class_loader_val) = env.call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]) else {
            return;
        };
        let Ok(class_loader) = class_loader_val.l() else {
            return;
        };
        let Ok(class_name) = env.new_string("com.sbridge.app.MainActivity") else {
            return;
        };
        let Ok(class_obj_val) = env.call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        ) else {
            return;
        };
        let Ok(class_obj) = class_obj_val.l() else {
            return;
        };
        let Ok(j_url) = env.new_string(trimmed) else {
            return;
        };
        let _ = env.call_static_method(
            JClass::from(class_obj),
            "openUrl",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(&context), JValue::Object(&j_url)],
        );
    }
}

#[tauri::command]
fn set_active_media_peer(state: State<'_, AppState>, peer_id: Option<String>) -> Result<(), String> {
    let parsed = match peer_id {
        Some(id) if !id.trim().is_empty() => Some(Uuid::parse_str(&id).map_err(|e| e.to_string())?),
        _ => None,
    };
    if let Ok(mut guard) = state.active_media_peer_id.lock() {
        *guard = parsed;
    }
    #[cfg(target_os = "android")]
    if parsed.is_none() {
        let _ = clear_android_remote_media();
    }
    Ok(())
}

#[tauri::command]
async fn send_media_control_to_peer(
    state: State<'_, AppState>,
    peer_id: String,
    action: MediaAction,
) -> Result<(), String> {
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.active_media_peer_id.lock() {
        *guard = Some(target_uuid);
    }
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();

    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;
    if send_media_control(sock, &identity, action).await.is_ok() {
        return Ok(());
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    send_media_control(fresh_sock, &identity, action)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_peer_media_status(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<MediaStatus, String> {
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    if let Ok(mut guard) = state.active_media_peer_id.lock() {
        *guard = Some(target_uuid);
    }
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();
    #[cfg(target_os = "android")]
    let peer_name = state
        .store
        .lock()
        .ok()
        .and_then(|g| g.list().iter().find(|p| p.id == target_uuid).map(|p| p.name.clone()))
        .unwrap_or_else(|| "PC".to_string());

    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;
    if let Ok(status) = query_media_status(sock, &identity).await {
        #[cfg(target_os = "android")]
        let _ = sync_android_remote_media(target_uuid, &peer_name, &status);
        return Ok(status);
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    let status = query_media_status(fresh_sock, &identity)
        .await
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    let _ = sync_android_remote_media(target_uuid, &peer_name, &status);
    Ok(status)
}

#[cfg(target_os = "android")]
pub(crate) fn sync_android_remote_media(
    peer_id: Uuid,
    peer_name: &str,
    status: &MediaStatus,
) -> Result<(), String> {
    use jni::objects::{JClass, JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.SBridgeMediaController")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let j_peer_id = env.new_string(peer_id.to_string()).map_err(|e| e.to_string())?;
    let j_peer_name = env.new_string(peer_name).map_err(|e| e.to_string())?;
    let j_title = env.new_string(&status.title).map_err(|e| e.to_string())?;
    let j_artist = env.new_string(&status.artist).map_err(|e| e.to_string())?;
    let j_player = env.new_string(&status.player).map_err(|e| e.to_string())?;
    let j_artwork = match &status.artwork_base64 {
        Some(b64) if !b64.is_empty() => env.new_string(b64).map_err(|e| e.to_string())?.into(),
        _ => JObject::null(),
    };
    let pos_ms = status.position_ms.map(|v| v as i64).unwrap_or(-1);
    let dur_ms = status.duration_ms.map(|v| v as i64).unwrap_or(-1);

    env.call_static_method(
        JClass::from(class_obj),
        "updateRemoteMedia",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ZZLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJ)V",
        &[
            JValue::Object(&context),
            JValue::Object(&j_peer_id),
            JValue::Object(&j_peer_name),
            JValue::Bool(if status.active { 1 } else { 0 }),
            JValue::Bool(if status.is_playing { 1 } else { 0 }),
            JValue::Object(&j_title),
            JValue::Object(&j_artist),
            JValue::Object(&j_player),
            JValue::Object(&j_artwork),
            JValue::Long(pos_ms),
            JValue::Long(dur_ms),
        ],
    )
    .map_err(|e| format!("Error actualizando MediaSession: {e}"))?;
    Ok(())
}

#[cfg(target_os = "android")]
pub(crate) fn clear_android_remote_media() -> Result<(), String> {
    use jni::objects::{JClass, JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.SBridgeMediaController")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    env.call_static_method(
        JClass::from(class_obj),
        "clearRemoteMedia",
        "(Landroid/content/Context;)V",
        &[JValue::Object(&context)],
    )
    .map_err(|e| format!("Error limpiando MediaSession: {e}"))?;
    Ok(())
}

#[cfg(target_os = "android")]
pub(crate) fn cached_peer_addrs_for_uuid(state: &AppState, target_uuid: Uuid) -> Vec<SocketAddr> {
    let mut candidates: Vec<SocketAddr> = state
        .peer_addrs
        .lock()
        .ok()
        .and_then(|g| g.get(&target_uuid).cloned())
        .unwrap_or_default();
    if let Ok(store_guard) = state.store.lock() {
        if let Some(tp) = store_guard.list().iter().find(|p| p.id == target_uuid) {
            for ip_str in &tp.addrs {
                if let Ok(ip) = ip_str.parse::<std::net::IpAddr>() {
                    push_unique_addr(&mut candidates, SocketAddr::new(ip, DEFAULT_PORT), false);
                }
            }
        }
    }
    candidates
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_com_sbridge_app_SBridgeMediaController_nativeOnRemoteMediaAction(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    peer_id: jni::objects::JString,
    action: jni::objects::JString,
) {
    let Ok(peer_id_str) = env.get_string(&peer_id).map(String::from) else {
        return;
    };
    let Ok(action_str) = env.get_string(&action).map(String::from) else {
        return;
    };
    let Ok(target_uuid) = Uuid::parse_str(&peer_id_str) else {
        return;
    };
    let media_action = match action_str.as_str() {
        "play_pause" => MediaAction::PlayPause,
        "next" => MediaAction::Next,
        "previous" => MediaAction::Previous,
        "stop" => MediaAction::Stop,
        other => {
            if let Some(ms_str) = other.strip_prefix("seek:") {
                if let Ok(position_ms) = ms_str.parse::<u64>() {
                    MediaAction::Seek { position_ms }
                } else {
                    return;
                }
            } else {
                return;
            }
        }
    };
    let Some(app) = ANDROID_APP_HANDLE.get().cloned() else {
        return;
    };

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let identity = match state.identity.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        let peer_name = state
            .store
            .lock()
            .ok()
            .and_then(|g| g.list().iter().find(|p| p.id == target_uuid).map(|p| p.name.clone()))
            .unwrap_or_else(|| "PC".to_string());

        let mut sent_sock = None;
        for sock in cached_peer_addrs_for_uuid(&state, target_uuid) {
            if send_media_control(sock, &identity, media_action).await.is_ok() {
                sent_sock = Some(sock);
                break;
            }
        }
        if sent_sock.is_none() {
            if let Ok(fresh_sock) = discover_and_cache_peer_addr(&state, target_uuid).await {
                if send_media_control(fresh_sock, &identity, media_action).await.is_ok() {
                    sent_sock = Some(fresh_sock);
                }
            }
        }

        if let Some(sock) = sent_sock {
            tokio::time::sleep(Duration::from_millis(240)).await;
            if let Ok(status) = query_media_status(sock, &identity).await {
                let _ = sync_android_remote_media(target_uuid, &peer_name, &status);
                let _ = app.emit(
                    "sbridge://remote-media-status",
                    RemoteMediaStatusEvent {
                        peer_id: target_uuid.to_string(),
                        status,
                    },
                );
            }
        }
    });
}

#[tauri::command]
async fn send_pointer_control_to_peer(
    state: State<'_, AppState>,
    peer_id: String,
    action: PointerAction,
) -> Result<(), String> {
    let target_uuid = Uuid::parse_str(&peer_id).map_err(|e| e.to_string())?;
    let identity = state.identity.lock().map_err(|e| e.to_string())?.clone();

    let sock = resolve_trusted_peer_addr(&state, target_uuid).await?;
    if send_pointer_control(sock, &identity, action).await.is_ok() {
        return Ok(());
    }

    let fresh_sock = discover_and_cache_peer_addr(&state, target_uuid).await?;
    send_pointer_control(fresh_sock, &identity, action)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(crate) fn show_local_notification(title: &str, body: &str) {
    show_local_notification_with_priority(title, body, NotificationPriority::Normal);
}

pub(crate) fn show_local_notification_with_priority(
    title: &str,
    body: &str,
    priority: NotificationPriority,
) {
    #[cfg(target_os = "android")]
    {
        let _ = android_bridge::show_notification(title, body, priority.as_str());
    }
    #[cfg(target_os = "linux")]
    {
        let urgency = match priority {
            NotificationPriority::Low => "low",
            NotificationPriority::Normal => "normal",
            NotificationPriority::High | NotificationPriority::Urgent => "critical",
        };
        let _ = std::process::Command::new("notify-send")
            .arg("-u")
            .arg(urgency)
            .arg(title)
            .arg(body)
            .spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (priority,);
        let _ = notify_rust::Notification::new()
            .summary(title)
            .body(body)
            .appname("SBridge")
            .show();
    }
    #[cfg(not(any(target_os = "android", target_os = "linux", target_os = "windows")))]
    {
        let _ = (title, body, priority);
    }
}

fn load_custom_download_dir(data_dir: &std::path::Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(data_dir.join("download_dir.txt")).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

#[tauri::command]
fn pick_download_dir() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android_bridge::call_main_activity_void("pickDownloadFolder")
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}

#[tauri::command]
fn take_picked_download_dir() -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        android_bridge::call_main_activity_string("takePickedDownloadFolder")
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(String::new())
    }
}

#[tauri::command]
fn get_download_dir(state: State<'_, AppState>) -> String {
    if cfg!(target_os = "android") {
        if let Some(custom) = load_custom_download_dir(&state.data_dir) {
            return custom.to_string_lossy().to_string();
        }
        return "Downloads/SBridge".to_string();
    }
    state
        .download_dir
        .lock()
        .map(|g| g.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[tauri::command]
fn set_download_dir(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<String, String> {
    let trimmed = path.trim();
    let cfg_path = state.data_dir.join("download_dir.txt");

    if trimmed.is_empty() {
        let _ = std::fs::remove_file(&cfg_path);
        if cfg!(target_os = "android") {
            return Ok("Downloads/SBridge".to_string());
        }
        let default_dir = app
            .path()
            .download_dir()
            .map(|d| d.join("SBridge"))
            .unwrap_or_else(|_| state.data_dir.join("received"));
        let _ = std::fs::create_dir_all(&default_dir);
        if let Ok(mut guard) = state.download_dir.lock() {
            *guard = default_dir.clone();
        }
        return Ok(default_dir.to_string_lossy().to_string());
    }

    let next_path = PathBuf::from(trimmed);
    if !cfg!(target_os = "android") {
        std::fs::create_dir_all(&next_path)
            .map_err(|e| format!("No se pudo usar la carpeta: {e}"))?;
        if let Ok(mut guard) = state.download_dir.lock() {
            *guard = next_path.clone();
        }
    }
    std::fs::create_dir_all(&state.data_dir).map_err(|e| e.to_string())?;
    std::fs::write(&cfg_path, trimmed).map_err(|e| e.to_string())?;
    Ok(trimmed.to_string())
}

#[tauri::command]
fn get_push_relay_url(state: State<'_, AppState>) -> String {
    if let Ok(raw) = std::fs::read_to_string(state.data_dir.join("push_relay.txt")) {
        let clean = raw.trim().trim_end_matches('/');
        if clean.starts_with("http://") || clean.starts_with("https://") {
            return clean.to_string();
        }
    }
    String::new()
}

#[tauri::command]
fn set_push_relay_url(url: String, state: State<'_, AppState>) -> Result<String, String> {
    let trimmed = url.trim().trim_end_matches('/');
    let final_url = if trimmed.is_empty() {
        let _ = std::fs::remove_file(state.data_dir.join("push_relay.txt"));
        relay::DEFAULT_RELAY_BASE_URL.to_string()
    } else if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        std::fs::create_dir_all(&state.data_dir).map_err(|e| e.to_string())?;
        std::fs::write(state.data_dir.join("push_relay.txt"), trimmed)
            .map_err(|e| e.to_string())?;
        trimmed.to_string()
    } else {
        return Err("La URL debe iniciar con https:// o http://".to_string());
    };

    #[cfg(target_os = "android")]
    {
        let _ = android_bridge::set_relay_base_url(&final_url);
        let id_for_fcm = state.identity.clone();
        let store_for_fcm = state.store.clone();
        tauri::async_runtime::spawn(async move {
            android_bridge::register_fcm_signed(id_for_fcm, store_for_fcm).await;
        });
    }

    Ok(final_url)
}

#[tauri::command]
fn get_battery_optimization_status() -> bool {
    #[cfg(target_os = "android")]
    {
        call_battery_check_android().unwrap_or(true)
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

#[tauri::command]
fn request_battery_optimization_exemption() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        call_battery_request_android()
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}

#[tauri::command]
fn get_autostart_status() -> bool {
    autostart::get_autostart_status()
}

#[tauri::command]
fn set_autostart_enabled(enabled: bool) -> Result<bool, String> {
    autostart::set_autostart_enabled(enabled)
}

#[tauri::command]
fn get_notification_listener_status() -> bool {
    #[cfg(target_os = "android")]
    {
        android_bridge::call_main_activity_bool("isNotificationListenerEnabled").unwrap_or(true)
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

#[tauri::command]
fn request_notification_listener_access() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android_bridge::call_main_activity_void("requestNotificationListenerAccess")
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}

#[tauri::command]
fn open_notification_settings() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        android_bridge::call_main_activity_void("openNotificationSettings")
    }
    #[cfg(not(target_os = "android"))]
    {
        Ok(())
    }
}

#[cfg(target_os = "android")]
fn call_battery_check_android() -> Result<bool, String> {
    use jni::objects::{JClass, JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    env.call_static_method(
        JClass::from(class_obj),
        "isIgnoringBatteryOptimizations",
        "(Landroid/content/Context;)Z",
        &[JValue::Object(&context)],
    )
    .map_err(|e| e.to_string())?
    .z()
    .map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn call_battery_request_android() -> Result<(), String> {
    use jni::objects::{JClass, JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    env.call_static_method(
        JClass::from(class_obj),
        "requestIgnoreBatteryOptimizations",
        "(Landroid/content/Context;)V",
        &[JValue::Object(&context)],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn take_pending_shared_files() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        take_shared_array_android("takeSharedFiles").unwrap_or_default()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

#[tauri::command]
fn take_pending_shared_texts() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        take_shared_array_android("takeSharedTexts").unwrap_or_default()
    }
    #[cfg(not(target_os = "android"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "android")]
fn take_shared_array_android(method: &str) -> Result<Vec<String>, String> {
    use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let arr_obj = env
        .call_static_method(
            JClass::from(class_obj),
            method,
            "()[Ljava/lang/String;",
            &[],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let arr = JObjectArray::from(arr_obj);
    let len = env.get_array_length(&arr).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        let elem = env
            .get_object_array_element(&arr, i)
            .map_err(|e| e.to_string())?;
        let j_str = JString::from(elem);
        let s: String = env.get_string(&j_str).map_err(|e| e.to_string())?.into();
        out.push(s);
    }
    Ok(out)
}

#[tauri::command]
fn list_received_files(state: State<'_, AppState>) -> Result<Vec<ReceivedFileDto>, String> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        return list_downloads_android();
    }

    #[cfg(not(target_os = "android"))]
    {
        let dl_dir = state
            .download_dir
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| state.data_dir.join("received"));
        if !dl_dir.exists() {
            return Ok(Vec::new());
        }
        let mut items = Vec::new();
        collect_received_files_recursive(&dl_dir, &dl_dir, &mut items);
        items.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms));
        Ok(items)
    }
}

#[cfg(target_os = "android")]
pub(crate) fn export_to_downloads_android(source_path: &std::path::Path, file_name: &str) -> Result<String, String> {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let src_str = source_path.to_str().ok_or_else(|| "Ruta inválida".to_string())?;
    let j_src = env.new_string(src_str).map_err(|e| e.to_string())?;
    let j_name = env.new_string(file_name).map_err(|e| e.to_string())?;

    let res = env
        .call_static_method(
            JClass::from(class_obj),
            "exportToDownloads",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[
                JValue::Object(&context),
                JValue::Object(&j_src),
                JValue::Object(&j_name),
            ],
        )
        .map_err(|e| format!("Error exportando a Descargas: {e}"))?
        .l()
        .map_err(|e| e.to_string())?;

    let j_str = JString::from(res);
    let out: String = env.get_string(&j_str).map_err(|e| e.to_string())?.into();
    Ok(out)
}

#[cfg(target_os = "android")]
fn list_downloads_android() -> Result<Vec<ReceivedFileDto>, String> {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let class_name = env
        .new_string("com.sbridge.app.MainActivity")
        .map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let res = env
        .call_static_method(
            JClass::from(class_obj),
            "listDownloads",
            "(Landroid/content/Context;)Ljava/lang/String;",
            &[JValue::Object(&context)],
        )
        .map_err(|e| format!("Error listando Descargas: {e}"))?
        .l()
        .map_err(|e| e.to_string())?;

    let j_str = JString::from(res);
    let json: String = env.get_string(&j_str).map_err(|e| e.to_string())?.into();
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_received_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        use jni::objects::{JClass, JObject, JValue};
        use jni::JavaVM;

        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let context = unsafe { JObject::from_raw(ctx.context().cast()) };

        let class_loader = env
            .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        let class_name = env
            .new_string("com.sbridge.app.MainActivity")
            .map_err(|e| e.to_string())?;
        let class_obj = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;

        let j_path = env.new_string(&path).map_err(|e| e.to_string())?;
        env.call_static_method(
            JClass::from(class_obj),
            "openFile",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(&context), JValue::Object(&j_path)],
        )
        .map_err(|e| format!("No se pudo abrir el archivo: {e}"))?;
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    {
        let target = PathBuf::from(&path);
        let dl_dir = state
            .download_dir
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| state.data_dir.join("received"));
        let canonical_dir = dl_dir
            .canonicalize()
            .unwrap_or_else(|_| dl_dir.clone());
        let canonical_target = target
            .canonicalize()
            .map_err(|_| "El archivo ya no existe".to_string())?;
        if !canonical_target.starts_with(&canonical_dir) {
            return Err("Ruta fuera del directorio de descargas".to_string());
        }

        #[cfg(target_os = "linux")]
        let cmd = "xdg-open";
        #[cfg(target_os = "macos")]
        let cmd = "open";
        #[cfg(target_os = "windows")]
        let cmd = "explorer";

        std::process::Command::new(cmd)
            .arg(&canonical_target)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el archivo: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
fn delete_received_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = state;
        use jni::objects::{JClass, JObject, JValue};
        use jni::JavaVM;

        let ctx = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let context = unsafe { JObject::from_raw(ctx.context().cast()) };

        let class_loader = env
            .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        let class_name = env
            .new_string("com.sbridge.app.MainActivity")
            .map_err(|e| e.to_string())?;
        let class_obj = env
            .call_method(
                &class_loader,
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                &[JValue::Object(&class_name)],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;

        let j_path = env.new_string(&path).map_err(|e| e.to_string())?;
        env.call_static_method(
            JClass::from(class_obj),
            "deleteDownloadedFile",
            "(Landroid/content/Context;Ljava/lang/String;)Z",
            &[JValue::Object(&context), JValue::Object(&j_path)],
        )
        .map_err(|e| format!("No se pudo eliminar: {e}"))?;
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    {
        let target = PathBuf::from(&path);
        let dl_dir = state
            .download_dir
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| state.data_dir.join("received"));
        let canonical_dir = dl_dir
            .canonicalize()
            .unwrap_or_else(|_| dl_dir.clone());
        let canonical_target = target
            .canonicalize()
            .map_err(|_| "El archivo ya no existe".to_string())?;
        if !canonical_target.starts_with(&canonical_dir) {
            return Err("Ruta fuera del directorio de descargas".to_string());
        }
        std::fs::remove_file(&canonical_target).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn respond_to_offer(
    state: State<'_, AppState>,
    offer_id: String,
    accept: bool,
) -> Result<(), String> {
    let mut pending = state.pending_offers.lock().map_err(|e| e.to_string())?;
    if let Some(tx) = pending.remove(&offer_id) {
        let _ = tx.send(accept);
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());

    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !args.iter().any(|a| a == "--minimized") {
                ipc::show_main_window(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| sbridge_core::default_data_dir());
            let default_download_dir = if cfg!(target_os = "android") {
                app.path()
                    .app_cache_dir()
                    .unwrap_or_else(|_| data_dir.clone())
                    .join("incoming")
            } else {
                let dir = app
                    .path()
                    .download_dir()
                    .map(|d| d.join("SBridge"))
                    .unwrap_or_else(|_| data_dir.join("received"));
                let _ = std::fs::create_dir_all(&dir);
                dir
            };
            let initial_download_dir = load_custom_download_dir(&data_dir)
                .filter(|p| cfg!(target_os = "android") || std::fs::create_dir_all(p).is_ok())
                .unwrap_or(default_download_dir);
            let download_dir = Arc::new(Mutex::new(initial_download_dir));

            let detected_name = detect_device_name();
            let mut identity =
                load_or_create_identity(&data_dir, &detected_name, current_platform())
                    .expect("failed to load SBridge identity");
            if (identity.device.name == "sbridge-device"
                || identity.device.name == "localhost"
                || identity.device.name.trim().is_empty())
                && detected_name != "sbridge-device"
            {
                identity.device.name = detected_name;
                let _ = save_identity(&data_dir, &identity);
            }

            let identity = Arc::new(Mutex::new(identity));
            let store = Arc::new(Mutex::new(
                TrustedPeerStore::load(&data_dir).expect("failed to load trusted peers"),
            ));
            let pending_offers = Arc::new(Mutex::new(HashMap::new()));
            let peer_addrs = Arc::new(Mutex::new(load_peer_addrs(&data_dir)));
            let advertiser = Arc::new(Mutex::new(None));
            let active_clipboard_sync = Arc::new(Mutex::new(None));
            let initial_default_peer = load_default_peer_id(&data_dir);
            let active_media_peer_id = Arc::new(Mutex::new(initial_default_peer));
            let default_peer_id = Arc::new(Mutex::new(initial_default_peer));
            let clipboard_history = Arc::new(Mutex::new(load_clipboard_history(&data_dir)));

            #[cfg(target_os = "android")]
            {
                let _ = ANDROID_APP_HANDLE.set(app.handle().clone());
                let saved_relay = relay::resolve_relay_base_url(&data_dir);
                let _ = android_bridge::set_relay_base_url(&saved_relay);
                let id_for_fcm = identity.clone();
                let store_for_fcm = store.clone();
                tauri::async_runtime::spawn(async move {
                    android_bridge::register_fcm_signed(id_for_fcm, store_for_fcm).await;
                });
            }

            lan_listener::spawn_lan_listener(
                app.handle().clone(),
                identity.clone(),
                data_dir.clone(),
                store.clone(),
                pending_offers.clone(),
                peer_addrs.clone(),
                advertiser.clone(),
                active_clipboard_sync.clone(),
                download_dir.clone(),
            );

            app.manage(AppState {
                identity,
                data_dir: data_dir.clone(),
                store,
                pending_offers,
                peer_addrs,
                advertiser,
                active_clipboard_sync,
                active_media_peer_id,
                default_peer_id,
                clipboard_history,
                download_dir,
            });

            #[cfg(target_os = "android")]
            media_poller::spawn_android_media_poller(app.handle().clone());

            #[cfg(not(target_os = "android"))]
            ipc::spawn_local_ipc_server(app.handle().clone(), data_dir);

            #[cfg(not(target_os = "android"))]
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

                let show_item =
                    MenuItem::with_id(app, "show", "Abrir SBridge", true, None::<&str>)?;
                let quit_item = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

                let mut builder = TrayIconBuilder::new()
                    .menu(&menu)
                    .tooltip("SBridge — Activo en LAN")
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "show" => ipc::show_main_window(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            ipc::show_main_window(tray.app_handle());
                        }
                    });
                if let Some(icon) = app.default_window_icon() {
                    builder = builder.icon(icon.clone());
                }
                builder.build(app)?;

                let start_minimized = std::env::var("SBRIDGE_START_MINIMIZED").as_deref() == Ok("1")
                    || std::env::args().any(|a| a == "--minimized");
                if start_minimized {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.hide();
                    }
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(not(target_os = "android"))]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
            #[cfg(target_os = "android")]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            get_device_info,
            rename_device,
            scan_peers,
            check_trusted_peers_online,
            list_trusted_peers,
            get_default_peer,
            set_default_peer,
            get_push_relay_url,
            set_push_relay_url,
            get_download_dir,
            set_download_dir,
            pick_download_dir,
            take_picked_download_dir,
            unpair_peer,
            pair_peer,
            send_files_to_peer,
            send_files_to_trusted_peer,
            respond_to_offer,
            check_update,
            download_and_install_update,
            list_received_files,
            open_received_file,
            delete_received_file,
            take_pending_shared_files,
            take_pending_shared_texts,
            push_clipboard_to_peer,
            start_clipboard_sync,
            stop_clipboard_sync,
            get_clipboard_sync_status,
            list_clipboard_history,
            copy_clipboard_history_item,
            clear_clipboard_history,
            send_push_notification,
            open_url_on_peer,
            set_active_media_peer,
            send_media_control_to_peer,
            get_peer_media_status,
            send_pointer_control_to_peer,
            get_battery_optimization_status,
            request_battery_optimization_exemption,
            get_notification_listener_status,
            request_notification_listener_access,
            open_notification_settings,
            get_autostart_status,
            set_autostart_enabled,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SBridge");
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    #[test]
    fn formats_spanish_month_folders() {
        assert_eq!(month_folder_name(2026, 1), "ENE 26");
        assert_eq!(month_folder_name(2026, 12), "DIC 26");
        assert_eq!(month_folder_name(2027, 3), "MAR 27");
        assert_eq!(month_folder_name(2000, 9), "SEP 00");
    }

    #[test]
    fn converts_unix_timestamp_to_year_month() {
        // 2026-12-23T00:00:00Z
        assert_eq!(unix_secs_to_year_month(1_797_984_000), (2026, 12));
        // 2027-01-01T00:00:00Z
        assert_eq!(unix_secs_to_year_month(1_798_761_600), (2027, 1));
    }
}
