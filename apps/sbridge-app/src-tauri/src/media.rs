use sbridge_core::{MediaAction, MediaStatus};

/// Queries the currently playing media metadata on the local operating system.
pub async fn get_local_media_status_async() -> MediaStatus {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(query_windows_media_status)
            .await
            .unwrap_or_default()
    }
    #[cfg(target_os = "linux")]
    {
        let (mut status, art_url) = tokio::task::spawn_blocking(query_linux_media_status)
            .await
            .unwrap_or_default();
        if status.artwork_base64.is_none() {
            if let Some(url) = art_url {
                status.artwork_base64 = fetch_linux_artwork(&url).await;
            }
        }
        status
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        tokio::task::spawn_blocking(get_local_media_status)
            .await
            .unwrap_or_default()
    }
}

#[cfg(not(target_os = "android"))]
fn encode_thumbnail_jpeg_base64(bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory(bytes).ok()?;
    let thumb = img.thumbnail(96, 96).to_rgb8();
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80);
    encoder.encode_image(&thumb).ok()?;
    Some(sbridge_core::encode_base64(&out))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn get_local_media_status() -> MediaStatus {
    #[cfg(target_os = "android")]
    {
        query_android_media_status()
    }
    #[cfg(not(target_os = "android"))]
    {
        MediaStatus::default()
    }
}

#[cfg(target_os = "linux")]
fn decode_file_url(url: &str) -> Option<String> {
    let raw = url.strip_prefix("file://")?;
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(target_os = "linux")]
async fn fetch_linux_artwork(url: &str) -> Option<String> {
    if url.starts_with("file://") {
        let path = decode_file_url(url)?;
        let bytes = tokio::fs::read(path).await.ok()?;
        return tokio::task::spawn_blocking(move || encode_thumbnail_jpeg_base64(&bytes))
            .await
            .ok()
            .flatten();
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(1500))
            .build()
            .ok()?;
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        if bytes.len() > 5 * 1024 * 1024 {
            return None;
        }
        return tokio::task::spawn_blocking(move || encode_thumbnail_jpeg_base64(&bytes))
            .await
            .ok()
            .flatten();
    }
    None
}

#[cfg(target_os = "linux")]
fn query_linux_media_status() -> (MediaStatus, Option<String>) {
    if let Ok(status_out) = std::process::Command::new("playerctl").arg("status").output() {
        if status_out.status.success() {
            let status_str = String::from_utf8_lossy(&status_out.stdout)
                .trim()
                .to_lowercase();
            let is_playing = status_str == "playing";
            let is_paused = status_str == "paused";
            if is_playing || is_paused {
                let meta_out = std::process::Command::new("playerctl")
                    .args([
                        "metadata",
                        "--format",
                        "{{title}}\n{{artist}}\n{{playerName}}\n{{mpris:artUrl}}\n{{mpris:length}}\n{{position}}",
                    ])
                    .output();
                let (title, artist, player, art_url, duration_ms, position_ms) = match meta_out {
                    Ok(out) if out.status.success() => {
                        let text = String::from_utf8_lossy(&out.stdout);
                        let mut lines = text.lines();
                        let title = lines.next().unwrap_or("").trim().to_string();
                        let artist = lines.next().unwrap_or("").trim().to_string();
                        let player = lines.next().unwrap_or("").trim().to_string();
                        let art = lines.next().unwrap_or("").trim().to_string();
                        let art_opt = if art.is_empty() { None } else { Some(art) };
                        let dur_us = lines
                            .next()
                            .and_then(|s| s.trim().parse::<f64>().ok())
                            .filter(|v| *v > 0.0);
                        let pos_us = lines
                            .next()
                            .and_then(|s| s.trim().parse::<f64>().ok())
                            .filter(|v| *v >= 0.0);
                        (
                            title,
                            artist,
                            player,
                            art_opt,
                            dur_us.map(|v| (v / 1000.0).round() as u64),
                            pos_us.map(|v| (v / 1000.0).round() as u64),
                        )
                    }
                    _ => (String::new(), String::new(), String::new(), None, None, None),
                };

                return (
                    MediaStatus {
                        active: !title.is_empty() || is_playing || is_paused,
                        is_playing,
                        title,
                        artist,
                        player,
                        artwork_base64: None,
                        position_ms,
                        duration_ms,
                    },
                    art_url,
                );
            }
        }
    }

    (query_linux_pactl_fallback(), None)
}

