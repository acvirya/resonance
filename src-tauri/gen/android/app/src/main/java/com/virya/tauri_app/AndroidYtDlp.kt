// SPDX-License-Identifier: GPL-3.0-or-later
package com.virya.tauri_app

import android.content.Context
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import java.io.File

/** Only the resolver supplies arguments. Keep the first Python unpack off the UI thread. */
object AndroidYtDlp {
    @Volatile private var context: Context? = null
    private var initialized = false

    fun attach(application: Context) {
        context = application
    }

    @Synchronized
    private fun runtime(): YoutubeDL {
        val app = checkNotNull(context) { "Android yt-dlp is not initialized" }
        val tool = YoutubeDL.getInstance()
        if (initialized) return tool
        // The library otherwise reuses the previous APK's script indefinitely.
        val state = app.getSharedPreferences("youtube-runtime", Context.MODE_PRIVATE)
        if (state.getInt("version", -1) != BuildConfig.VERSION_CODE) {
            val script = File(app.noBackupFilesDir, "youtubedl-android/yt-dlp/yt-dlp")
            check(!script.exists() || script.delete()) { "Cannot refresh the bundled yt-dlp script" }
        }
        tool.init(app)
        state.edit().putInt("version", BuildConfig.VERSION_CODE).apply()
        initialized = true
        return tool
    }

    @JvmStatic
    fun run(args: Array<String>): String {
        val request = YoutubeDLRequest(emptyList())
            .addCommands(args.toList())
        val output = runtime().execute(request).out
        require(output.toByteArray().size <= 8 * 1024 * 1024) { "The metadata response is too large" }
        return output
    }
}
