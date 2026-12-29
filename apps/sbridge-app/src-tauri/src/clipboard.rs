use std::sync::{Arc, Mutex};
use std::time::Duration;

use sbridge_core::{
    decode_base64, enable_tcp_keepalive, encode_base64, read_control_message,
    write_control_message, ControlMessage,
};

#[derive(Clone, PartialEq, Eq)]
pub enum ClipboardContent {
    Text(String),
    Image { mime: String, bytes: Vec<u8> },
}
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::net::TcpStream;
use tokio::sync::{oneshot, Notify};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardSyncStatusEvent {
    pub active: bool,
    pub peer_id: Option<String>,
    pub peer_name: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardReceivedEvent {
    pub peer_name: String,
    pub text: String,
}

pub struct ClipboardSyncSession {
    pub peer_id: String,
    pub peer_name: String,
    stop_tx: Option<oneshot::Sender<()>>,
}

impl ClipboardSyncSession {
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn get_clipboard_text() -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        get_clipboard_android()
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Ok(output) = std::process::Command::new("wl-paste")
                .arg("--no-newline")
                .output()
            {
                if output.status.success() {
                    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
                }
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.contains("Nothing is copied") {
                    return Ok(String::new());
                }
            }
        }
        let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        match cb.get_text() {
            Ok(text) => Ok(text),
            Err(arboard::Error::ContentNotAvailable) => Ok(String::new()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        set_clipboard_android(text)
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            use std::io::Write;
            use std::process::{Command, Stdio};
            if let Ok(mut child) = Command::new("wl-copy")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                if let Ok(status) = child.wait() {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
        }
        let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        cb.set_text(text.to_string()).map_err(|e| e.to_string())
    }
}

pub fn get_clipboard_content() -> Result<Option<ClipboardContent>, String> {
    #[cfg(target_os = "android")]
    {
        if let Ok(bytes) = get_clipboard_image_android() {
            if !bytes.is_empty() {
                return Ok(Some(ClipboardContent::Image {
                    mime: "image/png".to_string(),
                    bytes,
                }));
            }
        }
        let text = get_clipboard_android()?;
        if text.is_empty() {
            Ok(None)
        } else {
            Ok(Some(ClipboardContent::Text(text)))
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            if let Ok(types_out) = std::process::Command::new("wl-paste")
                .arg("--list-types")
                .output()
            {
                if types_out.status.success() {
                    let types = String::from_utf8_lossy(&types_out.stdout);
                    for mime in ["image/png", "image/jpeg"] {
                        if types.lines().any(|line| line.trim() == mime) {
                            if let Ok(img_out) = std::process::Command::new("wl-paste")
                                .args(["--type", mime])
                                .output()
                            {
                                if img_out.status.success() && !img_out.stdout.is_empty() {
                                    return Ok(Some(ClipboardContent::Image {
                                        mime: mime.to_string(),
                                        bytes: img_out.stdout,
                                    }));
                                }
                            }
                        }
                    }
                    let has_text = types.lines().any(|line| {
                        let t = line.trim();
                        t.starts_with("text/") || t == "UTF8_STRING" || t == "STRING"
                    });
                    if !has_text {
                        return Ok(None);
                    }
                    if let Ok(output) = std::process::Command::new("wl-paste")
                        .arg("--no-newline")
                        .output()
                    {
                        if output.status.success() {
                            let text = String::from_utf8_lossy(&output.stdout).into_owned();
                            return Ok(if text.is_empty() {
                                None
                            } else {
                                Some(ClipboardContent::Text(text))
                            });
                        }
                    }
                    return Ok(None);
                }
                let stderr = String::from_utf8_lossy(&types_out.stderr);
                if stderr.contains("Nothing is copied") {
                    return Ok(None);
                }
            }
        }
        let text = get_clipboard_text()?;
        if !text.is_empty() {
            return Ok(Some(ClipboardContent::Text(text)));
        }
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(img) = cb.get_image() {
                if let Some(rgba) =
                    image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
                {
                    let mut out = Vec::new();
                    if image::DynamicImage::ImageRgba8(rgba)
                        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                        .is_ok()
                        && !out.is_empty()
                    {
                        return Ok(Some(ClipboardContent::Image {
                            mime: "image/png".to_string(),
                            bytes: out,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }
}

pub fn set_clipboard_image(mime: &str, bytes: &[u8]) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        set_clipboard_image_android(mime, bytes)
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            use std::io::Write;
            use std::process::{Command, Stdio};
            if let Ok(mut child) = Command::new("wl-copy")
                .args(["--type", mime])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(bytes);
                }
                if let Ok(status) = child.wait() {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
        }
        let _ = mime;
        let dyn_img = image::load_from_memory(bytes)
            .map_err(|e| format!("No se pudo decodificar la imagen: {e}"))?;
        let rgba = dyn_img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let img_data = arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: std::borrow::Cow::Owned(rgba.into_raw()),
        };
        let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        cb.set_image(img_data).map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "android")]
fn get_clipboard_image_android() -> Result<Vec<u8>, String> {
    use jni::objects::{JByteArray, JClass, JObject, JValue};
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
            "getClipboardImage",
            "(Landroid/content/Context;)[B",
            &[JValue::Object(&context)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let arr = JByteArray::from(res);
    env.convert_byte_array(arr).map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn set_clipboard_image_android(mime: &str, bytes: &[u8]) -> Result<(), String> {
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

    let j_bytes = env.byte_array_from_slice(bytes).map_err(|e| e.to_string())?;
    let j_mime = env.new_string(mime).map_err(|e| e.to_string())?;
    env.call_static_method(
        JClass::from(class_obj),
        "setClipboardImage",
        "(Landroid/content/Context;[BLjava/lang/String;)V",
        &[
            JValue::Object(&context),
            JValue::Object(&j_bytes),
            JValue::Object(&j_mime),
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(target_os = "android")]
fn get_clipboard_android() -> Result<String, String> {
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
            "getClipboardText",
            "(Landroid/content/Context;)Ljava/lang/String;",
            &[JValue::Object(&context)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    let j_str = JString::from(res);
    let text: String = env.get_string(&j_str).map_err(|e| e.to_string())?.into();
    Ok(text)
}

#[cfg(target_os = "android")]
fn set_clipboard_android(text: &str) -> Result<(), String> {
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

    let j_text = env.new_string(text).map_err(|e| e.to_string())?;
    env.call_static_method(
        JClass::from(class_obj),
        "setClipboardText",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        &[JValue::Object(&context), JValue::Object(&j_text)],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

async fn get_clipboard_content_async() -> Result<Option<ClipboardContent>, String> {
    tokio::task::spawn_blocking(get_clipboard_content)
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
}

async fn push_if_changed(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    last_seen: &mut Option<ClipboardContent>,
    last_remote: &Arc<Mutex<Option<ClipboardContent>>>,
) -> bool {
    let Ok(Some(current)) = get_clipboard_content_async().await else {
        return true;
    };
    if last_seen.as_ref() == Some(&current) {
        return true;
    }
    *last_seen = Some(current.clone());

    let is_echo = last_remote
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .as_ref()
        == Some(&current);
    if is_echo {
        return true;
    }

    let msg = match current {
        ClipboardContent::Text(text) => ControlMessage::ClipboardSyncUpdate { text },
        ClipboardContent::Image { mime, bytes } => ControlMessage::ClipboardSyncImage {
            mime,
            data_base64: encode_base64(&bytes),
        },
    };
    write_control_message(writer, &msg).await.is_ok()
}

pub fn start_clipboard_sync_loop(
    app: AppHandle,
    active_sync: Arc<Mutex<Option<ClipboardSyncSession>>>,
    peer_id: String,
    peer_name: String,
    stream: TcpStream,
) {
    if let Err(e) = enable_tcp_keepalive(&stream, Duration::from_secs(20), Duration::from_secs(5)) {
        eprintln!("[sbridge] No se pudo activar TCP keepalive en ClipboardSync: {e}");
    }
    eprintln!("[sbridge] ClipboardSync iniciado con {peer_name} ({peer_id})");

    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();

    if let Ok(mut guard) = active_sync.lock() {
        if let Some(mut prev) = guard.take() {
            prev.stop();
        }
        *guard = Some(ClipboardSyncSession {
            peer_id: peer_id.clone(),
            peer_name: peer_name.clone(),
            stop_tx: Some(stop_tx),
        });
    }

    let _ = app.emit(
        "sbridge://clipboard-sync-status",
        ClipboardSyncStatusEvent {
            active: true,
            peer_id: Some(peer_id.clone()),
            peer_name: Some(peer_name.clone()),
        },
    );

    let (mut reader, mut writer) = stream.into_split();
    let last_remote: Arc<Mutex<Option<ClipboardContent>>> = Arc::new(Mutex::new(None));
    let reader_closed = Arc::new(Notify::new());

    let app_reader = app.clone();
    let peer_name_reader = peer_name.clone();
    let remote_guard = last_remote.clone();
    let closed_notify = reader_closed.clone();

    tauri::async_runtime::spawn(async move {
        loop {
            match read_control_message(&mut reader).await {
                Ok(ControlMessage::ClipboardSyncUpdate { text }) => {
                    if let Ok(mut g) = remote_guard.lock() {
                        *g = Some(ClipboardContent::Text(text.clone()));
                    }
                    let text_for_set = text.clone();
                    let set_ok = tokio::task::spawn_blocking(move || set_clipboard_text(&text_for_set))
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .is_some();
                    if set_ok {
                        crate::record_clipboard_history(&app_reader, &peer_name_reader, &text);
                        let _ = app_reader.emit(
                            "sbridge://clipboard-received",
                            ClipboardReceivedEvent {
                                peer_name: peer_name_reader.clone(),
                                text,
                            },
                        );
                    }
                }
                Ok(ControlMessage::ClipboardSyncImage { mime, data_base64 }) => {
                    if let Ok(bytes) = decode_base64(&data_base64) {
                        if let Ok(mut g) = remote_guard.lock() {
                            *g = Some(ClipboardContent::Image {
                                mime: mime.clone(),
                                bytes: bytes.clone(),
                            });
                        }
                        let mime_for_set = mime.clone();
                        let set_ok = tokio::task::spawn_blocking(move || {
                            set_clipboard_image(&mime_for_set, &bytes)
                        })
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .is_some();
                        if set_ok {
                            let _ = app_reader.emit(
                                "sbridge://clipboard-received",
                                ClipboardReceivedEvent {
                                    peer_name: peer_name_reader.clone(),
                                    text: "[Imagen recibida]".to_string(),
                                },
                            );
                        }
                    }
                }
                Ok(ControlMessage::ClipboardSyncStop) => {
                    eprintln!("[sbridge] ClipboardSync detenido por {peer_name_reader}");
                    break;
                }
                Err(e) => {
                    eprintln!("[sbridge] ClipboardSync desconectado de {peer_name_reader}: {e}");
                    break;
                }
                Ok(_) => {}
            }
        }
        closed_notify.notify_waiters();
    });

    let active_cleanup = active_sync;
    let peer_id_cleanup = peer_id;

    tauri::async_runtime::spawn(async move {
        let mut last_seen = get_clipboard_content_async().await.ok().flatten();
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut session_ended = false;

        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            use std::process::Stdio;
            use tokio::io::{AsyncBufReadExt, BufReader};

            if let Ok(mut child) = tokio::process::Command::new("wl-paste")
                .args(["--watch", "echo", "changed"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
            {
                if let Some(stdout) = child.stdout.take() {
                    let mut lines = BufReader::new(stdout).lines();
                    loop {
                        tokio::select! {
                            _ = &mut stop_rx => {
                                let _ = write_control_message(&mut writer, &ControlMessage::ClipboardSyncStop).await;
                                session_ended = true;
                                break;
                            }
                            _ = reader_closed.notified() => {
                                session_ended = true;
                                break;
                            }
                            line = lines.next_line() => {
                                match line {
                                    Ok(Some(_)) => {
                                        if !push_if_changed(&mut writer, &mut last_seen, &last_remote).await {
                                            session_ended = true;
                                            break;
                                        }
                                    }
                                    Ok(None) | Err(_) => {
                                        eprintln!("[sbridge] wl-paste --watch finalizó; cambiando a sondeo.");
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = child.kill().await;
            }
        }

        if !session_ended {
            let mut interval = tokio::time::interval(Duration::from_millis(1000));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = &mut stop_rx => {
                        let _ = write_control_message(&mut writer, &ControlMessage::ClipboardSyncStop).await;
                        break;
                    }
                    _ = reader_closed.notified() => {
                        break;
                    }
                    _ = interval.tick() => {
                        if !push_if_changed(&mut writer, &mut last_seen, &last_remote).await {
                            break;
                        }
                    }
                }
            }
        }

        if let Ok(mut guard) = active_cleanup.lock() {
            if guard.as_ref().map(|s| s.peer_id.as_str()) == Some(peer_id_cleanup.as_str()) {
                *guard = None;
            }
        }
        let _ = app.emit(
            "sbridge://clipboard-sync-status",
            ClipboardSyncStatusEvent {
                active: false,
                peer_id: None,
                peer_name: None,
            },
        );
    });
}
