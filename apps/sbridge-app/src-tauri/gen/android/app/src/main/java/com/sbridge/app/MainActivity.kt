package com.sbridge.app

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.MediaScannerConnection
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.webkit.MimeTypeMap
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class MainActivity : TauriActivity() {
  companion object {
    private val pendingSharedPaths = mutableListOf<String>()
    private val pendingSharedTexts = mutableListOf<String>()
    private val notificationSeq = AtomicInteger(2000)
    private val NORMAL_VIBRATION_PATTERN = longArrayOf(0, 70, 80, 70)
    private val HIGH_VIBRATION_PATTERN = longArrayOf(0, 400, 150, 400, 150, 500)
    private val URGENT_VIBRATION_PATTERN = longArrayOf(0, 280, 120, 280, 120, 400)
    private const val REQ_PICK_DOWNLOAD_DIR = 53319
    private var activeActivity: java.lang.ref.WeakReference<MainActivity>? = null
    @Volatile
    private var pendingPickedFolder: String? = null

    @JvmStatic
    fun pickDownloadFolder(context: Context) {
      pendingPickedFolder = null
      val act = activeActivity?.get() ?: return
      act.runOnUiThread {
        try {
          val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
              Intent.FLAG_GRANT_READ_URI_PERMISSION or
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
            )
          }
          @Suppress("DEPRECATION")
          act.startActivityForResult(intent, REQ_PICK_DOWNLOAD_DIR)
        } catch (_: Exception) {
          pendingPickedFolder = ""
        }
      }
    }

    @JvmStatic
    fun takePickedDownloadFolder(context: Context): String {
      val v = pendingPickedFolder ?: return "__pending__"
      pendingPickedFolder = null
      return v
    }

    @JvmStatic
    fun currentMonthFolder(): String {
      val months = arrayOf(
        "ENE", "FEB", "MAR", "ABR", "MAY", "JUN",
        "JUL", "AGO", "SEP", "OCT", "NOV", "DIC"
      )
      val cal = java.util.Calendar.getInstance()
      val month = months[cal.get(java.util.Calendar.MONTH).coerceIn(0, 11)]
      val year = cal.get(java.util.Calendar.YEAR) % 100
      return String.format(java.util.Locale.US, "%s %02d", month, year)
    }

    @JvmStatic
    fun isIgnoringBatteryOptimizations(context: Context): Boolean {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return true
      val pm = context.getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return true
      return pm.isIgnoringBatteryOptimizations(context.packageName)
    }

    @JvmStatic
    fun requestIgnoreBatteryOptimizations(context: Context) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return
      if (isIgnoringBatteryOptimizations(context)) return
      try {
        val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
          data = Uri.parse("package:${context.packageName}")
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
      } catch (_: Exception) {
        try {
          val fallback = Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
          }
          context.startActivity(fallback)
        } catch (_: Exception) {
        }
      }
    }

    @JvmStatic
    fun isNotificationListenerEnabled(context: Context): Boolean {
      val flat = Settings.Secure.getString(
        context.contentResolver,
        "enabled_notification_listeners"
      ) ?: return false
      val pkgPrefix = "${context.packageName}/"
      return flat.split(':').any { entry ->
        entry.startsWith(pkgPrefix) || entry.contains(SBridgeNotificationListener::class.java.name)
      }
    }

    @JvmStatic
    fun requestNotificationListenerAccess(context: Context) {
      if (isNotificationListenerEnabled(context)) return
      try {
        val intent = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS).apply {
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
      } catch (_: Exception) {
      }
    }

    @JvmStatic
    fun ensureNotificationChannels(context: Context) {
      if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
      val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: return
      manager.deleteNotificationChannel("sbridge_push_normal")
      manager.deleteNotificationChannel("sbridge_push_normal_v2")
      manager.deleteNotificationChannel("sbridge_push_normal_v3")
      manager.deleteNotificationChannel("sbridge_push_high")
      manager.deleteNotificationChannel("sbridge_push_urgent")

      val urgentSoundUri = Uri.parse("android.resource://${context.packageName}/${R.raw.sbridge_urgent}")
      val urgentAudioAttrs = AudioAttributes.Builder()
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .setUsage(AudioAttributes.USAGE_ALARM)
        .build()

      val low = NotificationChannel(
        "sbridge_push_low",
        "Notificaciones silenciosas",
        NotificationManager.IMPORTANCE_LOW
      ).apply {
        description = "Avisos discretos sin sonido ni vibración"
        setSound(null, null)
        enableVibration(false)
      }
      val normal = NotificationChannel(
        "sbridge_push_normal_v4",
        "Notificaciones SBridge",
        NotificationManager.IMPORTANCE_HIGH
      ).apply {
        description = "Avisos emergentes sin sonido con vibración suave"
        setSound(null, null)
        enableVibration(true)
        vibrationPattern = NORMAL_VIBRATION_PATTERN
      }
      val high = NotificationChannel(
        "sbridge_push_high_v2",
        "Notificaciones importantes",
        NotificationManager.IMPORTANCE_HIGH
      ).apply {
        description = "Avisos emergentes con prioridad alta y vibración intensa"
        enableVibration(true)
        vibrationPattern = HIGH_VIBRATION_PATTERN
      }
      val urgent = NotificationChannel(
        "sbridge_push_urgent_v2",
        "Alertas urgentes",
        NotificationManager.IMPORTANCE_HIGH
      ).apply {
        description = "Alertas críticas con tono y vibración reforzada"
        setSound(urgentSoundUri, urgentAudioAttrs)
        enableVibration(true)
        vibrationPattern = URGENT_VIBRATION_PATTERN
        enableLights(true)
        lightColor = 0xFFDC2626.toInt()
      }
      manager.createNotificationChannels(listOf(low, normal, high, urgent))
    }

    @JvmStatic
    fun openNotificationSettings(context: Context) {
      try {
        ensureNotificationChannels(context)
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
            putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
          }
        } else {
          Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
            data = Uri.fromParts("package", context.packageName, null)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
          }
        }
        context.startActivity(intent)
      } catch (_: Exception) {
      }
    }

    @JvmStatic
    fun getCurrentMediaStatus(context: Context): String {
      val out = JSONObject()
      if (!isNotificationListenerEnabled(context)) {
        val am = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
        val active = am?.isMusicActive == true
        out.put("active", active)
        out.put("isPlaying", active)
        out.put("title", if (active) "Audio en reproducción (activa Acceso notif.)" else "")
        out.put("artist", "")
        out.put("player", if (active) "Android" else "")
        return out.toString()
      }

      try {
        val msm = context.getSystemService(Context.MEDIA_SESSION_SERVICE) as? MediaSessionManager
        val listener = ComponentName(context, SBridgeNotificationListener::class.java)
        val controllers = msm?.getActiveSessions(listener).orEmpty()
          .filter { it.packageName != context.packageName }
        val chosen = controllers.firstOrNull {
          it.playbackState?.state == PlaybackState.STATE_PLAYING
        } ?: controllers.firstOrNull()

        if (chosen != null) {
          val meta = chosen.metadata
          val title = meta?.getString(MediaMetadata.METADATA_KEY_TITLE)
            ?: meta?.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE)
            ?: ""
          val artist = meta?.getString(MediaMetadata.METADATA_KEY_ARTIST)
            ?: meta?.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST)
            ?: ""
          val pkg = chosen.packageName ?: ""
          val appLabel = try {
            val appInfo = context.packageManager.getApplicationInfo(pkg, 0)
            context.packageManager.getApplicationLabel(appInfo).toString()
          } catch (_: Exception) {
            pkg
          }
          val isPlaying = chosen.playbackState?.state == PlaybackState.STATE_PLAYING
          val bmp = meta?.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART)
            ?: meta?.getBitmap(MediaMetadata.METADATA_KEY_ART)
            ?: meta?.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
          val artworkB64 = if (bmp != null) {
            try {
              val maxDim = 96
              val w = bmp.width.coerceAtLeast(1)
              val h = bmp.height.coerceAtLeast(1)
              val scale = minOf(maxDim.toFloat() / w, maxDim.toFloat() / h, 1f)
              val targetW = (w * scale).toInt().coerceAtLeast(1)
              val targetH = (h * scale).toInt().coerceAtLeast(1)
              val scaled = if (targetW != w || targetH != h) {
                Bitmap.createScaledBitmap(bmp, targetW, targetH, true)
              } else {
                bmp
              }
              val baos = java.io.ByteArrayOutputStream()
              scaled.compress(Bitmap.CompressFormat.JPEG, 80, baos)
              if (scaled !== bmp) scaled.recycle()
              android.util.Base64.encodeToString(baos.toByteArray(), android.util.Base64.NO_WRAP)
            } catch (_: Exception) {
              null
            }
          } else {
            null
          }
          out.put("active", title.isNotEmpty() || isPlaying)
          out.put("isPlaying", isPlaying)
          out.put("title", title)
          out.put("artist", artist)
          out.put("player", appLabel)
          if (!artworkB64.isNullOrEmpty()) {
            out.put("artworkBase64", artworkB64)
          }
          val durMs = meta?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0L
          val posMs = chosen.playbackState?.position ?: -1L
          if (durMs > 0L) {
            out.put("durationMs", durMs)
          }
          if (posMs >= 0L) {
            out.put("positionMs", posMs)
          }
          return out.toString()
        }
      } catch (_: Exception) {
      }

      out.put("active", false)
      out.put("isPlaying", false)
      out.put("title", "")
      out.put("artist", "")
      out.put("player", "")
      return out.toString()
    }

    @JvmStatic
    fun openUrl(context: Context, url: String) {
      val trimmed = url.trim()
      if (!trimmed.startsWith("http://") && !trimmed.startsWith("https://")) return
      val viewIntent = Intent(Intent.ACTION_VIEW, Uri.parse(trimmed)).apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      val isForeground = try {
        ProcessLifecycleOwner.get().lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)
      } catch (_: Exception) {
        false
      }
      if (isForeground) {
        try {
          context.startActivity(viewIntent)
          return
        } catch (_: Exception) {
        }
      }

      val channelId = "sbridge_push"
      val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: return
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        val channel = NotificationChannel(
          channelId,
          "Notificaciones SBridge",
          NotificationManager.IMPORTANCE_HIGH
        ).apply {
          description = "Notificaciones y enlaces recibidos desde otros dispositivos SBridge."
        }
        manager.createNotificationChannel(channel)
      }
      val reqId = notificationSeq.incrementAndGet()
      val pending = PendingIntent.getActivity(
        context,
        reqId,
        viewIntent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
      )
      val notif = NotificationCompat.Builder(context, channelId)
        .setSmallIcon(R.mipmap.ic_launcher_monochrome)
        .setContentTitle("Enlace recibido • Toca para abrir")
        .setContentText(trimmed)
        .setStyle(NotificationCompat.BigTextStyle().bigText(trimmed))
        .setPriority(NotificationCompat.PRIORITY_HIGH)
        .setAutoCancel(true)
        .setContentIntent(pending)
        .build()
      manager.notify(reqId, notif)
    }

    @JvmStatic
    fun seekActiveMedia(context: Context, positionMs: Long): Boolean {
      if (!isNotificationListenerEnabled(context)) return false
      return try {
        val msm = context.getSystemService(Context.MEDIA_SESSION_SERVICE) as? MediaSessionManager
          ?: return false
        val listener = ComponentName(context, SBridgeNotificationListener::class.java)
        val controllers = msm.getActiveSessions(listener).orEmpty()
          .filter { it.packageName != context.packageName }
        val chosen = controllers.firstOrNull {
          it.playbackState?.state == PlaybackState.STATE_PLAYING
        } ?: controllers.firstOrNull() ?: return false
        chosen.transportControls.seekTo(positionMs.coerceAtLeast(0L))
        true
      } catch (_: Exception) {
        false
      }
    }

    @JvmStatic
    fun showNotification(
      context: Context,
      title: String,
      body: String,
      priority: String = "normal"
    ) {
      val norm = priority.trim().lowercase()
      val (channelId, channelName, channelDesc, importance, compatPriority) = when (norm) {
        "low", "baja", "silent", "silenciosa", "min" -> NotificationProfile(
          "sbridge_push_low",
          "Notificaciones silenciosas",
          "Avisos discretos sin sonido ni vibración",
          NotificationManager.IMPORTANCE_LOW,
          NotificationCompat.PRIORITY_LOW
        )
        "high", "alta", "important", "importante" -> NotificationProfile(
          "sbridge_push_high_v2",
          "Notificaciones importantes",
          "Avisos emergentes con prioridad alta y vibración intensa",
          NotificationManager.IMPORTANCE_HIGH,
          NotificationCompat.PRIORITY_HIGH
        )
        "urgent", "urgente", "critical", "critica", "crítica", "max" -> NotificationProfile(
          "sbridge_push_urgent_v2",
          "Alertas urgentes",
          "Alertas críticas con tono y vibración reforzada",
          NotificationManager.IMPORTANCE_HIGH,
          NotificationCompat.PRIORITY_MAX
        )
        else -> NotificationProfile(
          "sbridge_push_normal_v4",
          "Notificaciones SBridge",
          "Avisos emergentes sin sonido con vibración suave",
          NotificationManager.IMPORTANCE_HIGH,
          NotificationCompat.PRIORITY_HIGH
        )
      }

      val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: return

      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        if (channelId == "sbridge_push_normal_v4") {
          manager.deleteNotificationChannel("sbridge_push_normal")
          manager.deleteNotificationChannel("sbridge_push_normal_v2")
          manager.deleteNotificationChannel("sbridge_push_normal_v3")
        }
        if (channelId == "sbridge_push_high_v2") {
          manager.deleteNotificationChannel("sbridge_push_high")
        }
        if (channelId == "sbridge_push_urgent_v2") {
          manager.deleteNotificationChannel("sbridge_push_urgent")
        }
        val channel = NotificationChannel(channelId, channelName, importance).apply {
          description = channelDesc
          when (channelId) {
            "sbridge_push_low" -> {
              setSound(null, null)
              enableVibration(false)
            }
            "sbridge_push_normal_v4" -> {
              setSound(null, null)
              enableVibration(true)
              vibrationPattern = NORMAL_VIBRATION_PATTERN
            }
            "sbridge_push_high_v2" -> {
              enableVibration(true)
              vibrationPattern = HIGH_VIBRATION_PATTERN
            }
            "sbridge_push_urgent_v2" -> {
              val urgentSoundUri = Uri.parse("android.resource://${context.packageName}/${R.raw.sbridge_urgent}")
              val urgentAudioAttrs = AudioAttributes.Builder()
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .setUsage(AudioAttributes.USAGE_ALARM)
                .build()
              setSound(urgentSoundUri, urgentAudioAttrs)
              enableVibration(true)
              vibrationPattern = URGENT_VIBRATION_PATTERN
              enableLights(true)
              lightColor = 0xFFDC2626.toInt()
            }
          }
        }
        manager.createNotificationChannel(channel)
      }

      val openIntent = Intent(context, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val openPending = PendingIntent.getActivity(
        context,
        notificationSeq.get(),
        openIntent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
      )

      val builder = NotificationCompat.Builder(context, channelId)
        .setContentTitle(title)
        .setContentText(body)
        .setStyle(NotificationCompat.BigTextStyle().bigText(body))
        .setSmallIcon(R.mipmap.ic_launcher_monochrome)
        .setAutoCancel(true)
        .setPriority(compatPriority)
        .setContentIntent(openPending)

      when (channelId) {
        "sbridge_push_low" -> builder.setSilent(true)
        "sbridge_push_normal_v4" -> {
          builder.setSound(null)
          builder.setVibrate(NORMAL_VIBRATION_PATTERN)
        }
        "sbridge_push_high_v2" -> {
          builder.setVibrate(HIGH_VIBRATION_PATTERN)
        }
        "sbridge_push_urgent_v2" -> {
          val urgentSoundUri = Uri.parse("android.resource://${context.packageName}/${R.raw.sbridge_urgent}")
          builder.setSmallIcon(R.drawable.ic_stat_urgent)
          builder.setCategory(NotificationCompat.CATEGORY_ALARM)
          builder.setColor(0xFFDC2626.toInt())
          builder.setSound(urgentSoundUri)
          builder.setVibrate(URGENT_VIBRATION_PATTERN)
        }
      }

      manager.notify(notificationSeq.getAndIncrement(), builder.build())
    }

    private data class NotificationProfile(
      val channelId: String,
      val channelName: String,
      val channelDesc: String,
      val importance: Int,
      val compatPriority: Int
    )

    @JvmStatic
    fun takeSharedFiles(): Array<String> {
      synchronized(pendingSharedPaths) {
        val copy = pendingSharedPaths.toTypedArray()
        pendingSharedPaths.clear()
        return copy
      }
    }

    @JvmStatic
    fun takeSharedTexts(): Array<String> {
      synchronized(pendingSharedTexts) {
        val copy = pendingSharedTexts.toTypedArray()
        pendingSharedTexts.clear()
        return copy
      }
    }

    @JvmStatic
    fun getDeviceName(context: Context): String {
      val custom = try {
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
      } catch (_: Exception) {
        null
      }
      if (!custom.isNullOrBlank() && custom != "localhost") {
        return custom.trim()
      }
      val manufacturer = Build.MANUFACTURER?.trim().orEmpty()
      val model = Build.MODEL?.trim().orEmpty()
      return when {
        model.isEmpty() -> "Android"
        manufacturer.isEmpty() -> model
        model.startsWith(manufacturer, ignoreCase = true) -> model
        else -> "$manufacturer $model"
      }
    }

    @JvmStatic
    fun installApk(context: Context, apkPath: String) {
      val file = File(apkPath)
      val uri = FileProvider.getUriForFile(
        context,
        "${context.packageName}.fileprovider",
        file
      )
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      context.startActivity(intent)
    }

    @JvmStatic
    fun openFile(context: Context, filePath: String) {
      val (uri, mime, title) = if (filePath.startsWith("content://")) {
        val u = Uri.parse(filePath)
        val m = context.contentResolver.getType(u) ?: "*/*"
        Triple(u, m, "Archivo")
      } else {
        val file = File(filePath)
        val u = FileProvider.getUriForFile(
          context,
          "${context.packageName}.fileprovider",
          file
        )
        val ext = file.extension.lowercase()
        val m = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "*/*"
        Triple(u, m, file.name)
      }
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mime)
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      context.startActivity(Intent.createChooser(intent, title).apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      })
    }

    private fun resolveDownloadsBase(context: Context): String {
      val roots = listOf(context.filesDir, context.noBackupFilesDir, context.dataDir)
      for (root in roots) {
        if (!root.exists()) continue
        val cfg = try {
          root.walkTopDown().maxDepth(3).firstOrNull { it.isFile && it.name == "download_dir.txt" }
        } catch (_: Exception) {
          null
        } ?: continue
        val raw = try {
          cfg.readText(Charsets.UTF_8).trim().trim('/')
        } catch (_: Exception) {
          ""
        }
        if (raw.isNotEmpty()) {
          return when {
            raw.startsWith("Download", ignoreCase = true) -> raw
            raw.startsWith("Documents", ignoreCase = true) -> raw
            else -> "${Environment.DIRECTORY_DOWNLOADS}/$raw"
          }
        }
      }
      return "${Environment.DIRECTORY_DOWNLOADS}/SBridge"
    }

    @JvmStatic
    fun exportToDownloads(context: Context, sourcePath: String, fileName: String): String {
      val srcFile = File(sourcePath)
      val ext = File(fileName).extension.lowercase()
      val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
        ?: "application/octet-stream"

      val monthFolder = currentMonthFolder()

      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val values = ContentValues().apply {
          put(MediaStore.MediaColumns.DISPLAY_NAME, fileName)
          put(MediaStore.MediaColumns.MIME_TYPE, mime)
          put(
            MediaStore.MediaColumns.RELATIVE_PATH,
            "${resolveDownloadsBase(context)}/$monthFolder"
          )
          put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
          ?: throw IllegalStateException("No se pudo crear archivo en Descargas/SBridge/$monthFolder")
        try {
          resolver.openOutputStream(uri)?.use { out ->
            FileInputStream(srcFile).use { input ->
              input.copyTo(out)
            }
          } ?: throw IllegalStateException("No se pudo abrir stream de salida")
          values.clear()
          values.put(MediaStore.MediaColumns.IS_PENDING, 0)
          resolver.update(uri, values, null, null)
          return uri.toString()
        } catch (e: Exception) {
          resolver.delete(uri, null, null)
          throw e
        }
      } else {
        @Suppress("DEPRECATION")
        val downloadsDir = File(
          Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
          "SBridge/$monthFolder"
        )
        if (!downloadsDir.exists()) downloadsDir.mkdirs()
        var target = File(downloadsDir, fileName)
        var counter = 1
        while (target.exists()) {
          val dot = fileName.lastIndexOf('.')
          val candidate = if (dot > 0) {
            "${fileName.substring(0, dot)}_$counter${fileName.substring(dot)}"
          } else {
            "${fileName}_$counter"
          }
          target = File(downloadsDir, candidate)
          counter++
        }
        FileInputStream(srcFile).use { input ->
          FileOutputStream(target).use { output ->
            input.copyTo(output)
          }
        }
        MediaScannerConnection.scanFile(context, arrayOf(target.absolutePath), arrayOf(mime), null)
        return target.absolutePath
      }
    }

    @JvmStatic
    fun listDownloads(context: Context): String {
      val arr = JSONArray()
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val projection = arrayOf(
          MediaStore.MediaColumns._ID,
          MediaStore.MediaColumns.DISPLAY_NAME,
          MediaStore.MediaColumns.SIZE,
          MediaStore.MediaColumns.DATE_MODIFIED,
          MediaStore.MediaColumns.RELATIVE_PATH
        )
        val selection = "${MediaStore.MediaColumns.RELATIVE_PATH} LIKE ?"
        val selectionArgs = arrayOf("%${resolveDownloadsBase(context)}%")
        val sortOrder = "${MediaStore.MediaColumns.DATE_MODIFIED} DESC"
        context.contentResolver.query(
          MediaStore.Downloads.EXTERNAL_CONTENT_URI,
          projection,
          selection,
          selectionArgs,
          sortOrder
        )?.use { cursor ->
          val idCol = cursor.getColumnIndexOrThrow(MediaStore.MediaColumns._ID)
          val nameCol = cursor.getColumnIndexOrThrow(MediaStore.MediaColumns.DISPLAY_NAME)
          val sizeCol = cursor.getColumnIndexOrThrow(MediaStore.MediaColumns.SIZE)
          val modCol = cursor.getColumnIndexOrThrow(MediaStore.MediaColumns.DATE_MODIFIED)
          val relCol = cursor.getColumnIndexOrThrow(MediaStore.MediaColumns.RELATIVE_PATH)
          val marker = "${Environment.DIRECTORY_DOWNLOADS}/SBridge/"
          while (cursor.moveToNext()) {
            val id = cursor.getLong(idCol)
            val uri = Uri.withAppendedPath(
              MediaStore.Downloads.EXTERNAL_CONTENT_URI,
              id.toString()
            )
            val rawName = cursor.getString(nameCol) ?: "archivo"
            val relPath = cursor.getString(relCol).orEmpty()
            val subFolder = relPath.substringAfter(marker, "").trim('/')
            val displayName = if (subFolder.isNotEmpty()) "$subFolder/$rawName" else rawName
            val obj = JSONObject()
            obj.put("name", displayName)
            obj.put("path", uri.toString())
            obj.put("size", cursor.getLong(sizeCol))
            obj.put("modifiedMs", cursor.getLong(modCol) * 1000L)
            arr.put(obj)
          }
        }
      } else {
        @Suppress("DEPRECATION")
        val dir = File(
          Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
          "SBridge"
        )
        if (dir.exists()) {
          dir.walkTopDown().filter { it.isFile }.sortedByDescending { it.lastModified() }.forEach { f ->
            val relName = f.relativeTo(dir).path.replace('\\', '/')
            val obj = JSONObject()
            obj.put("name", relName)
            obj.put("path", f.absolutePath)
            obj.put("size", f.length())
            obj.put("modifiedMs", f.lastModified())
            arr.put(obj)
          }
        }
      }
      return arr.toString()
    }

    @JvmStatic
    fun deleteDownloadedFile(context: Context, filePath: String): Boolean {
      return if (filePath.startsWith("content://")) {
        context.contentResolver.delete(Uri.parse(filePath), null, null) > 0
      } else {
        File(filePath).delete()
      }
    }

    @JvmStatic
    fun getClipboardText(context: Context): String {
      var result = ""
      val runRead = {
        try {
          val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
          val clip = cm?.primaryClip
          if (clip != null && clip.itemCount > 0) {
            result = clip.getItemAt(0).coerceToText(context)?.toString() ?: ""
          }
        } catch (_: Exception) {
        }
      }
      if (Looper.myLooper() == Looper.getMainLooper()) {
        runRead()
      } else {
        val latch = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post {
          runRead()
          latch.countDown()
        }
        latch.await(2, TimeUnit.SECONDS)
      }
      return result
    }

    @JvmStatic
    fun setClipboardText(context: Context, text: String) {
      val runWrite = {
        try {
          val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
          cm?.setPrimaryClip(ClipData.newPlainText("SBridge", text))
        } catch (_: Exception) {
        }
      }
      if (Looper.myLooper() == Looper.getMainLooper()) {
        runWrite()
      } else {
        val latch = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post {
          runWrite()
          latch.countDown()
        }
        latch.await(2, TimeUnit.SECONDS)
      }
    }

    @JvmStatic
    fun getClipboardImage(context: Context): ByteArray {
      var result = ByteArray(0)
      val runRead = {
        try {
          val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
          val clip = cm?.primaryClip
          if (clip != null && clip.itemCount > 0) {
            val uri = clip.getItemAt(0).uri
            if (uri != null) {
              val mime = context.contentResolver.getType(uri) ?: ""
              if (mime.startsWith("image/")) {
                context.contentResolver.openInputStream(uri)?.use { stream ->
                  val raw = stream.readBytes()
                  if (raw.size <= 12 * 1024 * 1024) {
                    val bmp = BitmapFactory.decodeByteArray(raw, 0, raw.size)
                    if (bmp != null) {
                      val baos = java.io.ByteArrayOutputStream()
                      bmp.compress(Bitmap.CompressFormat.PNG, 100, baos)
                      bmp.recycle()
                      val png = baos.toByteArray()
                      if (png.size <= 11 * 1024 * 1024) {
                        result = png
                      }
                    } else if (mime == "image/png" || mime == "image/jpeg") {
                      result = raw
                    }
                  }
                }
              }
            }
          }
        } catch (_: Exception) {
        }
      }
      if (Looper.myLooper() == Looper.getMainLooper()) {
        runRead()
      } else {
        val latch = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post {
          runRead()
          latch.countDown()
        }
        latch.await(3, TimeUnit.SECONDS)
      }
      return result
    }

    @JvmStatic
    fun setClipboardImage(context: Context, bytes: ByteArray, mime: String) {
      val runWrite = {
        try {
          context.cacheDir.listFiles()?.forEach { f ->
            if (f.name.startsWith("clipboard_img_")) {
              f.delete()
            }
          }
          val ext = when {
            mime.contains("jpeg") || mime.contains("jpg") -> "jpg"
            mime.contains("webp") -> "webp"
            else -> "png"
          }
          val file = java.io.File(context.cacheDir, "clipboard_img_${System.currentTimeMillis()}.$ext")
          file.writeBytes(bytes)
          val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
          val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
          cm?.setPrimaryClip(ClipData.newUri(context.contentResolver, "SBridge Image", uri))
        } catch (_: Exception) {
        }
      }
      if (Looper.myLooper() == Looper.getMainLooper()) {
        runWrite()
      } else {
        val latch = CountDownLatch(1)
        Handler(Looper.getMainLooper()).post {
          runWrite()
          latch.countDown()
        }
        latch.await(3, TimeUnit.SECONDS)
      }
    }

    @JvmStatic
    fun resolveContentUri(context: Context, uriString: String, outDir: String): String {
      val uri = Uri.parse(uriString)
      var displayName: String? = null
      context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) {
          val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
          if (idx >= 0) {
            displayName = cursor.getString(idx)
          }
        }
      }
      val safeName = (displayName ?: "archivo_${System.currentTimeMillis()}")
        .replace('/', '_')
        .replace('\\', '_')
      val dir = File(outDir)
      if (!dir.exists()) dir.mkdirs()
      var target = File(dir, safeName)
      var counter = 1
      while (target.exists()) {
        val dot = safeName.lastIndexOf('.')
        val candidate = if (dot > 0) {
          "${safeName.substring(0, dot)}_$counter${safeName.substring(dot)}"
        } else {
          "${safeName}_$counter"
        }
        target = File(dir, candidate)
        counter++
      }
      context.contentResolver.openInputStream(uri)?.use { input ->
        FileOutputStream(target).use { output ->
          input.copyTo(output)
        }
      } ?: throw IllegalStateException("No se pudo abrir $uriString")
      return target.absolutePath
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.parseColor("#05082c")),
      navigationBarStyle = SystemBarStyle.dark(Color.parseColor("#05082c"))
    )
    super.onCreate(savedInstanceState)
    activeActivity = java.lang.ref.WeakReference(this)

    val rootView = findViewById<android.view.View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(rootView) { view, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars())
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      view.setBackgroundColor(Color.parseColor("#05082c"))
      insets
    }

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
        != PackageManager.PERMISSION_GRANTED
      ) {
        ActivityCompat.requestPermissions(
          this,
          arrayOf(Manifest.permission.POST_NOTIFICATIONS),
          100
        )
      }
    }

    ensureNotificationChannels(this)
    SBridgeBackgroundService.isListenerActive = true
    ContextCompat.startForegroundService(
      this,
      Intent(this, SBridgeBackgroundService::class.java)
    )
    SBridgeMessagingService.syncFcmToken(this)

    if (!isIgnoringBatteryOptimizations(this)) {
      requestIgnoreBatteryOptimizations(this)
    }

    handleShareIntent(intent)
  }

  @Suppress("DEPRECATION")
  override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
    super.onActivityResult(requestCode, resultCode, data)
    if (requestCode == REQ_PICK_DOWNLOAD_DIR) {
      val treeUri = data?.data
      if (resultCode == RESULT_OK && treeUri != null) {
        try {
          val takeFlags =
            data.flags and (Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
          contentResolver.takePersistableUriPermission(treeUri, takeFlags)
        } catch (_: Exception) {
        }
        val docId = try {
          DocumentsContract.getTreeDocumentId(treeUri)
        } catch (_: Exception) {
          ""
        }
        val rel = when {
          docId.startsWith("primary:") -> docId.removePrefix("primary:").trim('/')
          docId.contains(":") -> docId.substringAfter(':').trim('/')
          else -> docId.trim('/')
        }
        pendingPickedFolder = rel.ifEmpty { "Download/SBridge" }
      } else {
        pendingPickedFolder = ""
      }
    }
  }

  override fun onDestroy() {
    if (activeActivity?.get() === this) {
      activeActivity = null
    }
    super.onDestroy()
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleShareIntent(intent)
  }

  private fun handleShareIntent(intent: Intent?) {
    if (intent == null) return
    val uris = mutableListOf<Uri>()
    when (intent.action) {
      Intent.ACTION_SEND -> {
        val uri = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
          intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
          @Suppress("DEPRECATION")
          intent.getParcelableExtra(Intent.EXTRA_STREAM)
        }
        if (uri != null) {
          uris.add(uri)
        } else {
          val sharedText = intent.getStringExtra(Intent.EXTRA_TEXT)
          if (!sharedText.isNullOrBlank()) {
            synchronized(pendingSharedTexts) {
              pendingSharedTexts.add(sharedText)
            }
          }
        }
      }
      Intent.ACTION_SEND_MULTIPLE -> {
        val list = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
          intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
        } else {
          @Suppress("DEPRECATION")
          intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
        }
        if (list != null) uris.addAll(list)
      }
    }
    if (uris.isEmpty()) {
      intent.action = null
      return
    }

    val outDir = File(cacheDir, "shared").absolutePath
    val resolved = mutableListOf<String>()
    for (uri in uris) {
      try {
        resolved.add(resolveContentUri(this, uri.toString(), outDir))
      } catch (_: Exception) {
      }
    }
    if (resolved.isNotEmpty()) {
      synchronized(pendingSharedPaths) {
        pendingSharedPaths.addAll(resolved)
      }
    }
    intent.action = null
  }
}
