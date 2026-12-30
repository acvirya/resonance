package com.virya.tauri_app

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.OutputStream

class DocumentPluginTest {
    @Test
    fun returnsOneSafeFailureForUnavailableProviders() {
        assertNull(transferDocument("read") {})
        val unavailable = transferDocument("read") { throw IllegalArgumentException("private URI") }
        assertEquals(
            "Could not read the selected document. Check that it is available and there is enough storage.",
            unavailable,
        )
        assertEquals(unavailable, transferDocument("read") { throw IOException("missing file") })
        assertEquals(
            "Access to the selected document expired. Select it again.",
            transferDocument("write") { throw SecurityException() },
        )
        assertEquals(
            "The catalogue backup exceeds 512 MiB.",
            transferDocument("read") { throw DocumentTooLarge() },
        )
    }

    @Test
    fun copiesAnEntireDocumentAtTheLimit() {
        val source = ByteArray(DEFAULT_BUFFER_SIZE * 2 + 5) { it.toByte() }
        val output = ByteArrayOutputStream()
        copyDocument(source.inputStream(), output, source.size.toLong())
        assertArrayEquals(source, output.toByteArray())
    }

    @Test
    fun rejectsAnOversizedDocumentWithoutWritingPastTheLimit() {
        val source = ByteArray(DEFAULT_BUFFER_SIZE + 2)
        val output = ByteArrayOutputStream()
        val failure = runCatching {
            copyDocument(source.inputStream(), output, source.size.toLong() - 1)
        }.exceptionOrNull()
        assertTrue(failure is DocumentTooLarge)
        assertTrue(output.size() <= source.size - 1)
    }

    @Test(expected = IOException::class)
    fun propagatesWriteFailures() {
        val diskFull = object : OutputStream() {
            override fun write(value: Int) = throw IOException("Disk full")
        }
        copyDocument(byteArrayOf(1).inputStream(), diskFull, 1)
    }
}
