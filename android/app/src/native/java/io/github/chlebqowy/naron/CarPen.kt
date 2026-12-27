package io.github.chlebqowy.naron

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.BlurMaskFilter
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import androidx.core.graphics.PathParser
import kotlin.math.cos
import kotlin.math.sin

/** `agent_ramp` and the dark backgrounds of `android-egui/src/theme.rs`, and the agent's pictures. */
class Look(
    val id: String,
    val name: String,
    val short: String,
    val sky: Int,
    val planet: Int,
    val panel: Int,
    val side: Int,
    val icon: CarIcons,
    ramp: List<Long>,
    ground: List<Long>,
) {
    /** `--agent-1..3`, the text colour on dark, `--fill-1..2` under white, `--bg-1` and `--bg-3`. */
    val first = ramp[0].toInt()
    val second = ramp[1].toInt()
    val third = ramp[2].toInt()
    val ink = ramp[3].toInt()
    val fill = intArrayOf(ramp[4].toInt(), ramp[5].toInt())
    val ground = intArrayOf(ground[0].toInt(), ground[1].toInt())

    companion object {
        val all = listOf(
            Look("agy", "Antigravity", "agy", R.drawable.car_sky_agy, R.drawable.car_planet_agy, R.drawable.car_panel_agy, R.drawable.car_side_agy, CarIcons.ORBIT, listOf(0xff36bdd8, 0xff2887ed, 0xff6b5cff, 0xff7fd6ee, 0xff17739f, 0xff1f5fcc), listOf(0xff0c1a3e, 0xff221358)),
            Look("claude", "Claude Code", "Claude", R.drawable.car_sky_claude, R.drawable.car_planet_claude, R.drawable.car_panel_claude, R.drawable.car_side_claude, CarIcons.SPARK, listOf(0xfff0a35e, 0xffed7665, 0xffd179ca, 0xfff6a98f, 0xffad5326, 0xffb63d4e), listOf(0xff2c0f33, 0xff1d1346)),
            Look("codex", "Codex", "Codex", R.drawable.car_sky_codex, R.drawable.car_planet_codex, R.drawable.car_panel_codex, R.drawable.car_side_codex, CarIcons.CODEX, listOf(0xffc084fc, 0xffd946ef, 0xfff43f5e, 0xffe879f9, 0xff7e22ce, 0xffa21caf), listOf(0xff261044, 0xff1b1036)),
            Look("kimi", "Kimi Code", "Kimi", R.drawable.car_sky_kimi, R.drawable.car_planet_kimi, R.drawable.car_panel_kimi, R.drawable.car_side_kimi, CarIcons.SPARK, listOf(0xfffde047, 0xffeab308, 0xfff97316, 0xfffef3c7, 0xffa16207, 0xffca8a04), listOf(0xff292005, 0xff3b1f0a)),
            Look("local", "Local LLM", "Local", R.drawable.car_sky_local, R.drawable.car_planet_local, R.drawable.car_panel_local, R.drawable.car_side_local, CarIcons.CPU, listOf(0xff5eead4, 0xff10b981, 0xff0ea5e9, 0xff6ee7b7, 0xff0f766e, 0xff0d8a61), listOf(0xff062c2a, 0xff10204a)),
        )

        fun of(agent: String) = all.find { it.id == agent } ?: all[0]
    }
}

/** The app's icons (`android-egui/assets/icons`), as strokes and [solid] parts of a 24-unit square. */
enum class CarIcons(private val lines: String, private val solid: String = "") {
    MENU("M4 7H20M4 12H20M4 17H20"),
    CLOSE("M6 6L18 18M18 6L6 18"),
    STOP("", "M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z"),
    PLUS("M12 5V19M5 12H19"),
    FOLDER("M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"),
    SHIELD("M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"),
    ORBIT(
        "M8.8 12a3.2 3.2 0 1 0 6.4 0a3.2 3.2 0 1 0-6.4 0M3.612 16.46a9.5 4-28 1 0 16.776-8.92a9.5 4-28 1 0-16.776 8.92",
        "M18.4 7.4a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0-2.4 0",
    ),
    SPARK("M12 3.5c.6 4.3 2.2 5.9 6.5 6.5-4.3.6-5.9 2.2-6.5 6.5-.6-4.3-2.2-5.9-6.5-6.5 4.3-.6 5.9-2.2 6.5-6.5zM18.5 15.5c.3 1.6.9 2.2 2.5 2.5-1.6.3-2.2.9-2.5 2.5-.3-1.6-.9-2.2-2.5-2.5 1.6-.3 2.2-.9 2.5-2.5z"),
    CODEX("M12 2.5L20.5 7.25V16.75L12 21.5L3.5 16.75V7.25zM9.5 9.5L7 12L9.5 14.5M14.5 9.5L17 12L14.5 14.5"),
    CPU(
        "M8.5 6h7a2.5 2.5 0 0 1 2.5 2.5v7a2.5 2.5 0 0 1-2.5 2.5h-7a2.5 2.5 0 0 1-2.5-2.5v-7a2.5 2.5 0 0 1 2.5-2.5zM9 2.5v3.5M15 2.5v3.5M9 18v3.5M15 18v3.5M2.5 9h3.5M2.5 15h3.5M18 9h3.5M18 15h3.5",
        "M9.5 9.5h5v5h-5z",
    ),
    MIC("M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"),
    SPEAKER("M4 9.5v5h3.5L12 18.5v-13L7.5 9.5zM15.5 9a4.2 4.2 0 0 1 0 6M18 6.5a7.8 7.8 0 0 1 0 11"),
    DOWN("M6 9L12 15L18 9"),
    CHECK("M20 6L9 17L4 12"),
    BOLT("M13 3L5 13.5h6L10 21l8-10.5h-6z"),
    TERMINAL("M4 17L10 11L4 5M12 19H20"),
    SEARCH("M4.5 11a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0M20 20l-4.2-4.2"),
    UP("M6 15L12 9L18 15"),
    ;

