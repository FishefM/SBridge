use std::sync::{Arc, Mutex};
use std::time::Duration;

use jni::objects::{JClass, JObject, JString, JValue};
use jni::JavaVM;
use sbridge_core::{LocalIdentity, TrustedPeerStore};

const MAIN_ACTIVITY: &str = "com.sbridge.app.MainActivity";
const MESSAGING_SERVICE: &str = "com.sbridge.app.SBridgeMessagingService";

fn with_java_class<R>(
    class_name: &str,
    f: impl FnOnce(&mut jni::JNIEnv<'_>, &JObject<'_>, JClass<'_>) -> Result<R, String>,
) -> Result<R, String> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let context = unsafe { JObject::from_raw(ctx.context().cast()) };

    let class_loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let j_class_name = env.new_string(class_name).map_err(|e| e.to_string())?;
    let class_obj = env
        .call_method(
            &class_loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&j_class_name)],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;

    f(&mut env, &context, JClass::from(class_obj))
}

pub fn set_relay_base_url(base_url: &str) -> Result<(), String> {
    with_java_class(MESSAGING_SERVICE, |env, context, cls| {
        let j_url = env.new_string(base_url).map_err(|e| e.to_string())?;
        env.call_static_method(
            cls,
            "setRelayBaseUrl",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(context), JValue::Object(&j_url)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn read_fcm_token() -> Result<String, String> {
    with_java_class(MESSAGING_SERVICE, |env, context, cls| {
        let token_obj = env
            .call_static_method(
                cls,
                "getSavedFcmToken",
                "(Landroid/content/Context;)Ljava/lang/String;",
                &[JValue::Object(context)],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;

        let token_str: String = env
            .get_string(&JString::from(token_obj))
            .map_err(|e| e.to_string())?
            .into();
        Ok(token_str.trim().to_string())
    })
}

pub fn save_peer_e2e_keys(keys_json: &str) -> Result<(), String> {
    with_java_class(MESSAGING_SERVICE, |env, context, cls| {
        let j_keys = env.new_string(keys_json).map_err(|e| e.to_string())?;
        env.call_static_method(
            cls,
            "savePeerE2EKeys",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(context), JValue::Object(&j_keys)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn post_signed_fcm_registration(payload_json: &str) -> Result<(), String> {
    with_java_class(MESSAGING_SERVICE, |env, context, cls| {
        let j_payload = env.new_string(payload_json).map_err(|e| e.to_string())?;
        env.call_static_method(
            cls,
            "postSignedRegistration",
            "(Landroid/content/Context;Ljava/lang/String;)V",
            &[JValue::Object(context), JValue::Object(&j_payload)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub async fn register_fcm_signed(
    identity: Arc<Mutex<LocalIdentity>>,
    store: Arc<Mutex<TrustedPeerStore>>,
) {
    let mut fcm_token = String::new();
    for _ in 0..10 {
        if let Ok(tok) = read_fcm_token() {
            if !tok.is_empty() {
                fcm_token = tok;
                break;
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    if fcm_token.is_empty() {
        return;
    }

    let (device_id, name, pub_key_hex, timestamp, signature_hex, allowed_senders, e2e_keys_map) = {
        let Ok(id) = identity.lock() else {
            return;
        };
        let Ok(st) = store.lock() else {
            return;
        };
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let transcript = format!("sbridge-register-v1\n{}\n{}\n{}", id.device.id, fcm_token, ts);
        let sig = id.sign_message(transcript.as_bytes());
        let allowed: Vec<String> = st
            .list()
            .iter()
            .map(|p| p.public_key_hex.trim().to_lowercase())
            .filter(|k| k.len() == 64)
            .collect();
        let mut e2e_map = serde_json::Map::new();
        for p in st.list() {
            if let Ok(derived) = id.derive_push_e2e_key(&p.public_key_hex) {
                e2e_map.insert(p.id.to_string(), serde_json::Value::String(hex::encode(derived)));
            }
        }
        (
            id.device.id.to_string(),
            id.device.name.clone(),
            id.device.public_key_hex.clone(),
            ts,
            sig,
            allowed,
            serde_json::Value::Object(e2e_map),
        )
    };

    let _ = save_peer_e2e_keys(&e2e_keys_map.to_string());

    let payload = serde_json::json!({
        "deviceId": device_id,
        "fcmToken": fcm_token,
        "name": name,
        "platform": "android",
        "publicKeyHex": pub_key_hex,
        "allowedSenders": allowed_senders,
        "timestamp": timestamp,
        "signatureHex": signature_hex,
    });

    let _ = post_signed_fcm_registration(&payload.to_string());
}

pub fn show_notification(title: &str, body: &str, priority: &str) -> Result<(), String> {
    with_java_class(MAIN_ACTIVITY, |env, context, cls| {
        let j_title = env.new_string(title).map_err(|e| e.to_string())?;
        let j_body = env.new_string(body).map_err(|e| e.to_string())?;
        let j_priority = env.new_string(priority).map_err(|e| e.to_string())?;
        env.call_static_method(
            cls,
            "showNotification",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(context),
                JValue::Object(&j_title),
                JValue::Object(&j_body),
                JValue::Object(&j_priority),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn call_main_activity_bool(method: &str) -> Result<bool, String> {
    with_java_class(MAIN_ACTIVITY, |env, context, cls| {
        let res = env
            .call_static_method(
                cls,
                method,
                "(Landroid/content/Context;)Z",
                &[JValue::Object(context)],
            )
            .map_err(|e| e.to_string())?;
        res.z().map_err(|e| e.to_string())
    })
}

pub fn call_main_activity_void(method: &str) -> Result<(), String> {
    with_java_class(MAIN_ACTIVITY, |env, context, cls| {
        env.call_static_method(
            cls,
            method,
            "(Landroid/content/Context;)V",
            &[JValue::Object(context)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn call_main_activity_string(method: &str) -> Result<String, String> {
    with_java_class(MAIN_ACTIVITY, |env, context, cls| {
        let obj = env
            .call_static_method(
                cls,
                method,
                "(Landroid/content/Context;)Ljava/lang/String;",
                &[JValue::Object(context)],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        let text: String = env
            .get_string(&JString::from(obj))
            .map_err(|e| e.to_string())?
            .into();
        Ok(text)
    })
}
