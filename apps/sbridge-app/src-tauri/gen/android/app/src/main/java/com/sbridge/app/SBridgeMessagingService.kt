package com.sbridge.app

import android.content.Context
import android.os.PowerManager
import android.util.Base64
import android.util.Log
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.CipherInputStream
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

class SBridgeMessagingService : FirebaseMessagingService() {

  companion object {
    private const val TAG = "SBridgeFCM"
    private const val PREFS_NAME = "sbridge_fcm"
    private const val KEY_TOKEN = "fcm_token"
    private const val KEY_PEER_E2E_KEYS = "peer_e2e_keys_json"
    private const val KEY_RELAY_URL = "relay_base_url"
    private const val DEFAULT_RELAY_BASE_URL = "https://api.tokiserver.com/api/sbridge"
    private val executor = Executors.newSingleThreadExecutor()

    @JvmStatic
    fun setRelayBaseUrl(context: Context, baseUrl: String) {
      val clean = baseUrl.trim().trimEnd('/')
      context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .edit()
        .putString(KEY_RELAY_URL, clean)
        .apply()
    }

    private fun getRelayBaseUrl(context: Context): String {
      val saved = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .getString(KEY_RELAY_URL, "")
        ?.trim()
        ?.trimEnd('/')
        .orEmpty()
      var base = if (saved.startsWith("http://") || saved.startsWith("https://")) {
        saved
      } else {
        DEFAULT_RELAY_BASE_URL
      }
      base = base
        .removeSuffix("/register-token")
        .removeSuffix("/push")
        .removeSuffix("/files")
        .trimEnd('/')
      return base.ifEmpty { DEFAULT_RELAY_BASE_URL }
    }

    private fun getRegisterUrl(context: Context): String {
      val base = getRelayBaseUrl(context)
      return "$base/register-token"
    }

    @JvmStatic
    fun savePeerE2EKeys(context: Context, keysJson: String) {
      context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .edit()
        .putString(KEY_PEER_E2E_KEYS, keysJson)
        .apply()
      Log.i(TAG, "Claves E2E X25519 por par guardadas localmente")
    }

    @JvmStatic
    fun getSavedFcmToken(context: Context): String {
      return context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .getString(KEY_TOKEN, "")
        ?.trim()
        .orEmpty()
    }

    @JvmStatic
    fun postSignedRegistration(context: Context, payloadJson: String) {
      val registerUrl = getRegisterUrl(context)
      executor.execute {
        try {
          val conn = (URL(registerUrl).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = 8000
            readTimeout = 8000
            doOutput = true
            setRequestProperty("Content-Type", "application/json; charset=utf-8")
          }
          conn.outputStream.use { it.write(payloadJson.toByteArray(Charsets.UTF_8)) }
          val code = conn.responseCode
          Log.i(TAG, "Registro FCM firmado (Ed25519) en TokiServer HTTP $code")
          conn.disconnect()
        } catch (e: Exception) {
          Log.w(TAG, "Error enviando registro FCM firmado a TokiServer", e)
        }
      }
    }

    @JvmStatic
    fun syncFcmToken(context: Context) {
      val appCtx = context.applicationContext
      try {
        FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
          if (!task.isSuccessful) {
            Log.w(TAG, "No se pudo obtener token FCM", task.exception)
            return@addOnCompleteListener
          }
          val token = task.result?.trim().orEmpty()
          if (token.isNotEmpty()) {
            saveToken(appCtx, token)
            Log.i(TAG, "Token FCM guardado localmente (len=${token.length})")
          }
        }
      } catch (e: Exception) {
        Log.w(TAG, "Error inicializando FirebaseMessaging", e)
      }
    }

    private fun saveToken(context: Context, token: String) {
      context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        .edit()
        .putString(KEY_TOKEN, token)
        .apply()
    }

    private fun hexToBytes(hex: String): ByteArray? {
      val clean = hex.trim()
      if (clean.length != 64) return null
      return try {
        ByteArray(32) { i ->
          clean.substring(i * 2, i * 2 + 2).toInt(16).toByte()
        }
      } catch (_: Exception) {
        null
      }
    }

