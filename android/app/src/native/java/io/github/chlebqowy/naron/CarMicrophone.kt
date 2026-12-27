package io.github.chlebqowy.naron

import android.annotation.SuppressLint
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import androidx.car.app.CarContext
import androidx.car.app.media.CarAudioRecord
import java.io.IOException
import kotlin.concurrent.thread
import kotlin.math.sqrt

/** The car's microphone as a sound source for the phone's speech recogniser (Android 13+). */
object CarMicrophone {
    val usable = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU

    /** Loudness (of 32767) that may be speech at all, and how far it must be above the background. */
    private const val QUIET = 250.0
    private const val ABOVE = 2.5
    /** Silence that ends a message, the wait for its first word, and the longest message. */
    private const val PAUSE = 1050L
    private const val WAIT = 9000L
    private const val LONGEST = 60_000L

    class Sound(val fd: ParcelFileDescriptor, private val end: () -> Unit) {
        fun close() = end()
    }

    /**
     * Opens the microphone until [Sound.close], or until the speaker is done: the end of the sound
     * ends the recognition too, for recognisers that don't notice silence in a given sound.
     */
    @SuppressLint("MissingPermission") // [HandsFree.hear] checks it
    fun open(car: CarContext): Sound {
        val record = CarAudioRecord.create(car)
        val (read, write) = ParcelFileDescriptor.createPipe()
        record.startRecording()
        var open = true
        thread(name = "naron-car-microphone") {
            val chunk = ByteArray(CarAudioRecord.AUDIO_CONTENT_BUFFER_SIZE)
            val start = SystemClock.elapsedRealtime()
            var spoke = 0L
            var background = Double.MAX_VALUE
            try {
                ParcelFileDescriptor.AutoCloseOutputStream(write).use { out ->
                    while (open) {
                        val count = record.read(chunk, 0, chunk.size)
                        if (count < 0) break
                        if (count == 0) continue
                        out.write(chunk, 0, count)
                        val now = SystemClock.elapsedRealtime()
                        val loud = loudness(chunk, count)
                        background = minOf(background * 1.01, maxOf(loud, 1.0))
                        if (loud > QUIET && loud > background * ABOVE) spoke = now
                        val quiet = if (spoke == 0L) now - start > WAIT else now - spoke > PAUSE
                        if (quiet || now - start > LONGEST) break
                    }
                }
            } catch (_: IOException) {
                // The recogniser has closed its end: it heard enough.
            } finally {
                runCatching { record.stopRecording() }
            }
        }
        return Sound(read) { open = false }
    }

    private fun loudness(pcm: ByteArray, count: Int): Double {
        var sum = 0.0
        for (i in 0 until count - 1 step 2) {
            val sample = (pcm[i].toInt() and 0xff) or (pcm[i + 1].toInt() shl 8)
            sum += sample.toDouble() * sample
        }
        return sqrt(sum / maxOf(count / 2, 1))
    }
}
