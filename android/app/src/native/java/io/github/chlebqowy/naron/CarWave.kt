package io.github.chlebqowy.naron

import android.animation.ValueAnimator
import android.graphics.Paint
import android.graphics.Path
import android.os.SystemClock
import kotlin.math.*

// Canvas port of android-egui/src/voice/wave.rs. All callbacks run on the main thread.
object CarWave {
    private val levels = ArrayDeque<Pair<Long, Float>>()
    private val path = Path()
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    fun motion() = ValueAnimator.areAnimatorsEnabled()

    fun push(level: Float) {
        val now = SystemClock.uptimeMillis()
        while (levels.isNotEmpty() && now - levels.first().first > 600) levels.removeFirst()
        levels.addLast(now to level)
    }

    fun paint(pen: CarPen, look: Look, width: Float, y: Float, room: Float, status: String) {
        val now = SystemClock.uptimeMillis()
        val speaking = status.startsWith("Speaking")
        val moving = motion() && (speaking || status.startsWith("Listening"))
        val t = if (moving) now / 1000.0 else 0.0
        fun level(delay: Long): Float {
            if (!moving) return 0.28f
            val at = (now - delay) / 1000.0
            if (speaking) return (0.45 + 0.3*sin(at*7.3) + 0.2*sin(at*12.7 + 1)).toFloat()
            val sample = levels.lastOrNull { it.first <= now - delay } ?: return 0f
            return sample.second * (1f - (now - delay - sample.first)/300f).coerceIn(0f, 1f)
        }
        val centre = width / 2
        val power = level(40)
        val steps = (width / 6).toInt().coerceIn(16, 140)
        val amplitude = FloatArray(steps + 1) {
            val far = abs(2f * it / steps - 1)
            val energy = max(0.55f * power, level(40 + (420 * far).toLong()))
            room * (1 - far*far).pow(1.1f) * (0.07f + 0.90f * energy)
        }
        pen.halo(centre, y, room, Ink.fade(look.second, 0.16f + power*0.34f))
        intArrayOf(look.first, look.second, look.ink).forEachIndexed { k, colour ->
            for (thread in 0..6) {
                val h = 1f - thread / 3f
                path.reset()
                for (i in 0..steps) {
                    val x = width * i / steps
                    val dx = x - centre
                    val fold = sin(hypot(dx, 18f)/(30 + 11*k) - t*(3.4 - 0.7*k) + k*2.1)
                    val twist = cos(dx/(64 + 17*k) + t*(0.7 + 0.23*k) + k*1.9 + h*0.55)
                    val py = y + amplitude[i]*(0.52*fold + 0.48*h*twist).toFloat()
                    if (i == 0) path.moveTo(x, py) else path.lineTo(x, py)
                }
                stroke.color = Ink.fade(colour, (0.34f + power*0.5f)*(1 - abs(h)*0.45f))
                stroke.strokeWidth = 0.9f + 0.7f * power
                pen.canvas.drawPath(path, stroke)
            }
        }
        pen.halo(centre, y, 14f + power*12, look.ink)
        pen.dot(centre, y, 3f + power*3, Ink.WHITE)
    }
}
