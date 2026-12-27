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

    fun push(level: Float) = signal.push(SystemClock.uptimeMillis(), level)

    fun thinking(pen: CarPen, width: Float, height: Float) {
        draw(pen, Ink.WHITE, width, height * 0.71f, height * 0.65f, thinking = true)
    }

    fun paint(pen: CarPen, look: Look, width: Float, y: Float, room: Float, status: String) {
        val listening = status == "Listening…"
        val speaking = status == "Speaking…"
        draw(pen, if (listening) Ink.SUCCESS else look.ink, width, y + room * 0.24f, room,
            listening = listening, speaking = speaking)
    }

    private fun draw(pen: CarPen, colour: Int, width: Float, y: Float, room: Float,
                     thinking: Boolean = false, listening: Boolean = false, speaking: Boolean = false) {
        if (width <= 0 || room <= 0) return
        val now = SystemClock.uptimeMillis()
        val moving = motion() && (thinking || listening || speaking)
        val phase = if (moving) (now % 2500L) / 2500.0 else 0.5
        val drift = if (moving) (now % 4800L) / 4800.0 else 0.0
        val power = when {
            !moving -> 0.0
            listening -> signal.level(now).toDouble()
            // Android TTS does not supply amplitude samples.
            speaking -> 0.48 + 0.21 * sin(now * 0.005) + 0.09 * sin(now * 0.009)
            else -> 0.0
        }
        val span = width * 0.86f
        val left = (width - span) / 2
        val steps = (span / 2).toInt().coerceIn(128, 512)
        path.reset()
        for (i in 0..steps) {
            val x = i.toDouble() / steps
            val px = left + span * x.toFloat()
            val py = y + room * signal.offset(x, phase, drift, power).toFloat()
            if (i == 0) path.moveTo(px, py) else path.lineTo(px, py)
        }
        stroke.strokeWidth = (room * 0.042f).coerceIn(3f, 7f)
        stroke.color = colour
        if (Ink.night) stroke.clearShadowLayer()
        else stroke.setShadowLayer(9f, 0f, 0f, Ink.fade(colour, 0.42f))
        pen.canvas.drawPath(path, stroke)
    }
}
