package io.github.chlebqowy.naron

import kotlin.math.*

/** Microphone envelope with fast attack and slower decay. Time is monotonic milliseconds. */
internal class CarSignal {
    private var last = -1L
    private var volume = 0f

    fun push(now: Long, sample: Float) {
        val target = ((sample - 0.12f) / 0.88f).coerceIn(0f, 1f)
        val before = level(now)
        val dt = if (last < 0) 40f else (now - last).coerceIn(0L, 100L).toFloat()
        val tau = if (target > before) 85f else 230f
        volume = before + (target - before) * (1f - exp(-dt / tau))
        last = now
    }

    fun level(now: Long): Float = volume * exp(-(now - last - 110L).coerceAtLeast(0L) / 240f)
}