#[cfg(target_os = "linux")]
fn query_linux_pactl_fallback() -> MediaStatus {
    let Ok(out) = std::process::Command::new("pactl")
        .args(["list", "sink-inputs"])
        .output()
    else {
        return MediaStatus::default();
    };
    if !out.status.success() {
        return MediaStatus::default();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut current_corked = true;
    let mut current_app = String::new();
    let mut current_media = String::new();

    let extract_val = |line: &str| -> String {
        line.split_once('=')
            .map(|(_, v)| v.trim().trim_matches('"').to_string())
            .unwrap_or_default()
    };

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Sink Input #") {
            if !current_corked && (!current_app.is_empty() || !current_media.is_empty()) {
                return MediaStatus {
                    active: true,
                    is_playing: true,
                    title: if current_media.is_empty() {
                        current_app.clone()
                    } else {
                        current_media
                    },
                    artist: String::new(),
                    player: current_app,
                    artwork_base64: None,
                    position_ms: None,
                    duration_ms: None,
                };
            }
            current_corked = true;
            current_app.clear();
            current_media.clear();
        } else if let Some(rest) = trimmed.strip_prefix("Corked:") {
            current_corked = rest.trim().eq_ignore_ascii_case("yes");
        } else if trimmed.starts_with("application.name =") {
            current_app = extract_val(trimmed);
        } else if trimmed.starts_with("media.name =") {
            current_media = extract_val(trimmed);
        }
    }

    if !current_corked && (!current_app.is_empty() || !current_media.is_empty()) {
        return MediaStatus {
            active: true,
            is_playing: true,
            title: if current_media.is_empty() {
                current_app.clone()
            } else {
                current_media
            },
            artist: String::new(),
            player: current_app,
            artwork_base64: None,
            position_ms: None,
            duration_ms: None,
        };
    }

    MediaStatus::default()
}

#[cfg(target_os = "windows")]
fn query_windows_media_status() -> MediaStatus {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as SessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    };

    let Ok(op) = SessionManager::RequestAsync() else {
        return MediaStatus::default();
    };
    let Ok(mgr) = op.get() else {
        return MediaStatus::default();
    };

    let mut chosen = mgr.GetCurrentSession().ok();
    if chosen.is_none() {
        if let Ok(sessions) = mgr.GetSessions() {
            let mut fallback = None;
            for s in &sessions {
                let playing = s
                    .GetPlaybackInfo()
                    .and_then(|i| i.PlaybackStatus())
                    .map(|st| st == PlaybackStatus::Playing)
                    .unwrap_or(false);
                if playing {
                    chosen = Some(s);
                    break;
                }
                if fallback.is_none() {
                    fallback = Some(s);
                }
            }
            if chosen.is_none() {
                chosen = fallback;
            }
        }
    }

    let Some(session) = chosen else {
        return MediaStatus::default();
    };

    let is_playing = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .map(|st| st == PlaybackStatus::Playing)
        .unwrap_or(false);

    let mut player = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    if let Some((_, tail)) = player.rsplit_once('!') {
        player = tail.to_string();
    }

    let (title, artist, artwork_base64) = match session.TryGetMediaPropertiesAsync() {
        Ok(props_op) => match props_op.get() {
            Ok(props) => {
                let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
                let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
                let artwork = read_windows_thumbnail(&props);
                (title, artist, artwork)
            }
            Err(_) => (String::new(), String::new(), None),
        },
        Err(_) => (String::new(), String::new(), None),
    };

    let (position_ms, duration_ms) = match session.GetTimelineProperties() {
        Ok(timeline) => {
            let start = timeline.StartTime().map(|t| t.Duration).unwrap_or(0);
            let end = timeline.EndTime().map(|t| t.Duration).unwrap_or(0);
            let pos = timeline.Position().map(|t| t.Duration).unwrap_or(0);
            if end > start {
                let dur = ((end - start) / 10_000) as u64;
                let cur = ((pos - start).max(0) / 10_000) as u64;
                (Some(cur), Some(dur))
            } else {
                (None, None)
            }
        }
        Err(_) => (None, None),
    };

    MediaStatus {
        active: !title.is_empty() || is_playing,
        is_playing,
        title,
        artist,
        player,
        artwork_base64,
        position_ms,
        duration_ms,
    }
}

#[cfg(target_os = "windows")]
fn read_windows_thumbnail(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    use windows::Storage::Streams::DataReader;

    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 5 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;
    encode_thumbnail_jpeg_base64(&buf)
}

