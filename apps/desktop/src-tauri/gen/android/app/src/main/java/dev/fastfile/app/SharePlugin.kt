package dev.fastfile.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.webkit.WebView
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * "Share → FastFile": files other apps hand to us with ACTION_SEND / ACTION_SEND_MULTIPLE.
 *
 * The shared `content://` URIs are kept until the UI asks for them (`takeShared`, on start and
 * whenever the app comes back to the screen). Each URI is handed out once.
 */
@TauriPlugin
class SharePlugin(private val activity: Activity) : Plugin(activity) {
  private val pending = mutableListOf<String>()

  override fun load(webView: WebView) {
    collect(activity.intent)
  }

  override fun onNewIntent(intent: Intent) {
    collect(intent)
  }

  @Command
  fun takeShared(invoke: Invoke) {
    val paths = JSArray()
    synchronized(pending) {
      pending.forEach { paths.put(it) }
      pending.clear()
    }
    invoke.resolve(JSObject().put("paths", paths))
  }

  private fun collect(intent: Intent?) {
    if (intent == null) return
    val uris = when (intent.action) {
      Intent.ACTION_SEND -> listOfNotNull(intent.stream())
      Intent.ACTION_SEND_MULTIPLE -> intent.streams()
      else -> emptyList()
    }
    val shared = uris.filter(::isForeignContent)
    if (shared.isEmpty()) return
    synchronized(pending) { shared.forEach { pending.add(it.toString()) } }
    // Handled: a later configuration change must not share the same files again.
    intent.action = Intent.ACTION_MAIN
  }

  /**
   * Only files another app grants us through its own content provider. A `file://` URI, or one
   * of our own provider, would make FastFile read its private files (the identity key) on behalf
   * of whichever app sent the intent, ready to be sent away.
   */
  private fun isForeignContent(uri: Uri): Boolean =
    uri.scheme == "content" && uri.authority?.startsWith(activity.packageName) != true

  private fun Intent.stream(): Uri? =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
      @Suppress("DEPRECATION")
      getParcelableExtra(Intent.EXTRA_STREAM)
    }

  private fun Intent.streams(): List<Uri> =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
    } else {
      @Suppress("DEPRECATION")
      getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
    }
}
