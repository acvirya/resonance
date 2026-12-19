package com.virya.tauri_app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import androidx.core.content.ContextCompat

class PlaybackControlsService : Service() {
    private lateinit var session: MediaSession
    private lateinit var notifications: NotificationManager
    private var foreground = false
    private var snapshot: MediaSnapshot? = null
    private val handler = Handler(Looper.getMainLooper())
    private val pauseTimeout = Runnable { dismissPaused() }

    override fun onCreate() {
        super.onCreate()
        notifications = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            notifications.createNotificationChannel(
                NotificationChannel(CHANNEL, "Playback controls", NotificationManager.IMPORTANCE_LOW),
            )
        }
        session = MediaSession(this, "Resonance").apply {
            setSessionActivity(openPlayer())
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = AndroidPlaybackControls.control("play")
                override fun onPause() = AndroidPlaybackControls.control("pause")
                override fun onSkipToNext() = AndroidPlaybackControls.control("next")
                override fun onSkipToPrevious() = AndroidPlaybackControls.control("previous")
                override fun onSeekTo(pos: Long) = AndroidPlaybackControls.control("seek", pos)
                override fun onStop() = AndroidPlaybackControls.control("pause")
                override fun onCustomAction(action: String, extras: Bundle?) {
                    if (action == DISMISS) dismissPaused()
                }
            })
            isActive = true
        }
        running = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action
        if (action == START) {
            val launch = pending
            pending = null
            if (launch == null) {
                stopSelf()
            } else {
                // A clear can arrive before Android delivers START. Complete the foreground start before stopping.
                update(launch.notification, starting = true)
                if (launch.cancelled) stopSelf()
            }
        } else if (action == DISMISS) {
            dismissPaused()
        } else if (snapshot != null && action in listOf("play", "pause", "previous", "next")) {
            AndroidPlaybackControls.control(action!!)
        } else if (snapshot == null) {
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun update(state: MediaSnapshot, starting: Boolean = false) {
        val old = snapshot
        snapshot = state
        val changed = old == null || old.title != state.title || old.artist != state.artist
        if (changed || old?.duration != state.duration) {
            session.setMetadata(
                MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, state.title)
                    .putString(MediaMetadata.METADATA_KEY_ARTIST, state.artist)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, state.duration)
                    .build(),
            )
        }
        val playbackState = when (state.state) {
            "playing" -> PlaybackState.STATE_PLAYING
            "buffering" -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_PAUSED
        }
        val actions = PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SKIP_TO_NEXT
        val controls = PlaybackState.Builder()
            .setActions(if (state.duration > 0) actions or PlaybackState.ACTION_SEEK_TO else actions)
            .setState(playbackState, state.position, if (state.state == "playing") 1f else 0f,
                SystemClock.elapsedRealtime())
        if (!state.active) controls.addCustomAction(DISMISS, DISMISS_LABEL, DISMISS_ICON)
        session.setPlaybackState(controls.build())
        if ((state.active || starting) && !foreground) {
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(NOTIFICATION, notification(state), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
                } else {
                    startForeground(NOTIFICATION, notification(state))
                }
                foreground = true
            } catch (error: RuntimeException) {
                AndroidPlaybackControls.reportError(error.message ?: "Android could not show playback controls")
                stopSelf()
                return
            }
        } else if (changed || old?.state != state.state) {
            notifications.notify(NOTIFICATION, notification(state))
        }
        // Keep the existing foreground session resumable while Android blocks background starts.
        if (state.active && old?.active == false) {
            handler.removeCallbacks(pauseTimeout)
        } else if (!state.active && old?.active != false) {
            handler.postDelayed(pauseTimeout, PAUSE_TIMEOUT_MS)
        }
    }

    private fun dismissPaused() {
        if (snapshot?.active != true) stopSelf()
    }

    @Suppress("DEPRECATION")
    private fun notification(state: MediaSnapshot): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O)
            Notification.Builder(this, CHANNEL) else Notification.Builder(this)
        builder
            .setSmallIcon(R.drawable.ic_playback_notification)
            .setContentTitle(state.title)
            .setContentText(state.artist)
            .setContentIntent(openPlayer())
            .setDeleteIntent(action(DISMISS, 5))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOnlyAlertOnce(true)
            .setOngoing(state.active)
            .addAction(button(android.R.drawable.ic_media_previous, "Previous", "previous", 1))
            .addAction(if (state.active) button(android.R.drawable.ic_media_pause, "Pause", "pause", 2)
                else button(android.R.drawable.ic_media_play, "Play", "play", 3))
            .addAction(button(android.R.drawable.ic_media_next, "Next", "next", 4))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
        if (!state.active) builder.addAction(button(DISMISS_ICON, DISMISS_LABEL, DISMISS, 5))
        return builder.build()
    }

    private fun button(icon: Int, title: String, control: String, request: Int): Notification.Action =
        Notification.Action.Builder(android.graphics.drawable.Icon.createWithResource(this, icon),
            title, action(control, request)).build()

    private fun action(control: String, request: Int): PendingIntent =
        PendingIntent.getService(this, request, Intent(this, PlaybackControlsService::class.java).setAction(control),
            PendingIntent.FLAG_IMMUTABLE)

    private fun openPlayer(): PendingIntent =
        PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).setAction(Intent.ACTION_MAIN),
            PendingIntent.FLAG_IMMUTABLE)

    override fun onTaskRemoved(rootIntent: Intent?) {
        stopSelf()
    }

    override fun onDestroy() {
        if (running === this) running = null
        handler.removeCallbacks(pauseTimeout)
        session.release()
        notifications.cancel(NOTIFICATION)
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val CHANNEL = "resonance.playback"
        private const val NOTIFICATION = 1207
        private const val START = "start-playback-controls"
        private const val DISMISS = "dismiss-playback-controls"
        private const val DISMISS_LABEL = "Dismiss playback controls"
        private const val DISMISS_ICON = android.R.drawable.ic_menu_close_clear_cancel
        private const val PAUSE_TIMEOUT_MS = 10 * 60 * 1000L
        private var running: PlaybackControlsService? = null
        private var pending: PendingPlaybackStart? = null

        internal fun publish(context: Context, state: MediaSnapshot?) {
            val launch = pending
            val service = running
            if (launch != null) {
                pending = launch.copy(latest = state)
            } else if (state == null) {
                service?.stopSelf()
            } else if (service != null) {
                service.update(state)
            } else if (state.active) {
                pending = PendingPlaybackStart(state)
                try {
                    ContextCompat.startForegroundService(
                        context, Intent(context, PlaybackControlsService::class.java).setAction(START),
                    )
                } catch (error: RuntimeException) {
                    pending = null
                    AndroidPlaybackControls.reportError(error.message ?: "Android could not start playback controls")
                }
            }
        }
    }
}

internal data class PendingPlaybackStart(
    private val initial: MediaSnapshot,
    val latest: MediaSnapshot? = initial,
) {
    // The start still needs a foreground notification if the track was cleared before START arrived.
    val notification: MediaSnapshot get() = latest ?: initial.copy(state = "paused")
    val cancelled: Boolean get() = latest == null
}