    private fun resolvePeerE2EKeyBytes(context: Context, fromId: String): ByteArray? {
      if (fromId.isBlank()) return null
      return try {
        val raw = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
          .getString(KEY_PEER_E2E_KEYS, null)
        if (raw.isNullOrBlank()) return null
        val map = JSONObject(raw)
        val hexKey = map.optString(fromId, "").trim()
        hexToBytes(hexKey)
      } catch (e: Exception) {
        Log.w(TAG, "Error leyendo clave E2E por par para $fromId", e)
        null
      }
    }

    private fun decryptE2ERaw(context: Context, fromId: String, nonceB64: String, ctB64: String): JSONObject? {
      val keyBytes = resolvePeerE2EKeyBytes(context, fromId) ?: run {
        Log.w(TAG, "Clave E2E ausente o inválida para fromId=$fromId")
        return null
      }
      return try {
        val nonce = Base64.decode(nonceB64, Base64.DEFAULT)
        val ct = Base64.decode(ctB64, Base64.DEFAULT)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        val spec = GCMParameterSpec(128, nonce)
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(keyBytes, "AES"), spec)
        val plain = cipher.doFinal(ct)
        JSONObject(String(plain, Charsets.UTF_8))
      } catch (e: Exception) {
        Log.w(TAG, "Error descifrando payload E2E", e)
        null
      }
    }

    private fun decryptE2E(context: Context, fromId: String, nonceB64: String, ctB64: String): Triple<String, String, String>? {
      val json = decryptE2ERaw(context, fromId, nonceB64, ctB64) ?: return null
      val title = json.optString("title", "SBridge").ifBlank { "SBridge" }
      val body = json.optString("body", "")
      val priority = json.optString("priority", "normal").ifBlank { "normal" }
      return if (body.isBlank()) null else Triple(title, body, priority)
    }

    private fun sanitizeFileName(raw: String): String {
      val base = raw.replace('\\', '/').substringAfterLast('/').trim()
      return if (base.isEmpty() || base == "." || base == "..") "archivo" else base
    }

    private fun downloadAndSaveRelayFile(
      context: Context,
      fromId: String,
      fromName: String,
      fileId: String,
      metaNonceB64: String,
      metaCtB64: String
    ) {
      val keyBytes = resolvePeerE2EKeyBytes(context, fromId) ?: run {
        Log.w(TAG, "Clave E2E ausente para recibir archivo de fromId=$fromId")
        return
      }
      val meta = decryptE2ERaw(context, fromId, metaNonceB64, metaCtB64) ?: return
      val fileName = sanitizeFileName(meta.optString("fileName", "archivo"))
      val fileNonceB64 = meta.optString("fileNonce", "").trim()
      val downloadToken = meta.optString("downloadToken", "").trim()
      if (fileId.isBlank() || fileNonceB64.isBlank() || downloadToken.isBlank()) {
        Log.w(TAG, "Metadatos de archivo E2E incompletos para fileId=$fileId")
        return
      }

      val pm = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
      val wakeLock = try {
        pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "sbridge:fcm_file_download")?.apply {
          setReferenceCounted(false)
          acquire(180_000L)
        }
      } catch (_: Exception) {
        null
      }

      val tmpFile = File(context.cacheDir, "relay_${fileId}.tmp")
      val baseUrl = getRelayBaseUrl(context)
      val fileUrl = "$baseUrl/files/$fileId"

      try {
        val conn = (URL(fileUrl).openConnection() as HttpURLConnection).apply {
          requestMethod = "GET"
          connectTimeout = 10_000
          readTimeout = 30_000
          setRequestProperty("X-SBridge-Download-Token", downloadToken)
        }
        val code = conn.responseCode
        if (code !in 200..299) {
          Log.w(TAG, "Descarga de archivo relay falló HTTP $code para $fileId")
          conn.disconnect()
          return
        }

        val fileNonce = Base64.decode(fileNonceB64, Base64.DEFAULT)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(keyBytes, "AES"), GCMParameterSpec(128, fileNonce))

        conn.inputStream.use { rawIn ->
          CipherInputStream(rawIn, cipher).use { decIn ->
            FileOutputStream(tmpFile).use { out ->
              val buf = ByteArray(32 * 1024)
              while (true) {
                val read = decIn.read(buf)
                if (read < 0) break
                out.write(buf, 0, read)
              }
            }
          }
        }
        conn.disconnect()

        MainActivity.exportToDownloads(context, tmpFile.absolutePath, fileName)
        Log.i(TAG, "Archivo relay recibido y guardado en Descargas: $fileName ($fileId)")

        // Confirmar borrado en TokiServer
        try {
          val delConn = (URL(fileUrl).openConnection() as HttpURLConnection).apply {
            requestMethod = "DELETE"
            connectTimeout = 8_000
            readTimeout = 8_000
            setRequestProperty("X-SBridge-Download-Token", downloadToken)
          }
          val delCode = delConn.responseCode
          Log.i(TAG, "Borrado de archivo relay en TokiServer HTTP $delCode ($fileId)")
          delConn.disconnect()
        } catch (delErr: Exception) {
          Log.w(TAG, "No se pudo confirmar borrado de archivo relay $fileId", delErr)
        }

        val senderLabel = fromName.ifBlank { "dispositivo SBridge" }
        MainActivity.showNotification(
          context,
          "Archivo recibido de $senderLabel",
          fileName,
          "normal"
        )
      } catch (e: Exception) {
        Log.w(TAG, "Error descargando/descifrando archivo relay $fileId", e)
      } finally {
        try {
          if (tmpFile.exists()) tmpFile.delete()
        } catch (_: Exception) {
        }
        try {
          if (wakeLock?.isHeld == true) wakeLock.release()
        } catch (_: Exception) {
        }
      }
    }

  }

  override fun onNewToken(token: String) {
    super.onNewToken(token)
    val clean = token.trim()
    if (clean.isEmpty()) return
    saveToken(applicationContext, clean)
    Log.i(TAG, "Nuevo token FCM guardado localmente (len=${clean.length})")
  }

  override fun onMessageReceived(remoteMessage: RemoteMessage) {
    super.onMessageReceived(remoteMessage)
    val data = remoteMessage.data

    if (data["type"] == "sbridge_file_e2e") {
      val fileId = data["fileId"].orEmpty().trim()
      val nonce = data["nonce"].orEmpty()
      val ct = data["ct"].orEmpty()
      val fromId = data["fromId"].orEmpty().trim()
      val fromName = data["fromName"].orEmpty().trim()
      if (fileId.isNotBlank() && nonce.isNotBlank() && ct.isNotBlank()) {
        downloadAndSaveRelayFile(
          applicationContext,
          fromId,
          fromName,
          fileId,
          nonce,
          ct
        )
      }
      return
    }

    if (data["type"] == "sbridge_push_e2e") {
      val nonce = data["nonce"].orEmpty()
      val ct = data["ct"].orEmpty()
      if (nonce.isNotBlank() && ct.isNotBlank()) {
        val fromId = data["fromId"].orEmpty().trim()
        val decrypted = decryptE2E(applicationContext, fromId, nonce, ct)
        if (decrypted != null) {
          MainActivity.showNotification(
            applicationContext,
            decrypted.first,
            decrypted.second,
            decrypted.third
          )
        }
      }
      return
    }

    val title = data["title"]?.takeIf { it.isNotBlank() }
      ?: remoteMessage.notification?.title?.takeIf { it.isNotBlank() }
      ?: "SBridge"
    val body = data["body"]?.takeIf { it.isNotBlank() }
      ?: remoteMessage.notification?.body?.takeIf { it.isNotBlank() }
      ?: return

    val priority = data["priority"]?.takeIf { it.isNotBlank() } ?: "normal"
    MainActivity.showNotification(applicationContext, title, body, priority)
  }
}
