package com.virya.tauri_app

import android.content.Context
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  // The Tauri app plugin dispatches Back to the UI before navigating WebView history.
  override val handleBackNavigation = false

  private external fun initTls(context: Context)
  private external fun initYoutube(extractor: Class<*>)

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    AndroidPlaybackControls.attach(webView) { moveTaskToBack(true) }
  }

  override fun onDestroy() {
    AndroidPlaybackControls.detach(this)
    super.onDestroy()
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    System.loadLibrary("tauri_app_lib")
    initTls(applicationContext)
    AndroidYtDlp.attach(applicationContext)
    initYoutube(AndroidYoutubeExtractor::class.java)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
