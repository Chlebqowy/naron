package io.github.chlebqowy.naron

import android.graphics.Bitmap
import android.graphics.Canvas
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
    private var due = false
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
        main.removeCallbacks(frame)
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

    /** Shows what changed. Words arrive faster than anyone could read them. */
    fun update() {
        if (due) return
        due = true
        main.postDelayed({
            due = false
            draw()
        }, 150)
    }

    // ---- taps ----

    override fun press(button: Int, text: String) {
        if (button == HandsFree.PAUSE || button == HandsFree.TALK) startPending = false
        HandsFree.press(carContext, button, text)
    }

    override fun show(list: CarList?) {
        this.list = list
        page = 0
        back.isEnabled = list != null
        draw()
    }

    override fun older(page: Int) {
        this.page = page
        draw()
    }

    override fun talk() = press(HandsFree.TALK)

    // ---- the surface ----

    override fun onSurfaceAvailable(surfaceContainer: SurfaceContainer) {
        container = surfaceContainer
        main.post(::draw)
    }

    override fun onVisibleAreaChanged(visibleArea: Rect) {
        free = Rect(visibleArea)
        main.post(::draw)
    }

    override fun onSurfaceDestroyed(surfaceContainer: SurfaceContainer) {
        container = null
    }

    override fun onClick(x: Float, y: Float) {
        main.post { drawn?.tap(x / unit, y / unit) }
    }

    private val frame = Runnable { draw() }

    private fun draw() {
        main.removeCallbacks(frame)
        if (!visible) return
        startIfReady()
        val to = container ?: return
        val surface = to.surface?.takeIf { it.isValid } ?: return
        // The app at arm's length: its phone layout, larger. Small screens still fit it.
        val dp = to.dpi / 160f
        unit = dp * (minOf(to.width, to.height) / dp / 437).coerceIn(1.1f, 1.8f)
        val page = picture?.takeIf { it.width == to.width && it.height == to.height }
            ?: Bitmap.createBitmap(to.width, to.height, Bitmap.Config.ARGB_8888).also { picture = it }
        paint(Canvas(page), to.width / unit, to.height / unit)
        if (HandsFree.car === this && list == null && HandsFree.blocked.isEmpty() && !Voice.waitingForWake && HandsFree.view?.optBoolean("talking") == true && CarWave.motion()) main.postDelayed(frame, 40)
        runCatching {
            val canvas = surface.lockCanvas(null)
            try {
                canvas.drawBitmap(page, 0f, 0f, null)
            } finally {
                surface.unlockCanvasAndPost(canvas)
            }
        }
    }

    private fun paint(canvas: Canvas, width: Float, height: Float) {
        canvas.scale(unit, unit)
        drawn = CarPage(CarPen(canvas, kit), kit, width, height, this).also { it.draw(HandsFree.view, HandsFree.blocked, list, page) }
    }
}
