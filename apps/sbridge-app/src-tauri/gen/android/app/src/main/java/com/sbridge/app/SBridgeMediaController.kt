package com.sbridge.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Base64

class SBridgeMediaActionReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent?) {
    val action = when (intent?.action) {
      SBridgeMediaController.ACTION_PLAY_PAUSE -> "play_pause"
      SBridgeMediaController.ACTION_NEXT -> "next"
      SBridgeMediaController.ACTION_PREV -> "previous"
      SBridgeMediaController.ACTION_STOP -> "stop"
      else -> return
    }
    SBridgeMediaController.dispatchAction(action)
  }
}

object SBridgeMediaController {
  private const val CHANNEL_ID = "sbridge_remote_media"
  private const val NOTIFICATION_ID = 1002

  const val ACTION_PLAY_PAUSE = "com.sbridge.app.REMOTE_MEDIA_PLAY_PAUSE"
  const val ACTION_NEXT = "com.sbridge.app.REMOTE_MEDIA_NEXT"
  const val ACTION_PREV = "com.sbridge.app.REMOTE_MEDIA_PREV"
  const val ACTION_STOP = "com.sbridge.app.REMOTE_MEDIA_STOP"

  private val mainHandler = Handler(Looper.getMainLooper())
  private var mediaSession: MediaSession? = null
  @Volatile private var currentPeerId: String = ""
  @Volatile private var lastIsPlaying: Boolean = false
  @Volatile private var lastArtworkB64: String? = null
  private var lastArtworkBmp: Bitmap? = null

  @JvmStatic
  external fun nativeOnRemoteMediaAction(peerId: String, action: String)

  @JvmStatic
  fun dispatchAction(action: String) {
    val peerId = currentPeerId
    if (peerId.isEmpty()) return
    try {
      nativeOnRemoteMediaAction(peerId, action)
    } catch (_: UnsatisfiedLinkError) {
    } catch (_: Exception) {
    }
  }

  private fun ensureSession(context: Context): MediaSession {
    val existing = mediaSession
    if (existing != null) return existing

    val appCtx = context.applicationContext
    val session = MediaSession(appCtx, "SBridgeRemoteMedia")
    session.setCallback(object : MediaSession.Callback() {
      override fun onPlay() {
        if (!lastIsPlaying) {
          dispatchAction("play_pause")
        }
      }

      override fun onPause() {
        if (lastIsPlaying) {
          dispatchAction("play_pause")
        }
      }

      override fun onSkipToNext() {
        dispatchAction("next")
      }

      override fun onSkipToPrevious() {
        dispatchAction("previous")
      }

      override fun onStop() {
        dispatchAction("stop")
        clearRemoteMedia(appCtx)
      }

      override fun onSeekTo(pos: Long) {
        dispatchAction("seek:${pos.coerceAtLeast(0L)}")
      }
    }, mainHandler)
    mediaSession = session
    return session
  }

