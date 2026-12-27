package io.github.chlebqowy.naron

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import org.json.JSONObject

/**
 * The hands-free conversation, shared by the car's screens ([CarScreens]) and `/drive`
 * ([DriveService]). What is said, heard and shown is decided in Rust
 * (`android-egui/src/voice/car.rs`), which calls the methods of this object by name.
 */
@SuppressLint("StaticFieldLeak") // the application's context
object HandsFree {
    init {
        System.loadLibrary("naron_egui")
    }

    // Rust: `Button::from_native`.
    const val TALK = 0
    const val PAUSE = 1
    const val NEXT = 2
    const val PREVIOUS = 3
    const val REPEAT = 4
    const val SAID = 5
    const val QUIT = 6
    const val SHOW = 7
    const val OPEN = 8
    const val NEW = 9
    const val DENY = 11
    const val STOP = 12
    const val ANSWER = 13
    const val DRIVE = 14
    const val MODEL = 15
    const val EFFORT = 16
    const val CLOUD_LIST = 17
    const val CLOUD_OPEN = 18
    const val SAVE_DEFAULTS = 19

    private external fun nativeButton(button: Int, text: String, dataDir: String)

    private lateinit var context: Context
    private val main = Handler(Looper.getMainLooper())

    /** What to show (Rust `View`); null before the first and after the last. */
    var view: JSONObject? = null
        private set

    /** What is to be done on the phone before there is anything to show, or nothing. */
    val blocked: String
        get() {
            val setup = view?.optString("blocked").orEmpty()
            return if (setup.isEmpty() && !Voice.mayListen(context)) "While parked, allow microphone access for Naron on your phone." else setup
        }

    /** The car's screens, while there are any. */
    var car: CarScreens? = null
        set(value) {
            field = value
            drive?.update()
        }

    /** `/drive`, while it is on. */
    var drive: DriveService? = null

    fun press(from: Context, button: Int, text: String = "") {
        context = from.applicationContext
        nativeButton(button, text, context.filesDir.path)
    }

    private fun changed() {
        car?.update()
        drive?.update()
    }

    // ---- called from Rust, on the conversation's thread ----

    @Suppress("unused")
    fun say(text: String) = Voice.speak(context, text)

    @Suppress("unused")
    fun hush() = Voice.silence()

    @Suppress("unused")
    fun hear() {
        main.post {
            val screens = car
            when {
                !Voice.mayListen(context) -> Voice.refuse("Naron may not use the microphone yet")
                screens?.simulator?.idle == true -> Voice.stopListening(false)
                screens != null && CarMicrophone.usable -> Voice.listen(context, carMode = true) { screens.simulator.take() ?: CarMicrophone.open(screens.carContext) }
                else -> Voice.listen(context, carMode = true)
            }
        }
    }

    @Suppress("unused")
    fun stopHearing() = Voice.stopListening(false)

    @Suppress("unused", "UNUSED_PARAMETER")
    fun conversation(active: Boolean) {
        main.post { changed() }
    }

    @Suppress("unused")
    fun show(json: String) {
        val now = JSONObject(json)
        main.post {
            view = now
            changed()
        }
    }

    /** The conversation's thread ended. */
    @Suppress("unused")
    fun ended() {
        main.post {
            // What is to be set up stays readable; the car's screen looks again every few seconds.
            val stuck = view?.optString("blocked").orEmpty().isNotEmpty()
            drive?.end()
            if (!stuck) {
                view = null
                car?.let { press(it.carContext, SHOW) }
            }
            changed()
        }
    }

    // The parts of EguiActivity that loading the settings and the bridge need, without a window.

    @Suppress("unused")
    fun getInstance(): String = Termux.instance(context)

    @Suppress("unused")
    fun encryptSecret(plain: String): String? = KeystoreCrypto.encrypt(plain)

    @Suppress("unused")
    fun decryptSecret(value: String): String = KeystoreCrypto.decrypt(value)

    @Suppress("unused")
    fun startTermuxBridge(restart: Boolean, token: String): Boolean = Termux.startBridge(context, restart, token)
}
