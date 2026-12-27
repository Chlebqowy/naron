package io.github.chlebqowy.naron

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.view.Choreographer
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import androidx.activity.OnBackPressedCallback
import androidx.car.app.AppManager
import androidx.car.app.CarContext
import androidx.car.app.Screen
import androidx.car.app.SurfaceCallback
import androidx.car.app.SurfaceContainer
import androidx.car.app.model.Action
import androidx.car.app.model.ActionStrip
import androidx.car.app.model.CarIcon
import androidx.car.app.model.Template
import androidx.car.app.navigation.model.NavigationTemplate
import androidx.core.graphics.drawable.IconCompat
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner

/**
 * Naron in the car. The only template that leaves the whole screen to the app is the one meant for
 * maps, so that is what this is: [CarPage] draws the voice screen on it and gets the taps. The
 * car itself adds one button, which the template requires, and hides it after a while: a new chat.
 */
class CarScreens(val carContext: CarContext) : SurfaceCallback, CarTaps {
    val home: Screen = object : Screen(carContext) {
        override fun onGetTemplate(): Template {
            val new = Action.Builder()
                .setIcon(CarIcon.Builder(IconCompat.createWithResource(carContext, R.drawable.ic_new_chat)).build())
                .setOnClickListener {
                    if (HandsFree.blocked.isEmpty()) press(HandsFree.NEW, HandsFree.view?.optString("agent").orEmpty().ifEmpty { "claude" })
                    show(null)
                }
                .build()
            return NavigationTemplate.Builder().setActionStrip(ActionStrip.Builder().addAction(new).build()).build()
        }
    }
    private val main = Handler(Looper.getMainLooper())
    private val kit = CarKit(carContext)
    private var container: SurfaceContainer? = null
    private var free = Rect()
    private var drawn: CarPage? = null
    private var unit = 1f
    private val clock = Choreographer.getInstance()
    private val motion = CarMotion()
    private val blend = Paint()
    private var overlay: Bitmap? = null
    private var dirty = true
    private var cachedPanel: CarList? = null
    /** What is open over the voice screen, and its page. */
    private var list: CarList? = null
    private var page = 0
    /** Drawn here first: the car may take its surface away at any moment, which would end the app in the GPU's renderer. */
    private var picture: Bitmap? = null

    private val back = object : OnBackPressedCallback(false) {
        override fun handleOnBackPressed() = show(null)
    }

    // A redraw, reconnect or replacement surface must never undo a manual pause.
    private var visible = false
    private var startPending = false
    private var ownsDrive = false

    private fun startIfReady() {
        if (!visible || !startPending || HandsFree.car !== this || container?.surface?.isValid != true) return
        if (HandsFree.drive != null) {
            startPending = false
            return
        }
        if (HandsFree.view == null || HandsFree.blocked.isNotEmpty()) return
        startPending = false
        ownsDrive = true
        press(HandsFree.DRIVE)
    }

    private fun hide() {
        visible = false
        startPending = false
        clock.removeFrameCallback(frame)
        if (ownsDrive && HandsFree.car === this && HandsFree.drive == null) press(HandsFree.PAUSE)
        ownsDrive = false
    }

    init {
        carContext.getCarService(AppManager::class.java).setSurfaceCallback(this)
        carContext.onBackPressedDispatcher.addCallback(back)
        HandsFree.car = this
        HandsFree.press(carContext, HandsFree.SHOW)
        home.lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                visible = true
                startPending = true
                startIfReady()
                update()
            }

