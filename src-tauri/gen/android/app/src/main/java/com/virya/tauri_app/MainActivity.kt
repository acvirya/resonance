package com.virya.tauri_app

import android.content.Context
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private external fun initTls(context: Context)
  private external fun initYoutube(extractor: Class<*>)

  override fun onCreate(savedInstanceState: Bundle?) {
    System.loadLibrary("tauri_app_lib")
    initTls(applicationContext)
    initYoutube(AndroidYoutubeExtractor::class.java)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
