package com.virya.tauri_app

import android.app.Activity
import android.content.ContentResolver
import android.net.Uri
import androidx.annotation.Keep
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

@Keep
@InvokeArg
class DocumentArgs {
    lateinit var uri: String
    lateinit var path: String
    var maxBytes: Long = 0
}

@Keep
@TauriPlugin
class DocumentPlugin(private val activity: Activity) : Plugin(activity) {
    @Command
    fun readDocument(invoke: Invoke) = transfer(invoke, "read") { uri, file, args ->
        val source = activity.contentResolver.openInputStream(uri)
            ?: throw IOException("The selected document could not be opened")
        source.use { input ->
            file.outputStream().use { output -> copyDocument(input, output, args.maxBytes) }
        }
    }

    @Command
    fun writeDocument(invoke: Invoke) = transfer(invoke, "write") { uri, file, _ ->
        file.inputStream().use { input ->
            val destination = activity.contentResolver.openOutputStream(uri, "wt")
                ?: throw IOException("The destination document could not be opened")
            destination.use { output -> input.copyTo(output) }
        }
    }

    private fun transfer(invoke: Invoke, operation: String, copy: (Uri, File, DocumentArgs) -> Unit) {
        val args = invoke.parseArgs(DocumentArgs::class.java)
        Thread({
            val uri = Uri.parse(args.uri)
            if (uri.scheme != ContentResolver.SCHEME_CONTENT) {
                invoke.reject("Select a document from the Android file picker.")
                return@Thread
            }
            val error = transferDocument(operation) { copy(uri, File(args.path), args) }
            if (error == null) invoke.resolve(JSObject()) else invoke.reject(error)
        }, "resonance-document-$operation").start()
    }
}

// Providers can also throw runtime exceptions when a document disappears.
// Keep those failures on the command boundary and avoid exposing provider paths.
internal fun transferDocument(operation: String, copy: () -> Unit): String? = try {
    copy()
    null
} catch (_: DocumentTooLarge) {
    "The catalogue backup exceeds 512 MiB."
} catch (_: SecurityException) {
    "Access to the selected document expired. Select it again."
} catch (_: Exception) {
    "Could not $operation the selected document. Check that it is available and there is enough storage."
}

internal class DocumentTooLarge : IOException()

internal fun copyDocument(input: InputStream, output: OutputStream, maxBytes: Long) {
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    var remaining = maxBytes
    while (true) {
        val read = input.read(buffer)
        if (read == -1) return
        if (read > remaining) throw DocumentTooLarge()
        output.write(buffer, 0, read)
        remaining -= read
    }
}