            override fun onStop(owner: LifecycleOwner) = hide()
        })
        look.run()
    }

    /** Until Naron is set up on the phone, looks whether it is now. */
    private val look: Runnable
        get() = Runnable {
            if (HandsFree.car !== this) return@Runnable
            if (HandsFree.blocked.isNotEmpty()) {
                HandsFree.press(carContext, HandsFree.SHOW)
                update()
            }
            main.postDelayed(look, 3000)
        }

    fun close() {
        hide()
        if (HandsFree.car === this) {
            HandsFree.car = null
            if (HandsFree.drive == null) HandsFree.press(carContext, HandsFree.QUIT)
        }
    }

    // Coalesce bursts from the bridge into the next display frame.
    fun update() {
        dirty = true
        schedule()
    }

    private fun schedule() {
        clock.removeFrameCallback(frame)
        if (visible) clock.postFrameCallback(frame)
    }

    // ---- taps ----

    override fun press(button: Int, text: String) {
        if (button == HandsFree.PAUSE || button == HandsFree.TALK) startPending = false
        HandsFree.press(carContext, button, text)
    }

    override fun show(list: CarList?) {
        motion.show(list)
        this.list = list
        page = 0
        back.isEnabled = list != null
        update()
    }

    override fun older(page: Int) {
        this.page = page
        update()
    }

    override fun talk() = press(HandsFree.TALK)

    // ---- the surface ----

    override fun onSurfaceAvailable(surfaceContainer: SurfaceContainer) {
        container = surfaceContainer
        main.post(::update)
    }

    override fun onVisibleAreaChanged(visibleArea: Rect) {
        free = Rect(visibleArea)
        main.post(::update)
    }

    override fun onSurfaceDestroyed(surfaceContainer: SurfaceContainer) {
        container = null
        drawn = null
        overlay = null
        picture = null
    }

    override fun onClick(x: Float, y: Float) {
        main.post { if (visible && HandsFree.blocked.isEmpty()) { drawn?.tap(x / unit, y / unit, motion); schedule() } }
    }

    private val frame = Choreographer.FrameCallback { draw() }

    private fun draw() {
        clock.removeFrameCallback(frame)
        if (!visible) return
        startIfReady()
        val to = container ?: return
        val surface = to.surface?.takeIf { it.isValid } ?: return
        // The app at arm's length: its phone layout, larger. Small screens still fit it.
        val dp = to.dpi / 160f
        unit = dp * (minOf(to.width, to.height) / dp / 437).coerceIn(1.1f, 1.8f)
        val width = to.width / unit
        val height = to.height / unit
        val moving = motion.advance(width)
        val panel = motion.panel
        val blocked = HandsFree.blocked
        val base = picture?.takeIf { it.width == to.width && it.height == to.height }
            ?: Bitmap.createBitmap(to.width, to.height, Bitmap.Config.ARGB_8888).also { picture = it; dirty = true }
        if (dirty || cachedPanel != panel) {
            val canvas = Canvas(base)
            canvas.scale(unit, unit)
            val layout = CarPage(CarPen(canvas, kit), kit, width, height, this)
            layout.draw(HandsFree.view, blocked, list)
            if (panel != null && blocked.isEmpty()) {
                val layer = overlay?.takeIf { it.width == to.width && it.height == to.height }
                    ?: Bitmap.createBitmap(to.width, to.height, Bitmap.Config.ARGB_8888).also { overlay = it }
                layer.eraseColor(0)
                canvas.setBitmap(layer)
                canvas.setMatrix(null)
                canvas.scale(unit, unit)
                layout.overlay(HandsFree.view, panel, page)
            }
            drawn = layout
            cachedPanel = panel
            dirty = false
        }
        var animate = moving
        runCatching {
            val canvas = surface.lockCanvas(null)
            try {
                canvas.drawBitmap(base, 0f, 0f, null)
                canvas.save()
                canvas.scale(unit, unit)
                drawn?.wave?.invoke(CarPen(canvas, kit))
                canvas.restore()
                if (panel != null && blocked.isEmpty()) {
                    val side = panel == CarList.SESSIONS
                    blend.color = android.graphics.Color.BLACK
                    blend.alpha = motion.alpha * (if (side) 158 else 140) / 255
                    canvas.drawRect(0f, 0f, to.width.toFloat(), if (side) to.height.toFloat() else (height - CarPage.FOOT - CarPage.DOCK - 4)*unit, blend)
                    blend.alpha = motion.alpha
                    overlay?.let { canvas.drawBitmap(it, motion.x*unit, motion.y*unit, blend) }
                }
                canvas.save()
                canvas.scale(unit, unit)
                if (motion.feedback(canvas)) animate = true
                canvas.restore()
            } finally {
                surface.unlockCanvasAndPost(canvas)
            }
        }
        if (HandsFree.car === this && (animate || (drawn?.wave != null && !Voice.waitingForWake &&
                HandsFree.view?.optBoolean("talking") == true && CarWave.motion()))) schedule()
    }
}
