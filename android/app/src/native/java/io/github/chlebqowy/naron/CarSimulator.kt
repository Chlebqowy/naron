package io.github.chlebqowy.naron

import android.content.Context
import android.content.pm.ApplicationInfo
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import java.io.File

/** The desktop launcher atomically delivers 16 kHz PCM to the debug app's private cache. */
internal class CarSimulator(context: Context, private val talk: () -> Unit) {
    private val dir = context.cacheDir
    private val input = File(dir, "car-mic.pcm")
    private val main = Handler(Looper.getMainLooper())
    private var watching = false
    @Suppress("DEPRECATION")
    private val observer = object : FileObserver(dir.path, MOVED_TO) {
        override fun onEvent(event: Int, path: String?) {
            if (path == input.name) main.post {
                if (watching && input.length() in 2L..1_920_000L) talk()
            }
        }
    }

    fun start(context: Context) {
        if (!CarMicrophone.usable || context.packageName != "io.github.chlebqowy.naron.test" ||
            context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE == 0) return
        input.delete()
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
