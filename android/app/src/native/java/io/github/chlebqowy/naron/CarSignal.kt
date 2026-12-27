package io.github.chlebqowy.naron

import kotlin.math.*

/** A single periodic signal. Time is monotonic milliseconds, coordinates are fractions. */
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

    fun offset(x: Double, phase: Double, drift: Double, power: Double): Double {
        val delta = x - phase
        val distance = delta - round(delta)
        val base = sin(2 * PI * (5 * x - drift)) * (0.105 + 0.025 * cos(2 * PI * (2 * x + drift)))
        // The small oscillations taper under the travelling crest, keeping its tip smooth.
        val u = distance / 0.046
        val peak = exp(-0.5 * u * u)
        return base * (1 - peak) * (1 + 1.15 * power) - peak * (0.56 + 0.35 * power)
    }
}