  private fun ensureChannel(context: Context) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
      if (nm.getNotificationChannel(CHANNEL_ID) == null) {
        val channel = NotificationChannel(
          CHANNEL_ID,
          "Control multimedia remoto",
          NotificationManager.IMPORTANCE_LOW
        ).apply {
          description = "Muestra y controla la reproducción multimedia de tu PC desde la pantalla de bloqueo."
          setShowBadge(false)
          lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        nm.createNotificationChannel(channel)
      }
    }
  }

  private fun decodeArtwork(artworkBase64: String?): Bitmap? {
    if (artworkBase64.isNullOrBlank()) {
      lastArtworkB64 = null
      lastArtworkBmp = null
      return null
    }
    if (artworkBase64 == lastArtworkB64 && lastArtworkBmp != null) {
      return lastArtworkBmp
    }
    return try {
      val bytes = Base64.decode(artworkBase64, Base64.DEFAULT)
      val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
      if (bmp != null) {
        lastArtworkB64 = artworkBase64
        lastArtworkBmp = bmp
      }
      bmp
    } catch (_: Exception) {
      null
    }
  }

  private fun actionPendingIntent(context: Context, action: String, requestCode: Int): PendingIntent {
    val intent = Intent(context, SBridgeMediaActionReceiver::class.java).apply {
      this.action = action
    }
    return PendingIntent.getBroadcast(
      context,
      requestCode,
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
  }

  @JvmStatic
  fun updateRemoteMedia(
    context: Context,
    peerId: String,
    peerName: String,
    active: Boolean,
    isPlaying: Boolean,
    title: String,
    artist: String,
    player: String,
    artworkBase64: String?,
    positionMs: Long,
    durationMs: Long
  ) {
    val appCtx = context.applicationContext
    mainHandler.post {
      if (!active) {
        clearRemoteMediaOnMain(appCtx)
        return@post
      }

      currentPeerId = peerId
      lastIsPlaying = isPlaying

      ensureChannel(appCtx)
      val session = ensureSession(appCtx)
      val artworkBmp = decodeArtwork(artworkBase64)

      val displayTitle = title.ifBlank {
        if (isPlaying) "Reproduciendo en $peerName" else "En pausa ($peerName)"
      }
      val displayArtist = artist.ifBlank {
        player.ifBlank { peerName }
      }
      val displayAlbum = if (artist.isNotBlank() && player.isNotBlank()) {
        "$player • $peerName"
      } else {
        peerName
      }

      val metaBuilder = MediaMetadata.Builder()
        .putString(MediaMetadata.METADATA_KEY_TITLE, displayTitle)
        .putString(MediaMetadata.METADATA_KEY_ARTIST, displayArtist)
        .putString(MediaMetadata.METADATA_KEY_ALBUM, displayAlbum)
      if (durationMs > 0L) {
        metaBuilder.putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs)
      }
      if (artworkBmp != null) {
        metaBuilder.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artworkBmp)
        metaBuilder.putBitmap(MediaMetadata.METADATA_KEY_ART, artworkBmp)
      }
      session.setMetadata(metaBuilder.build())

      val playbackActions =
        PlaybackState.ACTION_PLAY or
          PlaybackState.ACTION_PAUSE or
          PlaybackState.ACTION_PLAY_PAUSE or
          PlaybackState.ACTION_SKIP_TO_NEXT or
          PlaybackState.ACTION_SKIP_TO_PREVIOUS or
          PlaybackState.ACTION_STOP or
          PlaybackState.ACTION_SEEK_TO

      val stateCode = if (isPlaying) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED
      val speed = if (isPlaying) 1.0f else 0.0f
      val statePos = if (positionMs >= 0L) positionMs else PlaybackState.PLAYBACK_POSITION_UNKNOWN
      val playbackState = PlaybackState.Builder()
        .setActions(playbackActions)
        .setState(stateCode, statePos, speed)
        .build()
      session.setPlaybackState(playbackState)
      session.isActive = true

      val openIntent = Intent(appCtx, MainActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
      }
      val openPending = PendingIntent.getActivity(
        appCtx,
        10,
        openIntent,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
      )

      val prevPending = actionPendingIntent(appCtx, ACTION_PREV, 11)
      val playPausePending = actionPendingIntent(appCtx, ACTION_PLAY_PAUSE, 12)
      val nextPending = actionPendingIntent(appCtx, ACTION_NEXT, 13)

      val playPauseIcon = if (isPlaying) {
        android.R.drawable.ic_media_pause
      } else {
        android.R.drawable.ic_media_play
      }
      val playPauseLabel = if (isPlaying) "Pausar" else "Reproducir"

      val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        Notification.Builder(appCtx, CHANNEL_ID)
      } else {
        @Suppress("DEPRECATION")
        Notification.Builder(appCtx)
      }

      builder
        .setSmallIcon(R.mipmap.ic_launcher_monochrome)
        .setContentTitle(displayTitle)
        .setContentText(displayArtist)
        .setSubText(peerName)
        .setContentIntent(openPending)
        .setVisibility(Notification.VISIBILITY_PUBLIC)
        .setOngoing(isPlaying)
        .setOnlyAlertOnce(true)
        .addAction(
          Notification.Action.Builder(
            android.R.drawable.ic_media_previous,
            "Anterior",
            prevPending
          ).build()
        )
        .addAction(
          Notification.Action.Builder(
            playPauseIcon,
            playPauseLabel,
            playPausePending
          ).build()
        )
        .addAction(
          Notification.Action.Builder(
            android.R.drawable.ic_media_next,
            "Siguiente",
            nextPending
          ).build()
        )
        .setStyle(
          Notification.MediaStyle()
            .setMediaSession(session.sessionToken)
            .setShowActionsInCompactView(0, 1, 2)
        )

      if (artworkBmp != null) {
        builder.setLargeIcon(artworkBmp)
      }

      val nm = appCtx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
      nm?.notify(NOTIFICATION_ID, builder.build())
    }
  }

  @JvmStatic
  fun clearRemoteMedia(context: Context) {
    val appCtx = context.applicationContext
    mainHandler.post {
      clearRemoteMediaOnMain(appCtx)
    }
  }

  private fun clearRemoteMediaOnMain(appCtx: Context) {
    lastIsPlaying = false
    mediaSession?.let { session ->
      session.setPlaybackState(
        PlaybackState.Builder()
          .setState(PlaybackState.STATE_NONE, PlaybackState.PLAYBACK_POSITION_UNKNOWN, 0f)
          .build()
      )
      session.isActive = false
    }
    val nm = appCtx.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
    nm?.cancel(NOTIFICATION_ID)
  }
}
