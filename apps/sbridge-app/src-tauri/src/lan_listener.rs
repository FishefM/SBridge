use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sbridge_core::{
    bind_lan_listener, decode_base64, normalize_peer_ip, receive_connection, write_control_message,
    ControlMessage, LocalIdentity, MdnsAdvertiser, ReceiveOutcome, TrustedPeerStore, DEFAULT_PORT,
};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use uuid::Uuid;

#[cfg(target_os = "android")]
use crate::android_bridge;
use crate::clipboard;
#[cfg(not(target_os = "android"))]
use crate::downloads::current_month_folder;
#[cfg(target_os = "android")]
use crate::export_to_downloads_android;
use crate::media;
use crate::pointer;
use crate::{
    open_url_in_browser, record_clipboard_history, record_peer_addr, show_local_notification,
    show_local_notification_with_priority, stop_sync_for_app, IncomingOfferEvent,
    MediaControlReceivedEvent, NotificationReceivedEvent, PeerUnpairedEvent, ProgressEvent,
    TransferReceivedEvent, UrlOpenedEvent,
};

pub fn spawn_lan_listener(
    app: AppHandle,
    identity: Arc<Mutex<LocalIdentity>>,
    data_dir: PathBuf,
    store: Arc<Mutex<TrustedPeerStore>>,
    pending_offers: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    peer_addrs: Arc<Mutex<HashMap<Uuid, Vec<SocketAddr>>>>,
    advertiser: Arc<Mutex<Option<MdnsAdvertiser>>>,
    active_clipboard_sync: Arc<Mutex<Option<clipboard::ClipboardSyncSession>>>,
    output_dir: Arc<Mutex<PathBuf>>,
) {
    tauri::async_runtime::spawn(async move {
        let mut listener_opt = None;
        for attempt in 1..=5 {
            match bind_lan_listener(DEFAULT_PORT) {
                Ok(l) => {
                    listener_opt = Some(l);
                    break;
                }
                Err(e) => {
                    eprintln!("Error abriendo puerto {DEFAULT_PORT} (intento {attempt}/5): {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
        let Some(listener) = listener_opt else {
            eprintln!("No se pudo abrir el puerto {DEFAULT_PORT} tras 5 intentos.");
            return;
        };
        let Ok(bound_port) = listener.local_addr().map(|a| a.port()) else {
            return;
        };
        eprintln!("[sbridge] Receptor LAN escuchando en puerto {bound_port}");
        if let Ok(id_guard) = identity.lock() {
            if let Ok(mut adv_guard) = advertiser.lock() {
                *adv_guard = MdnsAdvertiser::register(&id_guard.device, bound_port).ok();
            }
        }

        let conn_limit = Arc::new(tokio::sync::Semaphore::new(64));

        loop {
            let Ok((stream, remote_addr)) = listener.accept().await else {
                continue;
            };
            let Ok(permit) = conn_limit.clone().try_acquire_owned() else {
                eprintln!("[sbridge] Límite de conexiones simultáneas alcanzado, descartando {remote_addr}");
                continue;
            };

            let app = app.clone();
            let identity = identity.clone();
            let data_dir = data_dir.clone();
            let store = store.clone();
            let pending_offers = pending_offers.clone();
            let peer_addrs = peer_addrs.clone();
            let active_clipboard_sync = active_clipboard_sync.clone();
            let output_dir = output_dir.clone();

            tauri::async_runtime::spawn(async move {
                let _permit = permit;
                let remote_addr =
                    SocketAddr::new(normalize_peer_ip(remote_addr.ip()), remote_addr.port());
                let local_identity = match identity.lock() {
                    Ok(g) => g.clone(),
                    Err(_) => return,
                };
                let mut local_store = match store.lock() {
                    Ok(g) => g.clone(),
                    Err(_) => return,
                };

                let app_ref = app.clone();
                let pending_ref = pending_offers.clone();
                #[cfg(not(target_os = "android"))]
                let month_folder = current_month_folder();
                let current_output_dir = output_dir
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_else(|_| data_dir.join("received"));
                #[cfg(not(target_os = "android"))]
                let target_output_dir = current_output_dir.join(&month_folder);
                #[cfg(target_os = "android")]
                let target_output_dir = current_output_dir;
                let outcome = receive_connection(
                    stream,
                    &local_identity,
                    &mut local_store,
                    &target_output_dir,
                    |peer, offer| {
                        let offer_id = Uuid::new_v4().to_string();
                        let (tx, rx) = oneshot::channel();
                        if let Ok(mut map) = pending_ref.lock() {
                            map.insert(offer_id.clone(), tx);
                        }
                        let (file_count, total_bytes, is_pair_only) = match offer {
                            None => (0, 0, true),
                            Some((files, total)) => (files.len(), total, false),
                        };
                        if is_pair_only {
                            show_local_notification(
                                "SBridge • Solicitud de emparejamiento",
                                &format!(
                                    "{} ({}) • huella {} quiere emparejarse. Abre SBridge para responder.",
                                    peer.name,
                                    peer.platform,
                                    peer.short_fingerprint()
                                ),
                            );
                        } else {
                            show_local_notification(
                                "SBridge • Archivos entrantes",
                                &format!(
                                    "{} ({}) quiere enviar {} archivo(s). Abre SBridge para responder.",
                                    peer.name, peer.platform, file_count
                                ),
                            );
                        }
                        let _ = app_ref.emit(
                            "sbridge://offer",
                            IncomingOfferEvent {
                                offer_id,
                                peer_name: peer.name.clone(),
                                peer_platform: peer.platform.to_string(),
                                peer_fingerprint: peer.short_fingerprint(),
                                file_count,
                                total_bytes,
                                is_pair_only,
                            },
                        );
                        async move { rx.await.unwrap_or(false) }
                    },
                    |progress| {
                        let _ = app.emit(
                            "sbridge://progress",
                            ProgressEvent {
                                file_name: progress.file_name,
                                total_transferred: progress.total_bytes_transferred,
                                total_bytes: progress.total_bytes,
                            },
                        );
                    },
                )
                .await;

                match outcome {
                    Err(e) => {
                        let is_probe_eof = matches!(
                            &e,
                            sbridge_core::SBridgeError::Io(io)
                                if matches!(
                                    io.kind(),
                                    std::io::ErrorKind::UnexpectedEof
                                        | std::io::ErrorKind::ConnectionReset
                                        | std::io::ErrorKind::BrokenPipe
                                )
                        );
                        if !is_probe_eof {
                            eprintln!("[sbridge] Error en conexión desde {remote_addr}: {e}");
                        }
                    }
                    Ok(outcome) => {
                        let sync_peer_into_store = |peer: &sbridge_core::DeviceIdentity, is_unpair: bool, ensure_trusted: bool| {
                            if let Ok(mut guard) = store.lock() {
                                if is_unpair {
                                    let _ = guard.remove_by_name_or_id(&peer.id.to_string());
                                } else {
                                    if ensure_trusted && !guard.is_trusted(peer.id, &peer.public_key_hex) {
                                        let _ = guard.trust_peer(peer);
                                    }
                                    if let Some(updated) = local_store.list().iter().find(|p| p.id == peer.id) {
                                        let _ = guard.update_peer_addrs(peer.id, &updated.addrs);
                                    }
                                }
                            }
                        };
                        match &outcome {
                            ReceiveOutcome::Paired(peer) => sync_peer_into_store(peer, false, true),
                            ReceiveOutcome::Transferred { peer, .. } => sync_peer_into_store(peer, false, true),
                            ReceiveOutcome::Unpaired { peer } => sync_peer_into_store(peer, true, false),
                            ReceiveOutcome::ClipboardPushed { peer, .. }
                            | ReceiveOutcome::ClipboardImagePushed { peer, .. }
                            | ReceiveOutcome::ClipboardSync { peer, .. }
                            | ReceiveOutcome::NotificationPushed { peer, .. }
                            | ReceiveOutcome::MediaControlled { peer, .. }
                            | ReceiveOutcome::MediaStatusRequested { peer, .. }
                            | ReceiveOutcome::PointerControlled { peer, .. }
                            | ReceiveOutcome::UrlOpened { peer, .. } => {
                                sync_peer_into_store(peer, false, false)
                            }
                        }
                        let _ = app.emit("sbridge://trusted-updated", ());
                        match outcome {
                            ReceiveOutcome::Paired(peer) => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                #[cfg(target_os = "android")]
                                {
                                    let id_for_fcm = identity.clone();
                                    let store_for_fcm = store.clone();
                                    tauri::async_runtime::spawn(async move {
                                        android_bridge::register_fcm_signed(id_for_fcm, store_for_fcm).await;
                                    });
                                }
                            }
                            ReceiveOutcome::Transferred { peer, files } => {
                                #[cfg(target_os = "android")]
                                for file_path in &files {
                                    let file_name = file_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("archivo");
                                    if export_to_downloads_android(file_path, file_name).is_ok() {
                                        let _ = std::fs::remove_file(file_path);
                                    }
                                }
                                #[cfg(not(target_os = "android"))]
                                show_local_notification(
                                    "SBridge • Archivo recibido",
                                    &format!(
                                        "{} archivo(s) de {} en Descargas/SBridge/{}",
                                        files.len(),
                                        peer.name,
                                        month_folder
                                    ),
                                );
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                let _ = app.emit(
                                    "sbridge://transfer-received",
                                    TransferReceivedEvent {
                                        peer_name: peer.name,
                                        file_count: files.len(),
                                    },
                                );
                            }
                            ReceiveOutcome::ClipboardPushed { peer, text } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                if let Err(e) = clipboard::set_clipboard_text(&text) {
                                    eprintln!("Error al escribir en el portapapeles: {e}");
                                }
                                record_clipboard_history(&app, &peer.name, &text);
                                let _ = app.emit(
                                    "sbridge://clipboard-received",
                                    clipboard::ClipboardReceivedEvent {
                                        peer_name: peer.name,
                                        text,
                                    },
                                );
                            }
                            ReceiveOutcome::ClipboardImagePushed {
                                peer,
                                mime,
                                data_base64,
                            } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                match decode_base64(&data_base64) {
                                    Ok(bytes) => {
                                        if let Err(e) = clipboard::set_clipboard_image(&mime, &bytes) {
                                            eprintln!("Error al escribir imagen en el portapapeles: {e}");
                                        }
                                        let _ = app.emit(
                                            "sbridge://clipboard-received",
                                            clipboard::ClipboardReceivedEvent {
                                                peer_name: peer.name,
                                                text: "[Imagen recibida]".to_string(),
                                            },
                                        );
                                    }
                                    Err(e) => {
                                        eprintln!("Error decodificando imagen base64: {e}");
                                    }
                                }
                            }
                            ReceiveOutcome::ClipboardSync { peer, stream } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                clipboard::start_clipboard_sync_loop(
                                    app.clone(),
                                    active_clipboard_sync.clone(),
                                    peer.id.to_string(),
                                    peer.name,
                                    stream,
                                );
                            }
                            ReceiveOutcome::NotificationPushed {
                                peer,
                                title,
                                body,
                                priority,
                            } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                show_local_notification_with_priority(&title, &body, priority);
                                let _ = app.emit(
                                    "sbridge://notification-received",
                                    NotificationReceivedEvent {
                                        peer_name: peer.name,
                                        title,
                                        body,
                                        priority: priority.as_str().to_string(),
                                    },
                                );
                            }
                            ReceiveOutcome::UrlOpened { peer, url } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                open_url_in_browser(&url);
                                let _ = app.emit(
                                    "sbridge://url-opened",
                                    UrlOpenedEvent {
                                        peer_name: peer.name,
                                        url,
                                    },
                                );
                            }
                            ReceiveOutcome::MediaControlled { peer, action } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                let _ = media::execute_media_action(action);
                                let _ = app.emit(
                                    "sbridge://media-control-received",
                                    MediaControlReceivedEvent {
                                        peer_name: peer.name,
                                        action,
                                    },
                                );
                            }
                            ReceiveOutcome::MediaStatusRequested { peer, mut stream } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                let status = media::get_local_media_status_async().await;
                                let _ = write_control_message(
                                    &mut stream,
                                    &ControlMessage::MediaStatusResponse { status },
                                )
                                .await;
                            }
                            ReceiveOutcome::PointerControlled { peer, action } => {
                                record_peer_addr(
                                    &data_dir,
                                    &peer_addrs,
                                    peer.id,
                                    SocketAddr::new(remote_addr.ip(), DEFAULT_PORT),
                                );
                                if let Err(err) = pointer::execute_pointer_action(action) {
                                    eprintln!("Error ejecutando acción de puntero: {err}");
                                }
                            }
                            ReceiveOutcome::Unpaired { peer } => {
                                let peer_id_str = peer.id.to_string();
                                let should_stop_sync = active_clipboard_sync
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.as_ref().map(|s| s.peer_id == peer_id_str))
                                    .unwrap_or(false);
                                if should_stop_sync {
                                    let _ = stop_sync_for_app(&app);
                                }
                                show_local_notification(
                                    "Dispositivo desvinculado",
                                    &format!("{} se ha desvinculado de este dispositivo.", peer.name),
                                );
                                let _ = app.emit(
                                    "sbridge://peer-unpaired",
                                    PeerUnpairedEvent {
                                        peer_name: peer.name,
                                    },
                                );
                            }
                        }
                    }
                }
            });
        }
    });
}

