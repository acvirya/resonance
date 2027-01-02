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
    private lateinit var plugins: File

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
        if (state.getString("yt-dlp", null) != BuildConfig.YT_DLP_VERSION) {
            val script = File(app.noBackupFilesDir, "youtubedl-android/yt-dlp/yt-dlp")
            check(!script.exists() || script.delete()) { "Cannot refresh the bundled yt-dlp script" }
        }
        tool.init(app)
        plugins = File(app.noBackupFilesDir, "youtube-plugins")
        val bundle = File(plugins, "pot")
        check(!bundle.exists() || bundle.deleteRecursively()) { "Cannot refresh yt-dlp plugins" }
        copyAssets(app, "pot-plugins/pot", bundle)
        state.edit().putString("yt-dlp", BuildConfig.YT_DLP_VERSION).apply()
        initialized = true
        return tool
    }

    private fun copyAssets(app: Context, path: String, destination: File) {
        val entries = app.assets.list(path).orEmpty()
        if (entries.isEmpty()) {
            app.assets.open(path).use { input -> destination.outputStream().use { input.copyTo(it) } }
            return
        }
        check(destination.mkdirs() || destination.isDirectory)
        for (name in entries) copyAssets(app, "$path/$name", File(destination, name))
    }

    @JvmStatic
    fun run(args: Array<String>): String {
        val tool = runtime()
        val commands = args.toMutableList()
        val reset = commands.indexOf("--no-plugin-dirs")
        if (reset >= 0) commands.addAll(reset + 1, listOf("--plugin-dirs", plugins.absolutePath))
        val request = YoutubeDLRequest(emptyList())
            .addCommands(commands)
        val output = tool.execute(request).out
        require(output.toByteArray().size <= 8 * 1024 * 1024) { "The metadata response is too large" }
        return output
    }
}
