package io.github.chlebqowy.naron

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.AdaptiveIconDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.support.v4.media.MediaBrowserCompat
import android.support.v4.media.MediaDescriptionCompat
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.media.MediaBrowserServiceCompat
import androidx.media.app.NotificationCompat.MediaStyle

/**
 * Hands-free conversation: Naron as a media app in Android Auto, and drive mode on the phone.
 * Sound only. The car sees the name and icon, one "Talk" entry and the buttons, never a word of
 * the conversation. What is said and heard is decided in Rust (`android-egui/src/voice/car.rs`).
 *
 * Play talks, pause goes quiet, next / previous change the chat, and "play <message> on Naron"
 * sends a message through the car's assistant.
 */
class CarService : MediaBrowserServiceCompat() {
    companion object {
        init {
            System.loadLibrary("naron_egui")
        }

        private const val DRIVE = "io.github.chlebqowy.naron.DRIVE"
        private const val END = "io.github.chlebqowy.naron.END_DRIVE"
        private const val CHANNEL = "naron_drive"
        private const val NOTE = 4110
        private const val ROOT = "naron"
        private const val TALK = "talk"
        private const val REPEAT = "repeat"

        // Rust: the buttons of `Java_..._CarService_nativeButton`.
        private const val B_TALK = 0
        private const val B_PAUSE = 1
        private const val B_NEXT = 2
        private const val B_PREVIOUS = 3
        private const val B_REPEAT = 4
        private const val B_SAID = 5
        private const val B_QUIT = 6

        /** Drive mode, from the visible app: only then may the microphone be used later on. */
        fun drive(context: Context) =
            ContextCompat.startForegroundService(context, Intent(context, CarService::class.java).setAction(DRIVE))
    }

    private external fun nativeButton(button: Int, text: String, dataDir: String)

    private lateinit var session: MediaSessionCompat
    private val main = Handler(Looper.getMainLooper())
    /** Started as a foreground service (not only bound by the car). */
    private var foreground = false

    override fun onCreate() {
        super.onCreate()
        session = MediaSessionCompat(this, "Naron").apply {
            setCallback(Controls())
            setMetadata(
                MediaMetadataCompat.Builder()
                    .putString(MediaMetadataCompat.METADATA_KEY_TITLE, "Naron")
                    .putBitmap(MediaMetadataCompat.METADATA_KEY_ART, artwork())
                    .build(),
            )
        }
        showState(false)
        session.isActive = true
        sessionToken = session.sessionToken
    }

