package com.virya.tauri_app

import android.content.Context
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  private external fun initTls(context: Context)

  override fun onCreate(savedInstanceState: Bundle?) {
    System.loadLibrary("tauri_app_lib")
    initTls(applicationContext)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