    val strokes: Path by lazy { PathParser.createPathFromPathData(lines) }
    val fills: Path by lazy { PathParser.createPathFromPathData(solid) }
}

/** The colours of the dark theme (`android-egui/src/theme.rs`). */
object Ink {
    // All car pages paint on the main thread with the projecting host's night mode.
    var night = false
    val TEXT get() = if (night) 0xfff1f4fc.toInt() else 0xffe6ebff.toInt()
    val SECONDARY get() = if (night) 0xffc2c8dc.toInt() else 0xffbcc4e4.toInt()
    val MUTED get() = if (night) 0xff8d94ad.toInt() else 0xff9099c0.toInt()
    val SURFACE get() = if (night) 0x0bffffff.toInt() else 0x0e96a5ff
    val RAISED get() = if (night) 0xff0e0e14.toInt() else 0x1a96a5ff
    val BORDER get() = if (night) 0x24ffffff.toInt() else 0x2496a5ff
    const val SUCCESS = 0xff5ad08a.toInt()
    const val WARNING = 0xfff0b54a.toInt()
    const val DANGER = 0xffef7b6b.toInt()
    const val WHITE = 0xffffffff.toInt()

    /** `user_grad` */
    val USER = intArrayOf(0xff3b36d9.toInt(), 0xff5a3fd0.toInt(), 0xff7d3fbf.toInt())

    fun fade(color: Int, alpha: Float) = (color and 0xffffff) or ((alpha * 255).toInt() shl 24)
}

/** The app's fonts and pictures, kept between drawings. */
class CarKit(private val context: Context) {
    private fun font(name: String) = Typeface.createFromAsset(context.assets, "fonts/$name.ttf")

    val sans = font("Inter-Regular")
    val semi = font("Inter-SemiBold")
    val display = font("SpaceGrotesk-Bold")
    val mono = font("JetBrainsMono-Regular")
    private val pictures = HashMap<Int, Bitmap>()

    fun picture(resource: Int): Bitmap = pictures.getOrPut(resource) { BitmapFactory.decodeResource(context.resources, resource) }
}

