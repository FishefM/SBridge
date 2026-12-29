use std::path::Path;
use std::time::Duration;

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use sbridge_core::{encode_base64, LocalIdentity, PreparedFile, TrustedPeer};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub const DEFAULT_RELAY_BASE_URL: &str = "https://api.tokiserver.com/api/sbridge";
pub const MAX_RELAY_FILE_BYTES: u64 = 250 * 1024 * 1024;

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(not(target_os = "android"))]
pub fn read_push_env_var(key: &str) -> Option<String> {
    if let Ok(val) = std::env::var(key) {
        let trimmed = val.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    let home = std::env::var("HOME").ok()?;
    let env_path = std::path::PathBuf::from(home).join(".config/sbridge/push.env");
    let raw = std::fs::read_to_string(env_path).ok()?;
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                let val = v.trim().to_string();
                if !val.is_empty() {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn normalize_relay_base_url(raw: &str) -> Option<String> {
    let mut clean = raw.trim().trim_end_matches('/').to_string();
    if !clean.starts_with("http://") && !clean.starts_with("https://") {
        return None;
    }
    if let Some(stripped) = clean.strip_suffix("/push") {
        clean = stripped.trim_end_matches('/').to_string();
    } else if let Some(stripped) = clean.strip_suffix("/files") {
        clean = stripped.trim_end_matches('/').to_string();
    } else if let Some(stripped) = clean.strip_suffix("/register-token") {
        clean = stripped.trim_end_matches('/').to_string();
    }
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn resolve_relay_base_url(data_dir: &Path) -> String {
    #[cfg(not(target_os = "android"))]
    if let Some(val) = read_push_env_var("SBRIDGE_PUSH_RELAY_URL") {
        if let Some(base) = normalize_relay_base_url(&val) {
            return base;
        }
    }
    #[cfg(target_os = "android")]
    if let Ok(val) = std::env::var("SBRIDGE_PUSH_RELAY_URL") {
        if let Some(base) = normalize_relay_base_url(&val) {
            return base;
        }
    }
    if let Ok(raw) = std::fs::read_to_string(data_dir.join("push_relay.txt")) {
        if let Some(base) = normalize_relay_base_url(&raw) {
            return base;
        }
    }
    DEFAULT_RELAY_BASE_URL.to_string()
}

#[cfg(not(target_os = "android"))]
pub fn resolve_push_relay_url(data_dir: &Path) -> String {
    format!("{}/push", resolve_relay_base_url(data_dir))
}

#[cfg(not(target_os = "android"))]
pub fn encrypt_push_e2e(
    title: &str,
    body: &str,
    priority: sbridge_core::NotificationPriority,
    key_hex: &str,
) -> Result<(String, String), String> {
    let key_bytes = hex::decode(key_hex.trim())
        .map_err(|e| format!("SBRIDGE_E2E_KEY inválida (hex): {e}"))?;
    if key_bytes.len() != 32 {
        return Err("SBRIDGE_E2E_KEY debe tener 32 bytes (64 hex chars).".to_string());
    }
    let cipher = Aes256Gcm::new_from_slice(&key_bytes)
        .map_err(|e| format!("Error inicializando AES-256-GCM: {e}"))?;

    let mut nonce_bytes = [0u8; 12];
    getrandom::getrandom(&mut nonce_bytes)
        .map_err(|e| format!("Error generando nonce aleatorio: {e}"))?;
    let nonce = Nonce::from_slice(&nonce_bytes);

    let plaintext = serde_json::json!({
        "title": title,
        "body": body,
        "priority": priority.as_str(),
    })
    .to_string();

    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("Error cifrando payload FCM: {e}"))?;

    Ok((encode_base64(&nonce_bytes), encode_base64(&ciphertext)))
}

#[cfg(not(target_os = "android"))]
pub async fn send_push_via_fcm_relay(
    data_dir: &Path,
    identity: &LocalIdentity,
    peer: &TrustedPeer,
    title: &str,
    body: &str,
    priority: sbridge_core::NotificationPriority,
) -> Result<(), String> {
    let target_id = peer.id;
    let url = resolve_push_relay_url(data_dir);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("Error creando cliente HTTP: {e}"))?;

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let derived_key_hex = if peer.public_key_hex.trim().len() == 64 {
        identity
            .derive_push_e2e_key(&peer.public_key_hex)
            .ok()
            .map(hex::encode)
    } else {
        None
    };

    let payload = if let Some(e2e_key) = derived_key_hex {
        let (nonce, ct) = encrypt_push_e2e(title, body, priority, &e2e_key)?;
        let payload_hash = sha256_hex(&ct);
        let transcript = format!("sbridge-push-v1\n{target_id}\n{payload_hash}\n{timestamp}");
        let signature_hex = identity.sign_message(transcript.as_bytes());
        serde_json::json!({
            "targetDeviceId": target_id.to_string(),
            "encrypted": {
                "nonce": nonce,
                "ct": ct,
            },
            "fromName": identity.device.name,
            "fromId": identity.device.id.to_string(),
            "senderPublicKeyHex": identity.device.public_key_hex,
            "timestamp": timestamp,
            "signatureHex": signature_hex,
        })
    } else {
        let payload_hash = sha256_hex(body);
        let transcript = format!("sbridge-push-v1\n{target_id}\n{payload_hash}\n{timestamp}");
        let signature_hex = identity.sign_message(transcript.as_bytes());
        serde_json::json!({
            "targetDeviceId": target_id.to_string(),
            "title": title,
            "body": body,
            "fromName": identity.device.name,
            "fromId": identity.device.id.to_string(),
            "senderPublicKeyHex": identity.device.public_key_hex,
            "timestamp": timestamp,
            "signatureHex": signature_hex,
        })
    };

    let resp = client
        .post(&url)
        .header("Content-Type", "application/json")
        .body(payload.to_string())
        .send()
        .await
        .map_err(|e| format!("Error contactando relay FCM ({url}): {e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Relay FCM respondió HTTP {status}: {text}"));
    }
    Ok(())
}

fn append_form_field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &str) {
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(value.as_bytes());
    body.extend_from_slice(b"\r\n");
}

