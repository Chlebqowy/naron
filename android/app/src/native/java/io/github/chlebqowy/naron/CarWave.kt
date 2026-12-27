package io.github.chlebqowy.naron

import android.animation.ValueAnimator
import android.graphics.Paint
import android.graphics.Path
import android.os.SystemClock
import kotlin.math.*

object CarWave {
    private val signal = CarSignal()
    private val path = Path()
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    fun motion() = ValueAnimator.areAnimatorsEnabled()

    private val levels = ArrayDeque<Pair<Long, Float>>()

    fun push(level: Float) {
        val now = SystemClock.uptimeMillis()
        signal.push(now, level)
        while (levels.isNotEmpty() && now - levels.first().first > 800) levels.removeFirst()
        levels.addLast(now to signal.level(now))
    }

    fun paint(pen: CarPen, colour: Int, width: Float, y: Float, room: Float, status: String) {
        val thinking = status == "Thinking…"
        val speaking = status == "Speaking…"
        if (width <= 0 || room <= 0) return
        val now = SystemClock.uptimeMillis()
        val moving = motion() && (thinking || speaking || status == "Listening…")
        val t = if (!moving) 0.0 else now * (if (thinking) 0.00042 else 0.001)
        val phase = if (moving) (now % 2500L) / 2500.0 else 0.5
        fun level(delay: Long): Float {
            if (thinking || !moving) return 0.28f
            val at = now - delay
            // Android TTS does not report levels. Use a gentle cadence for the same strands.
            if (speaking) return (0.48 + 0.21 * sin(at * 0.005) + 0.09 * sin(at * 0.009)).toFloat()
            val sample = levels.lastOrNull { it.first <= at } ?: return 0f
            return sample.second * (1f - (at - sample.first)/300f).coerceIn(0f, 1f)
        }
        val centre = width / 2
        val power = level(40)
        val steps = (width / 4).toInt().coerceIn(80, 240)
        val peak = FloatArray(steps + 1)
        val amplitude = FloatArray(steps + 1) { i ->
            val far = abs(2f * i / steps - 1)
            if (thinking) {
                val d = (far - phase - round(far - phase)) / 0.11
                val taper = (1 - far * far).pow(0.6f)
                peak[i] = (exp(-0.5 * d * d) * taper).toFloat()
            }
            val energy = max(0.55f * power, level(40 + (420 * far).toLong()))
            room * (1 - far*far).pow(1.1f) * (0.07f + 0.90f * energy)
        }
        pen.halo(centre, y, room, Ink.fade(colour, 0.16f + power*0.34f))
        val half = if (thinking) 6 else 3
        for (k in 0..2) {
            for (thread in -half..half) {
                val h = thread.toFloat() / half
                // Pair opposite strands across the centre line, leaving one through the middle.
                val lift = if (thinking) 0.71f * h + 0.035f * (k - 1) else 0f
                path.reset()
                for (i in 0..steps) {
                    val x = width * i / steps
                    val dx = x - centre
                    val fold = sin(hypot(dx, 18f)/(30 + 11*k) - t*(3.4 - 0.7*k) + k*2.1)
                    val twist = cos(dx/(64 + 17*k) + t*(0.7 + 0.23*k) + k*1.9 + h*0.55)
                    val base = amplitude[i]*(0.52*fold + 0.48*h*twist).toFloat()
                    val py = y + base * (1f - peak[i]) + room * peak[i] * lift
                    if (i == 0) path.moveTo(x, py) else path.lineTo(x, py)
                }
                val alpha = if (thinking) 0.28f else 0.34f + power*0.5f
                stroke.color = Ink.fade(colour, alpha*(1 - abs(h)*0.45f))
                stroke.strokeWidth = if (thinking) 0.85f else 0.9f + 0.7f * power
                pen.canvas.drawPath(path, stroke)
            }
        }
        if (!thinking) {
            pen.halo(centre, y, 14f + power*12, colour)
            pen.dot(centre, y, 3f + power*3, Ink.WHITE)
        }
    }
}