/** Draws in the app's units (its points): the shapes of `android-egui/src/fx.rs` on a canvas. */
class CarPen(val canvas: Canvas, private val kit: CarKit) {
    private fun paint() = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)

    /** A CSS `linear-gradient` at [degrees] over [box]. */
    fun gradient(box: RectF, colors: IntArray, stops: FloatArray? = null, degrees: Double = 120.0): Shader {
        val angle = Math.toRadians(degrees)
        val dx = sin(angle).toFloat()
        val dy = -cos(angle).toFloat()
        val half = (Math.abs(box.width() * dx) + Math.abs(box.height() * dy)) / 2
        val (x, y) = box.centerX() to box.centerY()
        return LinearGradient(x - dx * half, y - dy * half, x + dx * half, y + dy * half, colors, stops, Shader.TileMode.CLAMP)
    }

    /** The middle of a picture, filling [to]. */
    fun cover(resource: Int, to: RectF) {
        val from = kit.picture(resource)
        val scale = minOf(from.width / to.width(), from.height / to.height())
        val w = to.width() * scale / 2
        val h = to.height() * scale / 2
        val part = Rect((from.width / 2f - w).toInt(), (from.height / 2f - h).toInt(), (from.width / 2f + w).toInt(), (from.height / 2f + h).toInt())
        canvas.drawBitmap(from, part, to, paint())
    }

    fun fill(box: RectF, round: Float, color: Int) = canvas.drawRoundRect(box, round, round, paint().apply { this.color = color })

    fun fill(box: RectF, round: Float, shader: Shader) = canvas.drawRoundRect(box, round, round, paint().apply { this.shader = shader })

    /** A panel's glass ([resource], rendered by the app) stretched over [box]. */
    fun glass(resource: Int, box: RectF, round: Float) {
        if (Ink.night) return fill(box, round, 0xff050508.toInt())
        val from = kit.picture(resource)
        val place = Matrix().apply { setRectToRect(RectF(0f, 0f, from.width.toFloat(), from.height.toFloat()), box, Matrix.ScaleToFit.FILL) }
        fill(box, round, BitmapShader(from, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply { setLocalMatrix(place) })
    }

    /** `inset 0 1px 0`: light along the inner top edge. */
    fun highlight(box: RectF, round: Float, strength: Float = 0.14f) {
        if (Ink.night) return
        val inside = RectF(box).apply { inset(1.5f, 1.5f) }
        val fade = LinearGradient(0f, inside.top, 0f, inside.top + minOf(round, box.height() / 2), Ink.fade(Ink.WHITE, strength), 0xffffff, Shader.TileMode.CLAMP)
        ring(inside, maxOf(round - 1.5f, 0f), 1f, shader = fade)
    }

    fun ring(box: RectF, round: Float, width: Float, color: Int = Ink.WHITE, shader: Shader? = null) {
        val inside = RectF(box).apply { inset(width / 2, width / 2) }
        canvas.drawRoundRect(inside, round - width / 2, round - width / 2, paint().apply {
            style = Paint.Style.STROKE
            strokeWidth = width
            this.color = color
            this.shader = shader
        })
    }

    /** A soft light or shadow round [box]. */
    fun glow(box: RectF, round: Float, blur: Float, color: Int, down: Float = 0f) {
        if (Ink.night) return
        canvas.drawRoundRect(RectF(box).apply { offset(0f, down) }, round, round, paint().apply {
            this.color = color
            maskFilter = BlurMaskFilter(blur, BlurMaskFilter.Blur.NORMAL)
        })
    }

    /** `border-radius` with one corner of its own: bottom right, clockwise as in CSS. */
    fun bubble(box: RectF, shader: Shader) {
        val path = Path().apply { addRoundRect(box, floatArrayOf(18f, 18f, 18f, 18f, 6f, 6f, 18f, 18f), Path.Direction.CW) }
        canvas.drawPath(path, paint().apply { this.shader = shader })
    }

    fun halo(x: Float, y: Float, radius: Float, color: Int) {
        if (Ink.night) return
        canvas.drawCircle(x, y, radius, paint().apply {
            shader = RadialGradient(x, y, radius, color, color and 0xffffff, Shader.TileMode.CLAMP)
        })
    }

    fun dot(x: Float, y: Float, radius: Float, color: Int) = canvas.drawCircle(x, y, radius, paint().apply { this.color = color })

    fun icon(icon: CarIcons, x: Float, y: Float, size: Float, color: Int) {
        canvas.save()
        canvas.translate(x - size / 2, y - size / 2)
        canvas.scale(size / 24, size / 24)
        val paint = paint().apply { this.color = color }
        canvas.drawPath(icon.fills, paint)
        canvas.drawPath(icon.strokes, paint.apply {
            style = Paint.Style.STROKE
            strokeWidth = 1.75f
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        })
        canvas.restore()
    }

    private fun type(font: Typeface, size: Float, color: Int) = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        typeface = font
        textSize = size
        this.color = color
    }

    fun width(words: String, font: Typeface, size: Float) = type(font, size, 0).measureText(words)

    /** One line, cut to [most], centred on [y] by its capitals; returns its width. */
    fun line(words: String, x: Float, y: Float, font: Typeface, size: Float, color: Int, most: Float = Float.MAX_VALUE, shader: ((RectF) -> Shader)? = null): Float {
        val type = type(font, size, color)
        val shown = if (type.measureText(words) <= most) words else TextUtils.ellipsize(words, type, maxOf(most, 0f), TextUtils.TruncateAt.END).toString()
        val width = type.measureText(shown)
        shader?.let { type.shader = it(RectF(x, y - size / 2, x + width, y + size / 2)) }
        canvas.drawText(shown, x, y + size * 0.36f, type)
        return width
    }

    /** Wrapped text of at most [lines] lines, to be drawn with [draw]. */
    fun text(words: String, font: Typeface, size: Float, color: Int, width: Float, lines: Int, spacing: Float = 1.24f): StaticLayout =
        // Laid out ten times larger: a layout only knows whole pixels.
        StaticLayout.Builder.obtain(words, 0, words.length, type(font, size * 10, color), maxOf((width * 10).toInt(), 10))
            .setAlignment(Layout.Alignment.ALIGN_NORMAL)
            .setMaxLines(maxOf(lines, 1))
            .setEllipsize(TextUtils.TruncateAt.END)
            .setLineSpacing(0f, spacing)
            .setIncludePad(false)
            .build()

    fun draw(text: StaticLayout, x: Float, y: Float) {
        canvas.save()
        canvas.translate(x, y)
        canvas.scale(0.1f, 0.1f)
        text.draw(canvas)
        canvas.restore()
    }

    fun <T> clipped(box: RectF, draw: () -> T): T {
        canvas.save()
        canvas.clipRect(box)
        return draw().also { canvas.restore() }
    }

    companion object {
        val StaticLayout.tall get() = height / 10f
        val StaticLayout.wide get() = (0 until lineCount).maxOf { getLineWidth(it) } / 10f
    }
}
