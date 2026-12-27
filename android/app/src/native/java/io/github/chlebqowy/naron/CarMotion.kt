package io.github.chlebqowy.naron

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.os.SystemClock

/** Motion in logical screen units. A new selection interrupts the previous transition. */
class CarMotion {
    private var start = 0L
    private var hit = 0L
    private var button: RectF? = null
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    var panel: CarList? = null
        private set
    var closing = false
        private set
    var x = 0f
        private set
    var y = 0f
        private set
    var alpha = 255
        private set

    fun show(next: CarList?) {
        closing = next == null
        if (!closing) panel = next
        start = SystemClock.uptimeMillis()
    }

    fun flash(box: RectF) {
        button = box
        hit = SystemClock.uptimeMillis()
    }

    fun advance(width: Float): Boolean {
        val elapsed = SystemClock.uptimeMillis() - start
        val t = if (CarWave.motion()) (elapsed / 170f).coerceIn(0f, 1f) else 1f
        if (closing && t == 1f) panel = null
        val away = if (closing) t*t*t else (1-t)*(1-t)*(1-t)
        val side = panel == CarList.SESSIONS
        x = if (side) -minOf(width - 40, 350f)*away else 0f
        y = if (side) 0f else 18f*away
        alpha = (255*(1-away)).toInt()
        return panel != null && t < 1f
    }

    fun feedback(canvas: Canvas): Boolean {
        val box = button ?: return false
        val t = (SystemClock.uptimeMillis() - hit) / 140f
        if (t >= 1 || !CarWave.motion()) {
            button = null
            return false
        }
        paint.color = Ink.fade(Ink.WHITE, 0.21f*(1-t))
        canvas.drawRoundRect(box, 16f, 16f, paint)
        return true
    }
}
