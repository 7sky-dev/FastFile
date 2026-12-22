package dev.fastfile.app

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  // Android drops multicast packets addressed to other groups unless an app holds this lock,
  // which would make FastFile devices invisible to each other. Held while the app is open.
  private var multicastLock: WifiManager.MulticastLock? = null

  private var webView: WebView? = null

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    multicastLock = wifi?.createMulticastLock("fastfile-discovery")?.apply {
      setReferenceCounted(false)
      acquire()
    }
    askForNotifications()
    // Keeps the engine reachable when the app leaves the screen (see ReceiveService).
    ReceiveService.start(this)
    // Back sends the app to the background instead of closing it, like Home. The device stays
    // visible and can receive, and the Rust runtime is never torn down while its threads still
    // run, which aborted the process ("pthread_mutex_lock called on a destroyed mutex").
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val page = webView
        if (page == null) {
          moveTaskToBack(true)
          return
        }
        // The page takes Back first while its QR scanner is open (see ScanOverlay.tsx).
        page.evaluateJavascript("Boolean(window.fastfileBack && window.fastfileBack())") { handled ->
          if (handled != "true") moveTaskToBack(true)
        }
      }
    })
  }

  override fun onDestroy() {
    if (isFinishing) ReceiveService.stop(this)
    multicastLock?.takeIf { it.isHeld }?.release()
    multicastLock = null
    super.onDestroy()
  }

  /** Android 13+: the "ready to receive" and "files received" notifications need permission. */
  private fun askForNotifications() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
  }
}
