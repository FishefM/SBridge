use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::{start_sync_for_peer, stop_sync_for_app};

pub fn spawn_local_ipc_server(app: AppHandle, data_dir: PathBuf) {
    #[derive(Deserialize)]
    struct IpcRequest {
        cmd: String,
        peer_id: Option<String>,
    }
    #[derive(Serialize)]
    struct IpcResponse {
        ok: bool,
        msg: String,
    }

    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            return;
        };
        if let Ok(local_addr) = listener.local_addr() {
            let _ = std::fs::write(data_dir.join("ipc_port"), local_addr.port().to_string());
        }
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let app_c = app.clone();
            tauri::async_runtime::spawn(async move {
                let (reader, mut writer) = stream.into_split();
                let mut line = String::new();
                if BufReader::new(reader).read_line(&mut line).await.is_err() {
                    return;
                }
                let resp = match serde_json::from_str::<IpcRequest>(line.trim()) {
                    Ok(req) => match req.cmd.as_str() {
                        "sync" => match req.peer_id.as_deref().map(Uuid::parse_str) {
                            Some(Ok(uuid)) => match start_sync_for_peer(&app_c, uuid).await {
                                Ok(name) => IpcResponse {
                                    ok: true,
                                    msg: format!("Sincronización automática activada con {name}."),
                                },
                                Err(e) => IpcResponse { ok: false, msg: e },
                            },
                            _ => IpcResponse {
                                ok: false,
                                msg: "peer_id inválido".to_string(),
                            },
                        },
                        "unsync" => match stop_sync_for_app(&app_c) {
                            Ok(true) => IpcResponse {
                                ok: true,
                                msg: "Sincronización automática desactivada.".to_string(),
                            },
                            Ok(false) => IpcResponse {
                                ok: true,
                                msg: "No había ninguna sincronización activa.".to_string(),
                            },
                            Err(e) => IpcResponse { ok: false, msg: e },
                        },
                        _ => IpcResponse {
                            ok: false,
                            msg: format!("Comando IPC desconocido: {}", req.cmd),
                        },
                    },
                    Err(e) => IpcResponse {
                        ok: false,
                        msg: format!("Petición IPC inválida: {e}"),
                    },
                };
                if let Ok(mut json) = serde_json::to_string(&resp) {
                    json.push('\n');
                    let _ = writer.write_all(json.as_bytes()).await;
                }
            });
        }
    });
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}