fn append_form_file(body: &mut Vec<u8>, boundary: &str, name: &str, filename: &str, data: &[u8]) {
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(data);
    body.extend_from_slice(b"\r\n");
}

pub async fn send_single_file_via_fcm_relay(
    data_dir: &Path,
    identity: &LocalIdentity,
    peer: &TrustedPeer,
    file: &PreparedFile,
) -> Result<(), String> {
    if file.metadata.size > MAX_RELAY_FILE_BYTES {
        return Err(format!(
            "El archivo '{}' excede el límite del relay ({} MB).",
            file.metadata.relative_path,
            MAX_RELAY_FILE_BYTES / (1024 * 1024)
        ));
    }

    if peer.public_key_hex.trim().len() != 64 {
        return Err(format!(
            "El dispositivo {} no tiene clave pública Ed25519 válida para cifrado E2E.",
            peer.name
        ));
    }

    let key_bytes = identity
        .derive_push_e2e_key(&peer.public_key_hex)
        .map_err(|e| format!("Error derivando clave E2E: {e}"))?;
    let cipher = Aes256Gcm::new_from_slice(&key_bytes)
        .map_err(|e| format!("Error inicializando AES-256-GCM: {e}"))?;

    let plain_bytes = tokio::fs::read(&file.local_path)
        .await
        .map_err(|e| format!("Error leyendo '{}': {e}", file.local_path.display()))?;

    let mut file_nonce_bytes = [0u8; 12];
    getrandom::getrandom(&mut file_nonce_bytes)
        .map_err(|e| format!("Error generando nonce de archivo: {e}"))?;
    let file_nonce = Nonce::from_slice(&file_nonce_bytes);
    let encrypted_file = cipher
        .encrypt(file_nonce, plain_bytes.as_slice())
        .map_err(|e| format!("Error cifrando archivo E2E: {e}"))?;

    let mut download_token_bytes = [0u8; 32];
    getrandom::getrandom(&mut download_token_bytes)
        .map_err(|e| format!("Error generando token de descarga: {e}"))?;
    let download_token = hex::encode(download_token_bytes);
    let download_token_hash = sha256_hex(&download_token);

    let file_id = Uuid::new_v4().to_string();
    let file_name = Path::new(&file.metadata.relative_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("archivo")
        .to_string();

    let meta_plain = serde_json::json!({
        "fileName": file_name,
        "size": file.metadata.size,
        "fileNonce": encode_base64(&file_nonce_bytes),
        "downloadToken": download_token,
    })
    .to_string();

    let mut meta_nonce_bytes = [0u8; 12];
    getrandom::getrandom(&mut meta_nonce_bytes)
        .map_err(|e| format!("Error generando nonce de metadatos: {e}"))?;
    let meta_nonce = Nonce::from_slice(&meta_nonce_bytes);
    let meta_ct = cipher
        .encrypt(meta_nonce, meta_plain.as_bytes())
        .map_err(|e| format!("Error cifrando metadatos E2E: {e}"))?;

    let meta_nonce_b64 = encode_base64(&meta_nonce_bytes);
    let meta_ct_b64 = encode_base64(&meta_ct);
    let encrypted_meta_json = serde_json::json!({
        "nonce": meta_nonce_b64,
        "ct": meta_ct_b64,
    })
    .to_string();

    let target_id = peer.id.to_string();
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let meta_hash_hex = sha256_hex(&meta_ct_b64);
    let transcript = format!(
        "sbridge-file-upload-v1\n{target_id}\n{file_id}\n{meta_hash_hex}\n{timestamp}"
    );
    let signature_hex = identity.sign_message(transcript.as_bytes());

    let boundary = format!("----SBridgeRelay{}", Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(encrypted_file.len() + 2048);
    append_form_field(&mut body, &boundary, "targetDeviceId", &target_id);
    append_form_field(&mut body, &boundary, "fileId", &file_id);
    append_form_field(
        &mut body,
        &boundary,
        "downloadTokenHash",
        &download_token_hash,
    );
    append_form_field(&mut body, &boundary, "encryptedMeta", &encrypted_meta_json);
    append_form_field(&mut body, &boundary, "fromName", &identity.device.name);
    append_form_field(
        &mut body,
        &boundary,
        "fromId",
        &identity.device.id.to_string(),
    );
    append_form_field(
        &mut body,
        &boundary,
        "senderPublicKeyHex",
        &identity.device.public_key_hex,
    );
    append_form_field(&mut body, &boundary, "timestamp", &timestamp.to_string());
    append_form_field(&mut body, &boundary, "signatureHex", &signature_hex);
    append_form_file(
        &mut body,
        &boundary,
        "file",
        &format!("{file_id}.bin"),
        &encrypted_file,
    );
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let base_url = resolve_relay_base_url(data_dir);
    let url = format!("{base_url}/files");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Error creando cliente HTTP: {e}"))?;

    let resp = client
        .post(&url)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Error subiendo archivo al relay ({url}): {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("Relay de archivos respondió HTTP {status}: {text}"));
    }
    Ok(())
}

pub async fn send_files_via_fcm_relay(
    data_dir: &Path,
    identity: &LocalIdentity,
    peer: &TrustedPeer,
    files: &[PreparedFile],
) -> Result<usize, String> {
    let mut sent = 0usize;
    for file in files {
        send_single_file_via_fcm_relay(data_dir, identity, peer, file).await?;
        sent += 1;
    }
    Ok(sent)
}
