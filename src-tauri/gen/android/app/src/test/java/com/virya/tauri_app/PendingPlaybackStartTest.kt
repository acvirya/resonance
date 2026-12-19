package com.virya.tauri_app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PendingPlaybackStartTest {
    private val loading = MediaSnapshot("First track", "Artist", 0, 180_000, "buffering")

    @Test
    fun foregroundStartUsesTheLatestSnapshot() {
        val playing = loading.copy(title = "Replacement track", state = "playing")
        val pending = PendingPlaybackStart(loading).copy(latest = null).copy(latest = playing)

        assertEquals(playing, pending.notification)
        assertFalse(pending.cancelled)
    }

    @Test
    fun cancelledStartCanAcknowledgeAndroidBeforeStopping() {
        val pending = PendingPlaybackStart(loading).copy(latest = null)

        assertEquals(loading.copy(state = "paused"), pending.notification)
        assertFalse(pending.notification.active)
        assertTrue(pending.cancelled)
    }
}
