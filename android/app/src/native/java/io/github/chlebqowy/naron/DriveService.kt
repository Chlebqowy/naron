package io.github.chlebqowy.naron

import android.graphics.drawable.AdaptiveIconDrawable
import android.graphics.Canvas
import android.graphics.Bitmap
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.media.app.NotificationCompat.MediaStyle

/**
 * `/drive`: keeps the hands-free conversation ([HandsFree]) going with the screen off, and gives a
 * headset's buttons to it. The car has its own screens and buttons ([CarScreens]), so the media
 * session steps back there, or the car would show Naron as a music player.
 */
class DriveService : Service() {
    companion object {
        /** An app icon filling a square. It is drawn, as an adaptive icon is no picture file to decode. */
        private fun square(context: Context, resource: Int): Bitmap {
            val size = 256
            val art = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(art)
            val icon = ContextCompat.getDrawable(context, resource) ?: return art
            if (icon is AdaptiveIconDrawable) {
                // Its layers reach a quarter past the visible part on every side.
                for (layer in listOfNotNull(icon.background, icon.foreground)) {
                    layer.setBounds(-size / 4, -size / 4, size + size / 4, size + size / 4)
                    layer.draw(canvas)
                }
            } else {
                icon.setBounds(0, 0, size, size)
                icon.draw(canvas)
            }
            return art
        }

        private const val DRIVE = "io.github.chlebqowy.naron.DRIVE"
        private const val END = "io.github.chlebqowy.naron.END_DRIVE"
        private const val CHANNEL = "naron_drive"
        private const val NOTE = 4110

        /** From the visible app: only then may the microphone be used later on. */
        fun drive(context: Context) =
            ContextCompat.startForegroundService(context, Intent(context, DriveService::class.java).setAction(DRIVE))
    }

    private var session: MediaSessionCompat? = null
    private var shown = ""

    override fun onBind(intent: Intent?): IBinder? = null

    private fun press(button: Int) = HandsFree.press(this, button)

    private inner class Controls : MediaSessionCompat.Callback() {
        override fun onPlay() = press(HandsFree.TALK)
        override fun onPause() = press(HandsFree.PAUSE)
        override fun onStop() = press(HandsFree.PAUSE)
        override fun onSkipToNext() = press(HandsFree.NEXT)
        override fun onSkipToPrevious() = press(HandsFree.PREVIOUS)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == END) {
            press(HandsFree.QUIT)
            return START_NOT_STICKY
        }
        if (session == null) {
            session = MediaSessionCompat(this, "Naron").apply {
                setCallback(Controls())
                setMetadata(
                    MediaMetadataCompat.Builder()
                        .putString(MediaMetadataCompat.METADATA_KEY_TITLE, "Drive mode")
                        .putBitmap(MediaMetadataCompat.METADATA_KEY_ART, square(this@DriveService, applicationInfo.icon))
                        .build(),
                )
            }
        }
        HandsFree.drive = this
        val playback = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else 0
        val both = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) playback or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        // Without the microphone permission Android refuses that type; replies are still read.
        if (runCatching { ServiceCompat.startForeground(this, NOTE, note(), both) }.isFailure) {
            runCatching { ServiceCompat.startForeground(this, NOTE, note(), playback) }
        }
        update()
        press(HandsFree.DRIVE)
        return START_NOT_STICKY
    }

    /** What is going on, for the notification and the headset's button. */
    fun update() {
        val session = session ?: return
        val talking = HandsFree.view?.optBoolean("talking") == true
        session.setPlaybackState(
            PlaybackStateCompat.Builder()
                .setState(if (talking) PlaybackStateCompat.STATE_PLAYING else PlaybackStateCompat.STATE_PAUSED, PlaybackStateCompat.PLAYBACK_POSITION_UNKNOWN, 0f)
                .setActions(
                    PlaybackStateCompat.ACTION_PLAY or PlaybackStateCompat.ACTION_PAUSE or PlaybackStateCompat.ACTION_PLAY_PAUSE or
                        PlaybackStateCompat.ACTION_STOP or PlaybackStateCompat.ACTION_SKIP_TO_NEXT or PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS,
                )
                .build(),
        )
        session.isActive = HandsFree.car == null
        val status = status()
        if (status != shown) {
            shown = status
            getSystemService(NotificationManager::class.java).notify(NOTE, note())
        }
    }

    private fun status() = HandsFree.view?.optString("status").orEmpty().ifEmpty { "Starting…" }

    private fun note(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Drive mode", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, NOTE, Intent(this, EguiActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val end = PendingIntent.getService(this, NOTE, Intent(this, DriveService::class.java).setAction(END), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle("Drive mode")
            .setContentText(status())
            .setContentIntent(open)
            .setStyle(MediaStyle().setMediaSession(session?.sessionToken).setShowActionsInCompactView(0))
            .addAction(R.drawable.ic_end, "End", end)
            .setOngoing(true)
            .build()
    }

    /** The conversation is over. */
    fun end() {
        HandsFree.drive = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        if (HandsFree.drive === this) {
            HandsFree.drive = null
            if (HandsFree.car == null) press(HandsFree.QUIT)
        }
        session?.release()
        super.onDestroy()
    }
}
