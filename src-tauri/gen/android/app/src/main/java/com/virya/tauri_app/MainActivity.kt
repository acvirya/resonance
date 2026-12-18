package com.virya.tauri_app

import android.content.Context
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private external fun initTls(context: Context)
  private external fun initYoutube(extractor: Class<*>)

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    AndroidPlaybackControls.attach(webView)
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      private var awaitingWebView = false

      override fun handleOnBackPressed() {
        if (awaitingWebView) return
        awaitingWebView = true
        webView.evaluateJavascript(
          "window.dispatchEvent(new Event('resonance:back', { cancelable: true }))"
        ) { result ->
          awaitingWebView = false
          if (result != "false" && !isDestroyed) {
            isEnabled = false
            try {
              onBackPressedDispatcher.onBackPressed()
            } finally {
              isEnabled = true
            }
          }
        }
      }
    })
  }

  override fun onDestroy() {
    AndroidPlaybackControls.detach(this)
    super.onDestroy()
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    System.loadLibrary("tauri_app_lib")
    initTls(applicationContext)
    initYoutube(AndroidYoutubeExtractor::class.java)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
