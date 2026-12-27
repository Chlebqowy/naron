package io.github.chlebqowy.naron

import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import java.io.File

/** The desktop launcher atomically delivers 16 kHz PCM to the debug app's private cache. */
internal class CarSimulator(context: Context, private val talk: (String?) -> Unit) {
    private val dir = context.cacheDir
    private val input = File(dir, "car-mic.pcm")
    private val words = File(dir, "car-mic.txt")
    private val lease = File(dir, "car-simulator")
    val idle: Boolean get() = watching && !input.exists() && lease.exists() &&
        System.currentTimeMillis() - lease.lastModified() in 0..30000
    private val main = Handler(Looper.getMainLooper())
    private var watching = false
    @Suppress("DEPRECATION")
    private val observer = object : FileObserver(dir.path, MOVED_TO) {
        override fun onEvent(event: Int, path: String?) {
            if (path == input.name || path == words.name) main.post {
                if (!watching) return@post
                if (path == words.name && words.length() in 1L..16384L) {
                    val text = runCatching { words.readText() }.getOrNull()
                    words.delete()
                    if (!text.isNullOrBlank()) talk(text)
                } else if (input.length() in 2L..1_920_000L) talk(null)
            }
        }
    }

    fun start(context: Context) {
        if (!CarMicrophone.usable || context.packageName != "io.github.chlebqowy.naron.test" ||
            context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
        input.delete()
        words.delete()
        watching = true
        observer.startWatching()
    }

    fun stop() {
        if (!watching) return
        watching = false
        observer.stopWatching()
        input.delete()
    }

    fun take(): CarMicrophone.Sound? {
        if (!watching || !input.isFile || input.length() !in 2L..1_920_000L) return null
        val fd = ParcelFileDescriptor.open(input, ParcelFileDescriptor.MODE_READ_ONLY)
        input.delete()
        return CarMicrophone.Sound(fd) {}
    }
}
