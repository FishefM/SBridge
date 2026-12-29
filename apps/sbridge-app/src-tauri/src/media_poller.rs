use std::time::Duration;

use sbridge_core::{query_media_status, MediaStatus};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use crate::{
    cached_peer_addrs_for_uuid, clear_android_remote_media, sync_android_remote_media, AppState,
    RemoteMediaStatusEvent,
};

pub fn spawn_android_media_poller(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut last_synced: Option<(Uuid, MediaStatus)> = None;
        let mut next_delay = Duration::from_secs(5);
        let mut offline_streak: u32 = 0;
        loop {
            tokio::time::sleep(next_delay).await;
            let state = app.state::<AppState>();

            let target_info: Option<(Uuid, String)> = {
                let active_id = state
                    .active_media_peer_id
                    .lock()
                    .ok()
                    .and_then(|g| *g)
                    .or_else(|| state.default_peer_id.lock().ok().and_then(|g| *g));
                let store_guard = state.store.lock().ok();
                if let Some(store) = store_guard {
                    if let Some(id) = active_id {
                        store
                            .list()
                            .iter()
                            .find(|p| p.id == id)
                            .map(|p| (p.id, p.name.clone()))
                    } else {
                        store
                            .list()
                            .iter()
                            .find(|p| {
                                matches!(
                                    p.platform,
                                    sbridge_core::DevicePlatform::Linux
                                        | sbridge_core::DevicePlatform::Windows
                                )
                            })
                            .map(|p| (p.id, p.name.clone()))
                    }
                } else {
                    None
                }
            };

            let Some((peer_id, peer_name)) = target_info else {
                if last_synced.as_ref().is_some_and(|(_, s)| s.active) {
                    let _ = clear_android_remote_media();
                    last_synced = None;
                }
                next_delay = Duration::from_secs(30);
                continue;
            };

            let addrs = cached_peer_addrs_for_uuid(&state, peer_id);
            if addrs.is_empty() {
                next_delay = Duration::from_secs(30);
                continue;
            }
            let identity = match state.identity.lock() {
                Ok(g) => g.clone(),
                Err(_) => continue,
            };

            let mut queried: Option<MediaStatus> = None;
            for sock in addrs {
                if let Ok(Ok(status)) =
                    tokio::time::timeout(Duration::from_secs(2), query_media_status(sock, &identity))
                        .await
                {
                    queried = Some(status);
                    break;
                }
            }

            let Some(status) = queried else {
                offline_streak = offline_streak.saturating_add(1);
                next_delay = match offline_streak {
                    1 => Duration::from_secs(15),
                    2 => Duration::from_secs(30),
                    _ => Duration::from_secs(60),
                };
                continue;
            };

            offline_streak = 0;
            next_delay = if status.active && status.is_playing {
                Duration::from_secs(5)
            } else if status.active {
                Duration::from_secs(15)
            } else {
                Duration::from_secs(20)
            };

            let changed = match &last_synced {
                Some((prev_id, prev_status)) => *prev_id != peer_id || *prev_status != status,
                None => status.active,
            };

            if changed {
                let _ = sync_android_remote_media(peer_id, &peer_name, &status);
                let _ = app.emit(
                    "sbridge://remote-media-status",
                    RemoteMediaStatusEvent {
                        peer_id: peer_id.to_string(),
                        status: status.clone(),
                    },
                );
                last_synced = Some((peer_id, status));
            }
        }
    });
}
