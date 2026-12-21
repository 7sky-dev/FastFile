package dev.fastfile.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder

/**
 * Keeps FastFile reachable while it is in the background.
 *
 * Without a foreground service Android stops the app's network soon after it leaves the screen,
 * so the phone disappears from other devices and incoming transfers fail. The service itself does
 * nothing but hold the Wi-Fi and multicast locks and show the "ready to receive" notification;
 * the Rust engine keeps running in the same process.
 */
class ReceiveService : Service() {
  private var wifiLock: WifiManager.WifiLock? = null
  private var multicastLock: WifiManager.MulticastLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    @Suppress("DEPRECATION") // Still the only lock that keeps throughput up with the screen off.
    wifiLock = wifi?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "fastfile-transfers")?.apply {
      setReferenceCounted(false)
      acquire()
    }
    multicastLock = wifi?.createMulticastLock("fastfile-background-discovery")?.apply {
      setReferenceCounted(false)
      acquire()
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val notification = buildNotification()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
    } else {
      startForeground(NOTIFICATION_ID, notification)
    }
    // If the system kills the process, the engine is gone too: nothing to restart.
    return START_NOT_STICKY
  }

  /** Swiping the app away from recents ends it, like on the desktop. */
  override fun onTaskRemoved(rootIntent: Intent?) {
    stopSelf()
    super.onTaskRemoved(rootIntent)
  }

  override fun onDestroy() {
    wifiLock?.takeIf { it.isHeld }?.release()
    multicastLock?.takeIf { it.isHeld }?.release()
    wifiLock = null
    multicastLock = null
    super.onDestroy()
  }

  private fun buildNotification(): Notification {
    val manager = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      val channel = NotificationChannel(
        CHANNEL_ID,
        getString(R.string.receive_channel_name),
        NotificationManager.IMPORTANCE_LOW, // No sound or pop-up: it is a status, not news.
      )
      channel.description = getString(R.string.receive_channel_description)
      channel.setShowBadge(false)
      manager.createNotificationChannel(channel)
    }
    val open = PendingIntent.getActivity(
      this,
      0,
      Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      Notification.Builder(this, CHANNEL_ID)
    } else {
      @Suppress("DEPRECATION")
      Notification.Builder(this)
    }
    return builder
      .setSmallIcon(R.drawable.ic_stat_fastfile)
      .setContentTitle(getString(R.string.receive_notification_title))
      .setContentText(getString(R.string.receive_notification_text))
      .setContentIntent(open)
      .setOngoing(true)
      .setShowWhen(false)
      .build()
  }

  companion object {
    private const val CHANNEL_ID = "fastfile-receive"
    private const val NOTIFICATION_ID = 1

    fun start(context: Context) {
      val intent = Intent(context, ReceiveService::class.java)
      try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          context.startForegroundService(intent)
        } else {
          context.startService(intent)
        }
      } catch (error: Exception) {
        // E.g. not allowed right now: the app still works while it is on screen.
        android.util.Log.w("FastFile", "could not start the background service", error)
      }
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, ReceiveService::class.java))
    }
  }
}
