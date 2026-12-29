#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/FishefM/SBridge/releases/latest";
const ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/FishefM/SBridge/releases/download/";

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut root_store = rustls::RootCertStore::empty();
    root_store.add_parsable_certificates(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("Error configurando TLS: {e}"))?
        .with_root_certificates(root_store)
        .with_no_client_auth();

    reqwest::Client::builder()
        .tls_backend_preconfigured(tls_config)
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("Error inicializando cliente HTTP: {e}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub file_name: Option<String>,
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgressEvent {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub saved_path: String,
    pub installer_launched: bool,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches('v');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[cfg(test)]
fn extract_apk_version(href: &str) -> Option<(String, String, (u64, u64, u64))> {
    let file_name = href.rsplit('/').next()?.split('?').next()?.trim();
    if !file_name.starts_with("sbridge-") || !file_name.ends_with(".apk") {
        return None;
    }
    let without_prefix = &file_name["sbridge-".len()..file_name.len() - ".apk".len()];
    let version_str = without_prefix.split('-').next()?;
    let semver = parse_semver(version_str)?;
    Some((
        file_name.to_string(),
        format!("{}.{}.{}", semver.0, semver.1, semver.2),
        semver,
    ))
}

#[cfg(test)]
fn find_latest_apk_in_html(html: &str) -> Option<(String, String, (u64, u64, u64))> {
    let mut best: Option<(String, String, (u64, u64, u64))> = None;
    let mut rest = html;

    while let Some(idx) = rest.find("href=") {
        rest = &rest[idx + 5..];
        let quote = match rest.chars().next() {
            Some('"') => '"',
            Some('\'') => '\'',
            _ => continue,
        };
        rest = &rest[1..];
        let Some(end) = rest.find(quote) else {
            break;
        };
        let href = &rest[..end];
        rest = &rest[end + 1..];

        if let Some(candidate) = extract_apk_version(href) {
            let is_newer = best
                .as_ref()
                .map(|current| candidate.2 > current.2)
                .unwrap_or(true);
            if is_newer {
                best = Some(candidate);
            }
        }
    }

    best
}

fn preferred_apk_abi_tokens() -> &'static [&'static str] {
    match std::env::consts::ARCH {
        "aarch64" => &["arm64-v8a", "arm64", "aarch64"],
        "arm" => &["armeabi-v7a", "armv7"],
        "x86_64" => &["x86_64", "amd64"],
        "x86" => &["x86", "i686"],
        _ => &[],
    }
}

fn find_latest_apk_in_github_release(
    json: &serde_json::Value,
) -> Option<(String, String, String, (u64, u64, u64))> {
    let tag = json.get("tag_name")?.as_str()?;
    let semver = parse_semver(tag)?;
    let latest_version = format!("{}.{}.{}", semver.0, semver.1, semver.2);
    let assets = json.get("assets")?.as_array()?;
    let apk_assets: Vec<(&str, &str)> = assets
        .iter()
        .filter_map(|a| {
            let name = a.get("name")?.as_str()?;
            let url = a.get("browser_download_url")?.as_str()?;
            name.to_ascii_lowercase().ends_with(".apk").then_some((name, url))
        })
        .collect();
    if apk_assets.is_empty() {
        return None;
    }

    let tokens = preferred_apk_abi_tokens();
    let chosen = apk_assets
        .iter()
        .find(|(name, _)| {
            let lower = name.to_ascii_lowercase();
            tokens.iter().any(|t| lower.contains(t))
        })
        .or_else(|| {
            apk_assets
                .iter()
                .find(|(name, _)| name.to_ascii_lowercase().contains("universal"))
        })
        .or_else(|| apk_assets.first())?;

    Some((chosen.0.to_string(), chosen.1.to_string(), latest_version, semver))
}

pub async fn check_for_update(current_version: &str) -> Result<UpdateInfo, String> {
    let client = build_http_client(15)?;

    let text = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header("User-Agent", "SBridge-Updater")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("No se pudo conectar con GitHub Releases: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub Releases respondió con error: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Error leyendo respuesta de GitHub Releases: {e}"))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("Respuesta JSON inválida de GitHub Releases: {e}"))?;

    let current_semver = parse_semver(current_version).unwrap_or((0, 0, 0));

    match find_latest_apk_in_github_release(&json) {
        Some((file_name, download_url, latest_version, latest_semver)) => Ok(UpdateInfo {
            current_version: current_version.to_string(),
            latest_version,
            update_available: latest_semver > current_semver,
            download_url: Some(download_url),
            file_name: Some(file_name),
        }),
        None => Ok(UpdateInfo {
            current_version: current_version.to_string(),
            latest_version: current_version.to_string(),
            update_available: false,
            file_name: None,
            download_url: None,
        }),
    }
}