#[cfg(target_os = "android")]
fn query_android_media_status() -> MediaStatus {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let Ok(vm) = (unsafe { JavaVM::from_raw(ctx.vm().cast()) }) else {
        return MediaStatus::default();
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return MediaStatus::default();
    };
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let Ok(class_loader_val) = env.call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]) else {
        return MediaStatus::default();
    };
    let Ok(class_loader) = class_loader_val.l() else {
        return MediaStatus::default();
    };
    let Ok(cls_name) = env.new_string("com.sbridge.app.MainActivity") else {
        return MediaStatus::default();
    };
    let Ok(cls_obj_val) = env.call_method(
        &class_loader,
        "loadClass",
        "(Ljava/lang/String;)Ljava/lang/Class;",
        &[JValue::Object(&cls_name)],
    ) else {
        return MediaStatus::default();
    };
    let Ok(cls_obj) = cls_obj_val.l() else {
        return MediaStatus::default();
    };
    let cls: JClass = cls_obj.into();
    let Ok(res) = env.call_static_method(
        cls,
        "getCurrentMediaStatus",
        "(Landroid/content/Context;)Ljava/lang/String;",
        &[JValue::Object(&context)],
    ) else {
        return MediaStatus::default();
    };
    let Ok(jstr_obj) = res.l() else {
        return MediaStatus::default();
    };
    let jstr: JString = jstr_obj.into();
    let Ok(rust_str) = env.get_string(&jstr) else {
        return MediaStatus::default();
    };
    serde_json::from_str::<MediaStatus>(rust_str.to_string_lossy().trim()).unwrap_or_default()
}

/// Executes a remote media control action on the local operating system.
pub fn execute_media_action(action: MediaAction) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        execute_linux(action)
    }
    #[cfg(target_os = "windows")]
    {
        execute_windows(action)
    }
    #[cfg(target_os = "android")]
    {
        execute_android(action)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
    {
        let _ = action;
        Err("Control multimedia no soportado en esta plataforma".to_string())
    }
}

#[cfg(target_os = "linux")]
fn run_cmd(program: &str, args: &[&str]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn execute_linux(action: MediaAction) -> Result<(), String> {
    let ok = match action {
        MediaAction::PlayPause => {
            run_cmd("playerctl", &["play-pause"]) || run_cmd("xdotool", &["key", "XF86AudioPlay"])
        }
        MediaAction::Next => {
            run_cmd("playerctl", &["next"]) || run_cmd("xdotool", &["key", "XF86AudioNext"])
        }
        MediaAction::Previous => {
            run_cmd("playerctl", &["previous"]) || run_cmd("xdotool", &["key", "XF86AudioPrev"])
        }
        MediaAction::Stop => {
            run_cmd("playerctl", &["stop"]) || run_cmd("xdotool", &["key", "XF86AudioStop"])
        }
        MediaAction::VolumeUp => {
            run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%+"])
                || run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "+5%"])
                || run_cmd("xdotool", &["key", "XF86AudioRaiseVolume"])
        }
        MediaAction::VolumeDown => {
            run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"])
                || run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "-5%"])
                || run_cmd("xdotool", &["key", "XF86AudioLowerVolume"])
        }
        MediaAction::Mute => {
            run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                || run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
                || run_cmd("xdotool", &["key", "XF86AudioMute"])
        }
        MediaAction::Seek { position_ms } => {
            let secs = format!("{:.3}", position_ms as f64 / 1000.0);
            run_cmd("playerctl", &["position", &secs])
        }
    };
    if ok {
        Ok(())
    } else {
        Err("No se encontró una herramienta compatible (playerctl/wpctl/pactl/xdotool)".to_string())
    }
}

#[cfg(target_os = "windows")]
fn seek_windows_media(position_ms: u64) -> Result<(), String> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as SessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    };

    let mgr = SessionManager::RequestAsync()
        .map_err(|e| e.to_string())?
        .get()
        .map_err(|e| e.to_string())?;

    let mut chosen = mgr.GetCurrentSession().ok();
    if chosen.is_none() {
        if let Ok(sessions) = mgr.GetSessions() {
            let mut fallback = None;
            for s in &sessions {
                let playing = s
                    .GetPlaybackInfo()
                    .and_then(|i| i.PlaybackStatus())
                    .map(|st| st == PlaybackStatus::Playing)
                    .unwrap_or(false);
                if playing {
                    chosen = Some(s);
                    break;
                }
                if fallback.is_none() {
                    fallback = Some(s);
                }
            }
            if chosen.is_none() {
                chosen = fallback;
            }
        }
    }

    let session = chosen.ok_or_else(|| "Sin sesión multimedia activa en Windows".to_string())?;
    let start = session
        .GetTimelineProperties()
        .and_then(|t| t.StartTime())
        .map(|s| s.Duration)
        .unwrap_or(0);
    let target_ticks = start + (position_ms as i64) * 10_000;
    let ok = session
        .TryChangePlaybackPositionAsync(target_ticks)
        .map_err(|e| e.to_string())?
        .get()
        .map_err(|e| e.to_string())?;
    if ok {
        Ok(())
    } else {
        Err("El reproductor no soporta cambiar el tiempo".to_string())
    }
}