    /** The app's icon filling a square. It is drawn, as an adaptive icon is no picture file to decode. */
    private fun artwork(): Bitmap {
        val size = 512
        val art = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(art)
        val icon = applicationInfo.loadIcon(packageManager)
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

    private fun press(button: Int, text: String = "") = nativeButton(button, text, filesDir.path)

    private inner class Controls : MediaSessionCompat.Callback() {
        override fun onPlay() = talk()
        override fun onPlayFromMediaId(mediaId: String?, extras: Bundle?) = talk()
        override fun onPrepare() {}
        override fun onPause() = press(B_PAUSE)
        override fun onStop() = press(B_PAUSE)
        override fun onSkipToNext() = press(B_NEXT)
        override fun onSkipToPrevious() = press(B_PREVIOUS)
        override fun onPlayFromSearch(query: String?, extras: Bundle?) =
            if (query.isNullOrBlank()) talk() else press(B_SAID, query)

        override fun onCustomAction(action: String?, extras: Bundle?) {
            if (action == REPEAT) press(B_REPEAT)
        }
    }

    private fun talk() = press(B_TALK)

    private fun showState(active: Boolean) {
        val state = if (active) PlaybackStateCompat.STATE_PLAYING else PlaybackStateCompat.STATE_PAUSED
        session.setPlaybackState(
            PlaybackStateCompat.Builder()
                .setState(state, PlaybackStateCompat.PLAYBACK_POSITION_UNKNOWN, if (active) 1f else 0f)
                .setActions(
                    PlaybackStateCompat.ACTION_PLAY or PlaybackStateCompat.ACTION_PAUSE or PlaybackStateCompat.ACTION_PLAY_PAUSE or
                        PlaybackStateCompat.ACTION_STOP or PlaybackStateCompat.ACTION_SKIP_TO_NEXT or
                        PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS or PlaybackStateCompat.ACTION_PLAY_FROM_SEARCH or
                        PlaybackStateCompat.ACTION_PLAY_FROM_MEDIA_ID,
                )
                .addCustomAction(REPEAT, "Repeat", R.drawable.ic_repeat)
                .build(),
        )
    }

    // ---- who may talk to the agents ----

    /**
     * A controller can send messages to a coding agent, so only Naron itself, the system, and
     * the car and assistant apps that came with the phone get in.
     */
    override fun onGetRoot(clientPackageName: String, clientUid: Int, rootHints: Bundle?): BrowserRoot? {
        val known = clientUid == Process.myUid() || clientUid == Process.SYSTEM_UID ||
            (clientPackageName in setOf("com.google.android.projection.gearhead", "com.google.android.googlequicksearchbox") &&
                packageManager.getPackagesForUid(clientUid)?.contains(clientPackageName) == true &&
                runCatching { packageManager.getApplicationInfo(clientPackageName, 0).flags and ApplicationInfo.FLAG_SYSTEM != 0 }.getOrDefault(false))
        return if (known) BrowserRoot(ROOT, null) else null
    }

    override fun onLoadChildren(parentId: String, result: Result<List<MediaBrowserCompat.MediaItem>>) {
        val talk = MediaDescriptionCompat.Builder().setMediaId(TALK).setTitle("Talk").build()
        result.sendResult(if (parentId == ROOT) listOf(MediaBrowserCompat.MediaItem(talk, MediaBrowserCompat.MediaItem.FLAG_PLAYABLE)) else emptyList())
    }

    // ---- drive mode ----

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            DRIVE -> {
                val both = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                } else {
                    0
                }
                // Without the microphone permission Android refuses that type; replies are still read.
                if (runCatching { ServiceCompat.startForeground(this, NOTE, note(), both) }.isFailure) {
                    val playback = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else 0
                    runCatching { ServiceCompat.startForeground(this, NOTE, note(), playback) }
                }
                foreground = true
                talk()
            }
            END -> press(B_QUIT)
        }
        return START_NOT_STICKY
    }

    private fun note(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "Drive mode", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, NOTE, Intent(this, EguiActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val end = PendingIntent.getService(this, NOTE, Intent(this, CarService::class.java).setAction(END), PendingIntent.FLAG_IMMUTABLE)
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle("Drive mode")
            .setContentText("Talk with your agents hands-free")
            .setContentIntent(open)
            .setStyle(MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0))
            .addAction(R.drawable.ic_end, "End", end)
            .setOngoing(true)
            .build()
    }

    override fun onDestroy() {
        press(B_QUIT)
        session.release()
        super.onDestroy()
    }

    // ---- called from Rust, on the conversation's thread ----

    @Suppress("unused")
    fun say(text: String) = Voice.speak(this, text)

    @Suppress("unused")
    fun hush() = Voice.silence()

    @Suppress("unused")
    fun hear() {
        if (Voice.mayListen(this)) Voice.listen(this) else Voice.refuse("Naron may not use the microphone yet")
    }

    @Suppress("unused")
    fun stopHearing() = Voice.stopListening(false)

    @Suppress("unused")
    fun conversation(active: Boolean) {
        main.post { if (session.isActive) showState(active) }
    }

    /** The conversation's thread ended. */
    @Suppress("unused")
    fun ended() {
        main.post {
            if (foreground) {
                foreground = false
                ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            }
            stopSelf()
        }
    }

    // The parts of EguiActivity that loading the settings and the bridge need, without a window.

    @Suppress("unused")
    fun getInstance(): String = Termux.instance(this)

    @Suppress("unused")
    fun encryptSecret(plain: String): String? = KeystoreCrypto.encrypt(plain)

    @Suppress("unused")
    fun decryptSecret(value: String): String = KeystoreCrypto.decrypt(value)

    @Suppress("unused")
    fun startTermuxBridge(restart: Boolean, token: String): Boolean = Termux.startBridge(this, restart, token)
}
