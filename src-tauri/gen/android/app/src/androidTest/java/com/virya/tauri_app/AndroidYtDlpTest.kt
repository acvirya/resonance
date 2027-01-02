// SPDX-License-Identifier: GPL-3.0-or-later
package com.virya.tauri_app

import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AndroidYtDlpTest {
    private fun extract(vararg args: String): String {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        AndroidYtDlp.attach(context.applicationContext)
        val result = JSONObject(AndroidYoutubeExtractor.run("yt-dlp", JSONArray(args.toList()).toString()))
        assertTrue(result.optString("error"), result.has("output"))
        return result.getString("output").trim()
    }

    @Test
    fun bundledRuntimeStartsWithoutNetwork() {
        val version = extract("--version")
        assertEquals(BuildConfig.YT_DLP_VERSION, version)
    }

    @Test
    fun searchMetadataOnlyWhenRequested() {
        if (InstrumentationRegistry.getArguments().getString("live") != "true") return
        val data = extract(
            "--ignore-config", "--no-plugin-dirs", "--no-colors", "--socket-timeout", "20",
            "--retries", "2", "--flat-playlist", "--playlist-items", "1:1",
            "--dump-single-json", "--", "ytsearchall:Resonance",
        )
        val entry = JSONObject(data).getJSONArray("entries").getJSONObject(0)
        assertTrue(entry.getString("id").isNotBlank())
        assertTrue(entry.getString("title").isNotBlank())
    }
}