#[cfg(target_os = "windows")]
fn execute_windows(action: MediaAction) -> Result<(), String> {
    if let MediaAction::Seek { position_ms } = action {
        return seek_windows_media(position_ms);
    }

    #[link(name = "user32")]
    extern "system" {
        fn keybd_event(b_vk: u8, b_scan: u8, dw_flags: u32, dw_extra_info: usize);
    }

    const KEYEVENTF_KEYUP: u32 = 0x0002;
    let vk: u8 = match action {
        MediaAction::PlayPause => 0xB3, // VK_MEDIA_PLAY_PAUSE
        MediaAction::Next => 0xB0,      // VK_MEDIA_NEXT_TRACK
        MediaAction::Previous => 0xB1,  // VK_MEDIA_PREV_TRACK
        MediaAction::Stop => 0xB2,      // VK_MEDIA_STOP
        MediaAction::VolumeUp => 0xAF,  // VK_VOLUME_UP
        MediaAction::VolumeDown => 0xAE,// VK_VOLUME_DOWN
        MediaAction::Mute => 0xAD,      // VK_VOLUME_MUTE
        MediaAction::Seek { .. } => return Ok(()),
    };

    unsafe {
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn execute_android(action: MediaAction) -> Result<(), String> {
    use jni::objects::{JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

    let service_name = env.new_string("audio").map_err(|e| e.to_string())?;
    let audio_manager = env
        .call_method(
            &activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    if audio_manager.is_null() {
        return Err("AudioManager no disponible".to_string());
    }

    match action {
        MediaAction::Seek { position_ms } => {
            let class_loader = env
                .call_method(&activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                .map_err(|e| e.to_string())?
                .l()
                .map_err(|e| e.to_string())?;
            let cls_name = env
                .new_string("com.sbridge.app.MainActivity")
                .map_err(|e| e.to_string())?;
            let cls_obj = env
                .call_method(
                    &class_loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&cls_name)],
                )
                .map_err(|e| e.to_string())?
                .l()
                .map_err(|e| e.to_string())?;
            let ok = env
                .call_static_method(
                    jni::objects::JClass::from(cls_obj),
                    "seekActiveMedia",
                    "(Landroid/content/Context;J)Z",
                    &[JValue::Object(&activity), JValue::Long(position_ms as i64)],
                )
                .map_err(|e| e.to_string())?
                .z()
                .map_err(|e| e.to_string())?;
            if !ok {
                return Err("No se pudo cambiar la posición multimedia en Android".to_string());
            }
        }
        MediaAction::VolumeUp | MediaAction::VolumeDown | MediaAction::Mute => {
            let direction: i32 = match action {
                MediaAction::VolumeUp => 1,    // ADJUST_RAISE
                MediaAction::VolumeDown => -1, // ADJUST_LOWER
                MediaAction::Mute => 101,      // ADJUST_TOGGLE_MUTE
                _ => 0,
            };
            env.call_method(
                &audio_manager,
                "adjustStreamVolume",
                "(III)V",
                &[JValue::Int(3), JValue::Int(direction), JValue::Int(1)],
            )
            .map_err(|e| e.to_string())?;
        }
        MediaAction::PlayPause | MediaAction::Next | MediaAction::Previous | MediaAction::Stop => {
            let keycode: i32 = match action {
                MediaAction::PlayPause => 85, // KEYCODE_MEDIA_PLAY_PAUSE
                MediaAction::Stop => 86,      // KEYCODE_MEDIA_STOP
                MediaAction::Next => 87,      // KEYCODE_MEDIA_NEXT
                MediaAction::Previous => 88,  // KEYCODE_MEDIA_PREVIOUS
                _ => 85,
            };
            let key_event_cls = env
                .find_class("android/view/KeyEvent")
                .map_err(|e| e.to_string())?;
            for event_action in [0i32, 1i32] {
                let key_event = env
                    .new_object(
                        &key_event_cls,
                        "(II)V",
                        &[JValue::Int(event_action), JValue::Int(keycode)],
                    )
                    .map_err(|e| e.to_string())?;
                env.call_method(
                    &audio_manager,
                    "dispatchMediaKeyEvent",
                    "(Landroid/view/KeyEvent;)V",
                    &[JValue::Object(&key_event)],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    Ok(())
}