pub async fn download_and_install(
    app: &AppHandle,
    download_url: &str,
    file_name: &str,
) -> Result<InstallResult, String> {
    if !download_url.starts_with(ALLOWED_DOWNLOAD_PREFIX) {
        return Err("URL de actualización no permitida".to_string());
    }
    let safe_name = Path::new(file_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.ends_with(".apk") && !n.contains(".."))
        .ok_or_else(|| "Nombre de archivo APK inválido".to_string())?;

    let base_dir = if cfg!(target_os = "android") {
        app.path()
            .app_cache_dir()
            .map_err(|e| format!("No se pudo obtener directorio caché: {e}"))?
    } else {
        app.path()
            .download_dir()
            .or_else(|_| app.path().app_cache_dir())
            .map_err(|e| format!("No se pudo obtener directorio de descargas: {e}"))?
    };

    let updates_dir = base_dir.join("updates");
    tokio::fs::create_dir_all(&updates_dir)
        .await
        .map_err(|e| format!("No se pudo crear directorio de actualizaciones: {e}"))?;

    let final_path = updates_dir.join(safe_name);
    let part_path = updates_dir.join(format!("{safe_name}.part"));

    let client = build_http_client(300)?;

    let mut resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("Error descargando APK: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub Releases devolvió error al descargar: {e}"))?;

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut downloaded_bytes: u64 = 0;

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("No se pudo crear archivo temporal: {e}"))?;

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Error leyendo descarga: {e}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Error escribiendo APK: {e}"))?;
        downloaded_bytes += chunk.len() as u64;
        let _ = app.emit(
            "sbridge://update-progress",
            UpdateProgressEvent {
                downloaded_bytes,
                total_bytes,
            },
        );
    }

    file.flush()
        .await
        .map_err(|e| format!("Error finalizando escritura: {e}"))?;
    drop(file);

    tokio::fs::rename(&part_path, &final_path)
        .await
        .map_err(|e| format!("No se pudo guardar APK final: {e}"))?;

    let saved_path = final_path.to_string_lossy().to_string();

    #[cfg(target_os = "android")]
    {
        install_apk_android(&final_path)?;
        return Ok(InstallResult {
            saved_path,
            installer_launched: true,
        });
    }

    #[cfg(not(target_os = "android"))]
    {
        Ok(InstallResult {
            saved_path,
            installer_launched: false,
        })
    }
}

#[cfg(target_os = "android")]
fn install_apk_android(apk_path: &Path) -> Result<(), String> {
    use jni::objects::{JClass, JObject, JValue};
    use jni::JavaVM;

    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let path_str = apk_path
        .to_str()
        .ok_or_else(|| "Ruta de APK inválida".to_string())?;
    let j_path = env.new_string(path_str).map_err(|e| e.to_string())?;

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

    let class = JClass::from(class_obj);
    env.call_static_method(
        class,
        "installApk",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        &[JValue::Object(&context), JValue::Object(&j_path)],
    )
    .map_err(|e| format!("Error al lanzar instalador Android: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tokiserver_autoindex() {
        let html = r#"
<html>
<body>
<a href="../">../</a>
<a href="sbridge-0.1.0-arm64.apk">sbridge-0.1.0-arm64.apk</a>
<a href="sbridge-0.2.3-arm64.apk">sbridge-0.2.3-arm64.apk</a>
<a href="sbridge-0.2.1-arm64.apk">sbridge-0.2.1-arm64.apk</a>
</body>
</html>
"#;
        let best = find_latest_apk_in_html(html).expect("should find apk");
        assert_eq!(best.0, "sbridge-0.2.3-arm64.apk");
        assert_eq!(best.1, "0.2.3");
        assert_eq!(best.2, (0, 2, 3));
    }
}
