package com.sbridge.app

import android.service.notification.NotificationListenerService

/**
 * Required by Android's MediaSessionManager.getActiveSessions() so SBridge
 * can inspect active media playback metadata when the user grants Notification Access.
 */
class SBridgeNotificationListener : NotificationListenerService()
