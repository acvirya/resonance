package com.virya.tauri_app

import android.content.Context
import android.content.Intent
import android.util.Log
import android.webkit.WebView
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.lang.ref.WeakReference
import org.json.JSONException
import org.json.JSONObject

internal object AndroidPlaybackControls {
    private const val BRIDGE = "resonanceMedia"
    private var view = WeakReference<WebView>(null)

    fun attach(webView: WebView, background: () -> Unit) {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return
        view = WeakReference(webView)
        WebViewCompat.addWebMessageListener(
            webView, BRIDGE, setOf("http://tauri.localhost", "https://tauri.localhost"),
        ) { source, message, _, mainFrame, _ ->
            if (!mainFrame || view.get() !== source) return@addWebMessageListener
            val snapshot = message.data ?: return@addWebMessageListener
            if (snapshot == "background") {
                background()
                return@addWebMessageListener
            }
            if (snapshot.length > 16_384) return@addWebMessageListener
            val context = source.context.applicationContext
            try {
                PlaybackControlsService.publish(context, MediaSnapshot.parse(snapshot))
            } catch (error: JSONException) {
                reportError("Invalid media session update")
            } catch (error: IllegalStateException) {
                reportError(error.message ?: "Android could not start playback controls")
            } catch (error: SecurityException) {
                reportError(error.message ?: "Android denied playback controls")
            }
        }
    }

    fun detach(context: Context) {
        if (view.get()?.context !== context) return
        view.clear()
        context.stopService(Intent(context, PlaybackControlsService::class.java))
    }

    fun control(action: String, position: Long? = null) {
        val detail = JSONObject().put("action", action).put("position", position)
        dispatch("resonance:media-control", detail)
    }

    fun reportError(message: String) {
        Log.w("ResonanceMedia", message)
        dispatch("resonance:media-error", JSONObject().put("message", message))
    }

    private fun dispatch(event: String, detail: JSONObject) {
        val current = view.get() ?: return
        current.evaluateJavascript(
            "window.dispatchEvent(new CustomEvent(${JSONObject.quote(event)}, { detail: $detail }))",
            null,
        )
    }
}

internal data class MediaSnapshot(
    val title: String,
    val artist: String,
    val position: Long,
    val duration: Long,
    val state: String,
) {
    val active: Boolean get() = state == "playing" || state == "buffering"

    companion object {
        fun parse(json: String): MediaSnapshot? {
            val value = JSONObject(json)
            val title = value.optString("title").take(512)
            if (title.isBlank()) return null
            return MediaSnapshot(
                title,
                value.optString("artist").take(512),
                value.optLong("position").coerceAtLeast(0),
                value.optLong("duration").coerceAtLeast(0),
                value.optString("state"),
            )
        }
    }
}
