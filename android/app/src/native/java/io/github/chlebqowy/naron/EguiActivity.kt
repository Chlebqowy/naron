package io.github.chlebqowy.naron

import android.view.ScaleGestureDetector
import android.view.MotionEvent
import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Process
import android.text.Editable
import android.text.InputFilter
import android.text.InputType
import android.text.Spannable
import android.text.TextWatcher
import android.text.method.PasswordTransformationMethod
import android.text.style.ForegroundColorSpan
import android.util.Base64
import android.util.TypedValue
import org.json.JSONObject
import android.view.Gravity
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.MimeTypeMap
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.google.androidgamesdk.GameActivity
import java.io.File
import java.net.URL

/**
 * Hosts the Rust-drawn (egui) UI: android-activity's GameActivity glue loads
 * `libnaron_egui.so` (manifest meta-data `android.app.lib_name`) and runs `android_main` on its
 * own thread. Android-only features are called from Rust through JNI into small Kotlin helpers
 * here: Termux control ([startTermuxBridge], [bootstrapTermux], [openTermux], shared with the
 * WebView app through [Termux]), the clipboard; later file intents and pickers (PLAN A8).
 *
 * Text input: every text field is a native [EditText] in [fieldLayer], laid over the egui
 * surface and positioned/styled by Rust (`android-egui/src/text_field.rs`) through
 * [updateField] / [setFieldText] / [removeField]; edits, focus, size and the Done key go back
 * through the `nativeField*` functions. So text editing is Android's own (handles, toolbar,
 * magnifier, double-tap, shortcuts, autofill, every keyboard). The overlay has no background
 * and only its fields take touches, so everything else reaches the egui surface below.
 */
class EguiActivity : GameActivity() {
    companion object {
        init {
            System.loadLibrary("naron_egui")
        }

        private const val ACTION_EDIT = "io.github.chlebqowy.naron.EDIT"
        private const val SHARE_PROMPT_ALIAS = "io.github.chlebqowy.naron.SharePrompt"
        private const val MAX_SHARED_PROMPT_BYTES = 512 * 1024
        private const val REQ_POST_NOTIFICATIONS = 1002

        @JvmStatic external fun nativeOpenFile(path: String, program: Boolean)
        @JvmStatic external fun nativeOpenDeviceFile(uri: String, name: String, bytes: ByteArray, writable: Boolean, error: String)
        @JvmStatic external fun nativeSharePrompt(text: String)
        @JvmStatic external fun nativeImagePicked(name: String, bytes: ByteArray)
        @JvmStatic external fun nativeQrScanned(text: String, error: String)
        @JvmStatic external fun nativeMicrophoneRefused()
        @JvmStatic external fun nativeOnForeground(foreground: Boolean)
        @JvmStatic external fun nativeOnReducedMotion(reduced: Boolean)

        /** Rust (`android-egui/src/platform.rs`): safe-area insets in physical pixels. */
        @JvmStatic external fun nativeOnInsets(left: Int, top: Int, right: Int, bottom: Int, imeBottom: Int)
        @JvmStatic external fun nativeOnTypography(scale: Float, weightAdjustment: Int)
        @JvmStatic external fun nativeOnHardwareKeyboard(connected: Boolean)

        @JvmStatic external fun nativeFieldText(key: Int, text: String)
        @JvmStatic external fun nativeKey(code: Int, meta: Int, text: String, inField: Boolean): Boolean
        @JvmStatic external fun nativeFieldFocus(key: Int, focused: Boolean)
        /** Text layout height and line height, physical pixels (multiline fields grow). */
        @JvmStatic external fun nativeFieldHeights(key: Int, layoutHeight: Int, lineHeight: Int)
        /** The keyboard's action key (Done) on a single-line field. */
        @JvmStatic external fun nativeFieldSubmit(key: Int)
        /** First and last selected line (1-based, logical) in code mode. */
        @JvmStatic external fun nativeFieldCursorLines(key: Int, first: Int, last: Int)
        @JvmStatic external fun nativeFieldZoom(key: Int, factor: Float)

        private var recordingCrashes = false

        /** Appends uncaught Java exceptions to the crash log Rust panics go to
         *  (`android-egui/src/crash.rs`), then lets the system handle the crash as before. */
        private fun recordCrashes(dir: File, version: String?) {
            if (recordingCrashes) return
            recordingCrashes = true
            val previous = Thread.getDefaultUncaughtExceptionHandler()
            Thread.setDefaultUncaughtExceptionHandler { thread, error ->
                runCatching {
                    val log = File(dir, "crash.log")
                    if (log.length() > 100_000) log.renameTo(File(dir, "crash.log.1"))
                    val secs = System.currentTimeMillis() / 1000
                    log.appendText("=== app $version crash at unix time $secs ===\nthread '${thread.name}' ${error.stackTraceToString()}\n")
                }
                previous?.uncaughtException(thread, error)
            }
        }
    }

    private lateinit var fieldLayer: FrameLayout
    private val fields = HashMap<Int, EditText>()

    /** The web UI's fonts (`--font-sans` Inter, `--font-mono` JetBrains Mono), shipped as APK
     *  assets by Gradle from `android-egui/assets/fonts`; system fonts if they're missing.
     *  Each is a family with the same faces egui has, so Android's Bold text picks the real
     *  bolder face (as egui does) instead of fake-bolding the regular one: the text then looks
     *  the same when egui paints a field in its place during an animation. */
    private val interTypeface: Typeface by lazy {
        assetFamily(Typeface.DEFAULT, "sans-serif", "fonts/Inter-Regular.ttf" to 400, "fonts/Inter-SemiBold.ttf" to 600)
    }
    private val groteskTypeface: Typeface by lazy {
        assetFamily(Typeface.DEFAULT, "sans-serif", "fonts/SpaceGrotesk-Medium.ttf" to 500, "fonts/SpaceGrotesk-Bold.ttf" to 700)
    }
    private val monoTypeface: Typeface by lazy {
        assetFamily(Typeface.MONOSPACE, "monospace", "fonts/JetBrainsMono-Regular.ttf" to 400, "fonts/JetBrainsMono-Bold.ttf" to 700)
    }

    /** A typeface from font assets with their weights (Android 10+), else the first face alone. */
    private fun assetFamily(fallback: Typeface, systemFallback: String, vararg faces: Pair<String, Int>): Typeface {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            runCatching {
                val fonts = faces.map { (path, weight) -> android.graphics.fonts.Font.Builder(assets, path).setWeight(weight).build() }
                val family = android.graphics.fonts.FontFamily.Builder(fonts[0]).also { b -> fonts.drop(1).forEach { b.addFont(it) } }.build()
                return Typeface.CustomFallbackBuilder(family).setSystemFallback(systemFallback).build()
            }
        }
        return runCatching { Typeface.createFromAsset(assets, faces[0].first) }.getOrDefault(fallback)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        recordCrashes(filesDir, packageManager.getPackageInfo(packageName, 0).versionName)
        super.onCreate(savedInstanceState)
        reportTypography(resources.configuration)
        // Not on recreation or from Recents: those redeliver an old request.
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) {
            handleRequest(intent)
        }
        fieldLayer = FrameLayout(this)
        // Somewhere for the focus to go when a field is left with a keyboard: otherwise
        // clearFocus() hands it straight back to the first field.
        fieldLayer.isFocusableInTouchMode = true
        addContentView(fieldLayer, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        nativeOnHardwareKeyboard(resources.configuration.keyboard == Configuration.KEYBOARD_QWERTY)
        recreated = savedInstanceState != null
        AgentMessages.ensureChannel(this)
    }

    private val imagePicker = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(5)) { uris ->
        if (uris.isNotEmpty()) Thread {
            for (uri in uris) {
                try {
                    val (name, bytes) = PickedImage.read(contentResolver, uri)
                    nativeImagePicked(name, bytes)
                } catch (e: Exception) {
                    runOnUiThread { Toast.makeText(this, "Could not read the image: ${e.message}", Toast.LENGTH_LONG).show() }
                } catch (_: OutOfMemoryError) {
                    runOnUiThread { Toast.makeText(this, "The image is too large", Toast.LENGTH_LONG).show() }
                }
            }
        }.start()
    }

    private val qrScanner = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val text = result.data?.getStringExtra(ScannerActivity.EXTRA_TEXT)
        if (result.resultCode == RESULT_OK && !text.isNullOrEmpty()) {
            nativeQrScanned(text, "")
        } else {
            nativeQrScanned("", result.data?.getStringExtra(ScannerActivity.EXTRA_ERROR) ?: "cancelled")
        }
    }

    /** Rust: scan a pairing QR code; the text (or why not) comes back through [nativeQrScanned]. */
    @Suppress("unused") // called through JNI
    fun scanQr(): Boolean {
        runOnUiThread {
            try {
                qrScanner.launch(Intent(this, ScannerActivity::class.java))
            } catch (_: ActivityNotFoundException) {
                nativeQrScanned("", "failed")
            }
        }
        return true
    }

    /** Rust: Android's page for Naron, where a refused camera permission can be allowed again. */
    @Suppress("unused") // called through JNI
    fun openAppSettings(): Boolean = openSettings(
        Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")),
    )

    /** Rust: choose images for the next message; each comes back through [nativeImagePicked]. */
    @Suppress("unused") // called through JNI
    fun pickImages(): Boolean {
        runOnUiThread {
            try {
                imagePicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            } catch (_: ActivityNotFoundException) {
                Toast.makeText(this, "No app to choose images with", Toast.LENGTH_LONG).show()
            }
        }
        return true
    }

    private val microphone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            openMicrophone()
        } else {
            nativeMicrophoneRefused()
        }
    }

    /** Rust: whether this phone has a speech recogniser. */
    @Suppress("unused") // called through JNI
    fun canListen(): Boolean = Voice.canListen(this)

    /** The linked computer recognises; the phone only records. */
    private var recordOnly = false

    private fun openMicrophone() = if (recordOnly) Voice.record() else Voice.listen(this)

    /** Rust: dictate, after asking for the microphone the first time ([Voice]). */
    @Suppress("unused") // called through JNI
    fun startListening(record: Boolean): Boolean {
        runOnUiThread {
            recordOnly = record
            if (Voice.mayListen(this)) openMicrophone() else microphone.launch(Manifest.permission.RECORD_AUDIO)
        }
        return true
    }

    /** Rust: the languages this phone recognises; they come back through [Voice]. */
    @Suppress("unused") // called through JNI
    fun speechLanguages() = Voice.languages(this)

    @Suppress("unused") // called through JNI
    fun setSpeechLanguage(tag: String, install: Boolean) = Voice.setLanguage(this, tag, install)

    @Suppress("unused") // called through JNI
    fun playSound(pcm: ByteArray, rate: Int) = Voice.play(this, pcm, rate)

    @Suppress("unused") // called through JNI
    fun stopListening(keep: Boolean) = Voice.stopListening(keep)

    @Suppress("unused") // called through JNI
    fun speak(text: String) = Voice.speak(this, text)

    @Suppress("unused") // called through JNI
    fun silence() = Voice.silence()

    /** Android recreated the activity: the user didn't just open the app. */
    private var recreated = false

    /**
     * Rust: asks to run Termux commands, once Naron is to use this phone's Termux. [atLaunch] is the
     * automatic request, skipped on recreation. False if there is nothing to ask (no Termux, or granted).
     */
    @Suppress("unused") // called through JNI
    fun requestTermuxPermission(atLaunch: Boolean): Boolean {
        if (hasTermuxPermission() || (atLaunch && recreated)) return false
        // Without Termux, Android would open a permission activity for a grant it cannot give.
        try {
            packageManager.getPermissionInfo(Termux.PERMISSION_RUN, 0)
        } catch (_: PackageManager.NameNotFoundException) {
            return false
        }
        runOnUiThread { ActivityCompat.requestPermissions(this, arrayOf(Termux.PERMISSION_RUN), 1001) }
        return true
    }

    override fun onResume() {
        super.onResume()
        // "Remove animations" in Android's accessibility settings; may change while Naron is away.
        val animator = android.provider.Settings.Global.ANIMATOR_DURATION_SCALE
        nativeOnReducedMotion(android.provider.Settings.Global.getFloat(contentResolver, animator, 1f) == 0f)
        nativeOnForeground(true)
        runCatching { AgentMessages.clear(this) }
    }

    override fun onPause() {
        nativeOnForeground(false)
        Voice.stopListening(true)
        super.onPause()
    }

    override fun onStop() {
        super.onStop()
        // A system resource overlay can recreate a visible activity even with configChanges.
        // Hand off before GameActivity.onDestroy waits for winit's process-wide event loop.
        if (isChangingConfigurations && !isFinishing) {
            RestartActivity.recreateNativeApp(this)
        }
    }

    /** Rust: whether Naron can post background notifications. */
    @Suppress("unused") // called through JNI
    fun hasNotificationPermission(): Boolean = AgentMessages.allowed(this)

    /** Rust: ask Android 13+ for POST_NOTIFICATIONS, or open system notification settings. */
    @Suppress("unused") // called through JNI
    fun requestNotificationPermission() {
        runOnUiThread {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            ) {
                ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_POST_NOTIFICATIONS)
            } else {
                openNotificationSettings()
            }
        }
    }

    /** Rust: open Naron's system notification settings screen. */
    @Suppress("unused") // called through JNI
    fun openNotificationSettings(): Boolean = openSettings(
        Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
            putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, packageName)
        },
    )

    /** Rust: post a background notification that opens Naron on tap and can be answered. */
    @Suppress("unused") // called through JNI
    fun showNotification(id: Int, title: String, body: String, session: String) = AgentMessages.show(this, id, title, body, session)

    /** Rust: hands-free conversation that goes on in the background ([DriveService]). */
    @Suppress("unused") // called through JNI
    fun startDriveMode(): Boolean {
        runOnUiThread { if (Voice.mayListen(this)) DriveService.drive(this) else driveMicrophone.launch(Manifest.permission.RECORD_AUDIO) }
        return true
    }

    private val driveMicrophone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) DriveService.drive(this) else nativeMicrophoneRefused()
    }

    /** Keys the app took on press, so their release is swallowed too. */
    private val takenKeys = HashSet<Int>()

    /**
     * Modes and shortcuts for a physical keyboard (Rust `keyboard.rs`). The on-screen keyboard
     * and system keys never get here, so without a keyboard nothing changes.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val device = event.device
        val hardware = device != null && !device.isVirtual && device.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC
        if (!hardware || event.isSystem || KeyEvent.isModifierKey(event.keyCode)) return super.dispatchKeyEvent(event)
        if (event.action == KeyEvent.ACTION_UP && takenKeys.remove(event.keyCode)) return true
        if (event.action != KeyEvent.ACTION_DOWN) return super.dispatchKeyEvent(event)
        val paste = event.isCtrlPressed && event.isShiftPressed && event.keyCode == KeyEvent.KEYCODE_V
        val unicode = event.unicodeChar
        val text = when {
            paste -> getSystemService(ClipboardManager::class.java)?.primaryClip
                ?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString() ?: ""
            unicode > 0 && unicode and KeyCharacterMap.COMBINING_ACCENT == 0 -> String(Character.toChars(unicode))
            else -> ""
        }
        if (!nativeKey(event.keyCode, event.metaState, text, currentFocus is EditText)) return super.dispatchKeyEvent(event)
        takenKeys.add(event.keyCode)
        return true
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleRequest(intent)
    }

    /** Extracts plain text carried by an `ACTION_SEND` intent (CharSequence extra, clip text, or subject). */
    private fun extractSharedText(intent: Intent): String? {
        intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.takeIf { it.isNotBlank() }?.let { return it }
        intent.clipData?.let { clip ->
            val joined = (0 until clip.itemCount)
                .mapNotNull { clip.getItemAt(it).text?.toString()?.takeIf(String::isNotBlank) }
                .joinToString("\n")
            if (joined.isNotBlank()) return joined
        }
        return intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()?.takeIf { it.isNotBlank() }
    }

    /** `naron-edit` in the Termux app (`bridge/termux-setup.sh`) starts us with a file to edit,
     *  and Android Files / Share sends VIEW / EDIT / SEND URIs. */
    private fun handleRequest(intent: Intent) {
        when (intent.action) {
            ACTION_EDIT -> intent.getStringExtra("path")?.takeIf { it.startsWith("/") }?.let { nativeOpenFile(it, false) }
            Intent.ACTION_PROCESS_TEXT -> {
                val text = intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)?.toString()
                if (!text.isNullOrBlank()) nativeSharePrompt(text)
            }
            Intent.ACTION_VIEW, Intent.ACTION_EDIT -> {
                val uri = intent.data ?: return
                val writable = intent.action == Intent.ACTION_EDIT ||
                    (intent.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0
                Thread {
                    openDocument(uri, writable, intent.action == Intent.ACTION_VIEW)
                }.start()
            }
            Intent.ACTION_SEND -> {
                val stream: Uri? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_STREAM)
                }
                if (intent.component?.className == SHARE_PROMPT_ALIAS) {
                    val text = extractSharedText(intent)
                    if (text != null) {
                        nativeSharePrompt(text)
                    } else if (stream != null) {
                        Thread {
                            try {
                                val bytes = DeviceDocument.readBytes(contentResolver, stream)
                                when {
                                    bytes.size > MAX_SHARED_PROMPT_BYTES -> runOnUiThread {
                                        Toast.makeText(this, "Shared text is too large for a prompt", Toast.LENGTH_LONG).show()
                                    }
                                    bytes.indexOf(0.toByte()) >= 0 -> runOnUiThread {
                                        Toast.makeText(this, "Could not read shared text", Toast.LENGTH_LONG).show()
                                    }
                                    else -> {
                                        val decoded = String(bytes, Charsets.UTF_8)
                                        if (decoded.isNotBlank()) nativeSharePrompt(decoded)
                                    }
                                }
                            } catch (e: Exception) {
                                runOnUiThread {
                                    Toast.makeText(this, "Could not read shared text: ${e.message}", Toast.LENGTH_LONG).show()
                                }
                            }
                        }.start()
                    }
                } else if (stream != null) {
                    val writable = (intent.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION) != 0
                    Thread {
                        openDocument(stream, writable, true)
                    }.start()
                } else {
                    val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() ?: return
                    val subject = intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()?.takeIf { it.isNotBlank() } ?: "Shared text"
                    val name = if (subject.contains('.')) subject else "$subject.txt"
                    nativeOpenDeviceFile("naron:shared-text", name, text.toByteArray(Charsets.UTF_8), false, "")
                }
            }
        }
    }

    /** A Linux program goes to the Shell tab by its real path, anything else to the Editor. */
    private fun openDocument(uri: Uri, writable: Boolean, runnable: Boolean) {
        val program = if (runnable) DeviceDocument.programPath(contentResolver, uri) else null
        if (program != null) {
            nativeOpenFile(program, true)
            return
        }
        val opened = DeviceDocument.read(contentResolver, uri, writable)
        nativeOpenDeviceFile(opened.uri, opened.name, opened.bytes, opened.writable, opened.error)
    }

    /** Rust: save an opened Android document back to its `content://` or `file://` URI. Empty = ok. */
    @Suppress("unused") // called through JNI
    fun writeDeviceFile(uri: String, bytes: ByteArray): String =
        DeviceDocument.write(contentResolver, uri, bytes)

    /** Rust: re-read an opened Android document's bytes (null on error). */
    @Suppress("unused") // called through JNI
    fun readDeviceFile(uri: String): ByteArray? =
        runCatching { DeviceDocument.readBytes(contentResolver, Uri.parse(uri)) }.getOrNull()

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        reportTypography(newConfig)
        nativeOnHardwareKeyboard(newConfig.keyboard == Configuration.KEYBOARD_QWERTY)
    }

    private fun reportTypography(config: Configuration) {
        val adjustment = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            config.fontWeightAdjustment != Configuration.FONT_WEIGHT_ADJUSTMENT_UNDEFINED
        ) config.fontWeightAdjustment else 0
        nativeOnTypography(config.fontScale, adjustment)
    }

    /** Rust: start (or restart) the Termux bridge. False if the command couldn't be sent. */
    @Suppress("unused") // called through JNI
    fun startTermuxBridge(restart: Boolean, token: String): Boolean = Termux.startBridge(this, restart, token)

    /** Rust: first-time Termux setup with the bundled bridge; opens Termux. */
    @Suppress("unused") // called through JNI
    fun bootstrapTermux(token: String): Boolean = Termux.bootstrap(this, token)

    @Suppress("unused") // called through JNI
    fun openTermux(): Boolean = Termux.open(this)

    /** Rust: whether the Termux app is installed. */
    @Suppress("unused") // called through JNI
    fun isTermuxInstalled(): Boolean = Termux.isInstalled(this)

    /** Rust: runs [script] in Termux and keeps its result under [id] ([takeTermuxResult]). */
    @Suppress("unused") // called through JNI
    fun runTermuxQuery(id: Int, script: String): Boolean = TermuxResults.run(this, id, script)

    /** Rust: the JSON result of [runTermuxQuery] once Termux answered, else null. */
    @Suppress("unused") // called through JNI
    fun takeTermuxResult(id: Int): String? = TermuxResults.take(id)

    /** Rust: Android's app page for Termux, where its battery use is set. */
    @Suppress("unused") // called through JNI
    fun openTermuxSettings(): Boolean = openSettings(
        Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:com.termux")),
    )

    /** Rust: Developer options, where "Disable child process restrictions" lives. */
    @Suppress("unused") // called through JNI
    fun openDeveloperOptions(): Boolean =
        openSettings(Intent(android.provider.Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS))

    private fun openSettings(intent: Intent): Boolean = try {
        startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    } catch (_: Exception) {
        false
    }

    /** Rust: whether this app may send Termux RUN_COMMAND intents. */
    @Suppress("unused") // called through JNI
    fun hasTermuxPermission(): Boolean =
        ContextCompat.checkSelfPermission(this, Termux.PERMISSION_RUN) == PackageManager.PERMISSION_GRANTED

    /** Rust: bundled bridge build tag (`assets/bridge/bridge-version.txt`). */
    @Suppress("unused") // called through JNI
    fun getAppBuildTag(): String = Termux.bundledBuildTag(this)

    /** Rust: `testing` for Naron Testing (its own Termux folders and ports), else empty. */
    @Suppress("unused") // called through JNI
    fun getInstance(): String = Termux.instance(this)

    /** Rust: JSON map of bundled bridge assets filename -> base64 for `bridge:update_files`. */
    @Suppress("unused") // called through JNI
    fun getBundledBridgeJson(): String = try {
        val obj = JSONObject()
        val names = assets.list("bridge") ?: emptyArray()
        for (name in names) {
            val bytes = assets.open("bridge/$name").use { it.readBytes() }
            obj.put(name, Base64.encodeToString(bytes, Base64.NO_WRAP))
        }
        obj.toString()
    } catch (_: Exception) {
        "{}"
    }

    @Suppress("unused") // called through JNI
    fun copyToClipboard(text: String) {
        runOnUiThread { Termux.copyToClipboard(this, text) }
    }

    @Suppress("unused") // called through JNI
    fun openUrl(url: String): Boolean {
        val clean = url.trim()
        val action = when {
            clean.startsWith("mailto:") -> Intent.ACTION_SENDTO
            clean.startsWith("http://") || clean.startsWith("https://") -> Intent.ACTION_VIEW
            else -> return false
        }
        runOnUiThread {
            try {
                startActivity(Intent(action, Uri.parse(clean)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (_: Exception) {}
        }
        return true
    }

    @Suppress("unused") // called through JNI
    fun moveAppToBack() {
        runOnUiThread { moveTaskToBack(true) }
    }

    /** Rust (PLAN E2): dismiss focused native EditText / soft keyboard; true if one was active. */
    @Suppress("unused") // called through JNI
    fun hideSoftKeyboard(): Boolean {
        // Only a text view counts: the empty field layer keeps the focus afterwards, and Back must then go on.
        val focused = fields.values.firstOrNull { it.hasFocus() } ?: currentFocus as? TextView ?: return false
        runOnUiThread {
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(focused.windowToken, 0)
            focused.clearFocus()
            fieldLayer.requestFocus()
        }
        return true
    }

    /** Rust: hides the system bars while the Codex Recap plays; a swipe from the edge shows them. */
    @Suppress("unused") // called through JNI
    fun hideSystemBars(on: Boolean): Boolean {
        runOnUiThread {
            val bars = WindowInsetsControllerCompat(window, window.decorView)
            if (on) {
                bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                bars.hide(WindowInsetsCompat.Type.systemBars())
            } else {
                bars.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        return true
    }

    /** Rust (PLAN A8): download a file from the bridge and open it in the default Android app. */
    @Suppress("unused") // called through JNI
    fun openRemoteFile(downloadUrl: String, fileName: String, mimeType: String, authToken: String, fingerprint: String): Boolean {
        Thread {
            try {
                val conn = openBridgeDownload(URL(downloadUrl), fingerprint).apply {
                    connectTimeout = 8000
                    readTimeout = 20000
                    if (authToken.isNotBlank()) {
                        setRequestProperty("Authorization", "Bearer $authToken")
                    }
                }
                val code = conn.responseCode
                if (code !in 200..299) throw RuntimeException("HTTP $code")
                val safeName = fileName.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "file.txt" }
                val dir = File(cacheDir, "shared").apply { mkdirs() }
                val outFile = File(dir, safeName)
                conn.inputStream.use { input ->
                    outFile.outputStream().use { output -> input.copyTo(output) }
                }
                conn.disconnect()

                val uri = FileProvider.getUriForFile(this, "${packageName}.fileprovider", outFile)
                val ext = safeName.substringAfterLast('.', "").lowercase()
                val guessed = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
                val resolvedMime = when {
                    mimeType.isNotBlank() && mimeType != "application/octet-stream" -> mimeType
                    !guessed.isNullOrBlank() -> guessed
                    else -> "text/plain"
                }
                val intent = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(uri, resolvedMime)
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                try {
                    startActivity(intent)
                } catch (_: Exception) {
                    val fallback = Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, "*/*")
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    startActivity(Intent.createChooser(fallback, "Open $safeName").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
            } catch (e: Exception) {
                runOnUiThread {
                    Toast.makeText(this, "Could not open file: ${e.message}", Toast.LENGTH_LONG).show()
                }
            }
        }.start()
        return true
    }

    /** Native EditText with a 60fps scroll-locked line-number gutter, orbital focused-line prompt aura, and live syntax spans for code mode. */
    private inner class NaronCodeEditText(ctx: android.content.Context) : EditText(ctx) {
        var fieldKey: Int = -1
        var codeMode: Boolean = false
        var accentColor: Int = Color.rgb(0x4f, 0xa8, 0xff)
        var isLightTheme: Boolean = false
        var gutterColor: Int = Color.TRANSPARENT
        var gutterRadius: Float = 0f
        private val gutterPath = Path()
        private var wraps = true
        /** Diff gutter: one mark per logical line (1 added, 2 modified, 3 deleted below). */
        var marks = ByteArray(0)
        var markColours = intArrayOf(Color.GREEN, Color.YELLOW, Color.RED)
        var autoIndent = false
        private val markPaint = Paint()
        private var reportedLines = 0 to 0
        private var highlighting = false
        private val gutterPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val gutterBgPaint = Paint()
        private val lineBgPaint = Paint(Paint.ANTI_ALIAS_FLAG)
        private val dividerPaint = Paint()
        private val bandRect = RectF()
        private val railRect = RectF()
        private val haloRect = RectF()
        private val edgeRect = RectF()

        private fun dp(v: Float): Float = v * resources.displayMetrics.density

        private fun gutterWidthPx(): Float {
            gutterPaint.textSize = textSize * 0.90f
            gutterPaint.typeface = typeface
            return maxOf(dp(24f), gutterPaint.measureText("999") + dp(8f))
        }

        /** Pinch: the editor's text size, which Rust owns (the field consumes the touches egui would need). */
        private val pinch = ScaleGestureDetector(ctx, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                if (fieldKey >= 0) nativeFieldZoom(fieldKey, detector.scaleFactor)
                return true
            }
        })
        private var pinching = false

        @SuppressLint("ClickableViewAccessibility")
        override fun onTouchEvent(event: MotionEvent): Boolean {
            if (!codeMode) return super.onTouchEvent(event)
            pinch.onTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_DOWN) pinching = false
            if (event.pointerCount > 1 && !pinching) {
                // The gesture is a zoom: end the field's own drag or selection.
                pinching = true
                val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
                super.onTouchEvent(cancel)
                cancel.recycle()
                parent?.requestDisallowInterceptTouchEvent(true)
            }
            return pinching || super.onTouchEvent(event)
        }

        /** Editor Wrap toggle: unwrapped lines run on and the field scrolls sideways. */
        fun setWrap(wrap: Boolean) {
            if (wraps == wrap) return
            wraps = wrap
            setHorizontallyScrolling(!wrap)
            if (wrap) scrollTo(0, scrollY)
            invalidate()
        }

        fun updateCodePadding() {
            val leftPad = if (codeMode) (gutterWidthPx() + dp(4f)).toInt() else 0
            if (paddingLeft != leftPad) {
                setPadding(leftPad, if (codeMode) dp(4f).toInt() else 0, if (codeMode) dp(4f).toInt() else 0, if (codeMode) dp(8f).toInt() else 0)
            }
        }

        fun configureCodeMode(enable: Boolean, accent: Int, textColour: Int) {
            val light = (Color.red(textColour) * 299 + Color.green(textColour) * 587 + Color.blue(textColour) * 114) / 1000 < 128
            val changed = (codeMode != enable) || (accentColor != accent) || (isLightTheme != light)
            codeMode = enable
            accentColor = accent
            isLightTheme = light
            updateCodePadding()
            if (changed) {
                if (enable) applySyntaxHighlight(text) else clearSyntaxHighlight(text)
                invalidate()
            }
        }

        fun clearSyntaxHighlight(ed: Editable?) {
            if (ed == null || highlighting) return
            highlighting = true
            try {
                for (sp in ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)) ed.removeSpan(sp)
            } finally {
                highlighting = false
            }
        }

        fun applySyntaxHighlight(ed: Editable?) {
            if (!codeMode || ed == null || highlighting || ed.length > 60_000) return
            highlighting = true
            try {
                for (sp in ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)) ed.removeSpan(sp)
                val src = ed.toString()
                val cComment = if (isLightTheme) Color.rgb(0x6e, 0x77, 0x81) else Color.rgb(0x6b, 0x7c, 0x99)
                val cString = if (isLightTheme) Color.rgb(0x0a, 0x7a, 0x42) else Color.rgb(0x86, 0xef, 0xac)
                val cKeyword = if (isLightTheme) Color.rgb(0x82, 0x30, 0xc2) else Color.rgb(0xc0, 0x84, 0xfc)
                val cNumber = if (isLightTheme) Color.rgb(0xb4, 0x53, 0x09) else Color.rgb(0xfb, 0xbf, 0x24)
                val cType = if (isLightTheme) Color.rgb(0x03, 0x69, 0xa1) else Color.rgb(0x67, 0xe8, 0xf9)
                val cAttr = if (isLightTheme) Color.rgb(0xc2, 0x41, 0x0c) else Color.rgb(0xfb, 0x92, 0x3c)
                fun span(s: Int, e: Int, col: Int) {
                    if (e > s) ed.setSpan(ForegroundColorSpan(col), s, e, Spannable.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
                val kw = Regex("\\b(fn|let|mut|pub|struct|enum|impl|trait|use|mod|crate|self|Self|super|where|if|else|match|for|while|loop|break|continue|return|async|await|const|static|type|as|in|ref|move|unsafe|extern|import|export|from|default|function|class|extends|interface|var|new|try|catch|finally|throw|def|lambda|pass|with|yield|raise|True|False|None|true|false|null|undefined|Some|Ok|Err)\\b")
                val num = Regex("\\b(0x[0-9a-fA-F_]+|\\d[\\d_]*(\\.\\d[\\d_]*)?)\\b")
                val typ = Regex("\\b[A-Z][A-Za-z0-9_]*\\b")
                val attr = Regex("(#\\[[^\\]]*\\]|@[A-Za-z_][A-Za-z0-9_]*)")
                val str = Regex("\"([^\"\\\\]|\\\\.)*\"|'([^'\\\\]|\\\\.)*'|`([^`\\\\]|\\\\.)*`")
                val cmt = Regex("(//[^\\n]*|/\\*[\\s\\S]*?\\*/|(?<=^|[\\s;])#[^\\n]*)", RegexOption.MULTILINE)
                for (m in typ.findAll(src)) span(m.range.first, m.range.last + 1, cType)
                for (m in num.findAll(src)) span(m.range.first, m.range.last + 1, cNumber)
                for (m in kw.findAll(src)) span(m.range.first, m.range.last + 1, cKeyword)
                for (m in attr.findAll(src)) span(m.range.first, m.range.last + 1, cAttr)
                for (m in str.findAll(src)) span(m.range.first, m.range.last + 1, cString)
                for (m in cmt.findAll(src)) span(m.range.first, m.range.last + 1, cComment)
            } finally {
                highlighting = false
            }
        }

        override fun onSelectionChanged(selStart: Int, selEnd: Int) {
            super.onSelectionChanged(selStart, selEnd)
            if (codeMode) {
                if (fieldKey >= 0 && selStart >= 0) {
                    val src = text
                    if (src != null) {
                        val start = minOf(selStart, selEnd).coerceIn(0, src.length)
                        // A selection ending before a line's first character leaves that line out.
                        val end = (maxOf(selStart, selEnd) - 1).coerceIn(start, src.length)
                        var first = 1
                        for (i in 0 until start) if (src[i] == '\n') first++
                        var last = first
                        for (i in start until end) if (src[i] == '\n') last++
                        val lines = first to last
                        if (lines != reportedLines) {
                            reportedLines = lines
                            nativeFieldCursorLines(fieldKey, first, last)
                        }
                    }
                }
                invalidate()
            }
        }

        private fun blendColor(c: Int, target: Int, t: Float): Int {
            val r = (Color.red(c) + (Color.red(target) - Color.red(c)) * t).toInt().coerceIn(0, 255)
            val g = (Color.green(c) + (Color.green(target) - Color.green(c)) * t).toInt().coerceIn(0, 255)
            val b = (Color.blue(c) + (Color.blue(target) - Color.blue(c)) * t).toInt().coerceIn(0, 255)
            return Color.rgb(r, g, b)
        }

        private fun withAlpha(c: Int, alphaFrac: Float): Int =
            Color.argb((alphaFrac * 255f).toInt().coerceIn(0, 255), Color.red(c), Color.green(c), Color.blue(c))

        override fun onDraw(canvas: Canvas) {
            if (!codeMode) {
                super.onDraw(canvas)
                return
            }
            val lay = layout
            val gutterW = gutterWidthPx()
            val sx = scrollX.toFloat()
            val sy = scrollY.toFloat()
            val selMin = minOf(selectionStart, selectionEnd).coerceIn(0, text.length)
            val selMax = maxOf(selectionStart, selectionEnd).coerceIn(0, text.length)
            val selStartLine = if (lay != null && selectionStart >= 0) lay.getLineForOffset(selMin) else -1
            val selEndLine = if (lay != null && selectionEnd >= 0) lay.getLineForOffset(selMax) else selStartLine

            // 1. Match the shared selected-line styling behind the native editor text.
            if (lay != null && selStartLine >= 0 && selStartLine < lay.lineCount) {
                val endL = selEndLine.coerceIn(selStartLine, lay.lineCount - 1)
                val top = lay.getLineTop(selStartLine) + totalPaddingTop.toFloat() - dp(1.5f)
                val bot = lay.getLineBottom(endL) + totalPaddingTop.toFloat() + dp(1.5f)
                val left = sx + gutterW + dp(2f)
                val right = sx + width.toFloat() - dp(2f)
                if (right > left + dp(4f) && bot > top + dp(2f)) {
                    val radius = dp(6f)
                    val a1 = accentColor
                    val a0 = blendColor(a1, Color.WHITE, if (isLightTheme) 0.08f else 0.20f)
                    val a2 = blendColor(a1, Color.WHITE, if (isLightTheme) 0.16f else 0.34f)
                    bandRect.set(left, top, right, bot)

                    // 1a. Base agent-tinted horizontal aura band
                    lineBgPaint.shader = LinearGradient(
                        left, top, right, top,
                        intArrayOf(withAlpha(a0, 0.16f), withAlpha(a1, 0.08f), withAlpha(a2, 0.03f)),
                        floatArrayOf(0f, 0.45f, 1f),
                        Shader.TileMode.CLAMP,
                    )
                    canvas.drawRoundRect(bandRect, radius, radius, lineBgPaint)

                    // 1b. Soft halo on the cursor: clipped at the band edge rather than
                    // shrunk, so its peak stays on the cursor instead of being pushed inwards.
                    val haloW = dp(56f)
                    val cursorOffset = selectionEnd.coerceIn(0, text.length)
                    val haloCx = (lay.getPrimaryHorizontal(cursorOffset) + totalPaddingLeft).coerceIn(left, right)
                    val hLeft = haloCx - haloW * 0.5f
                    val hRight = haloCx + haloW * 0.5f
                    if (minOf(hRight, right) > maxOf(hLeft, left) + dp(2f)) {
                        haloRect.set(hLeft, top, hRight, bot)
                        lineBgPaint.shader = LinearGradient(
                            hLeft, top, hRight, top,
                            intArrayOf(Color.TRANSPARENT, withAlpha(a0, 0.18f), Color.TRANSPARENT),
                            floatArrayOf(0f, 0.5f, 1f),
                            Shader.TileMode.CLAMP,
                        )
                        canvas.save()
                        canvas.clipRect(bandRect)
                        canvas.drawRoundRect(haloRect, radius, radius, lineBgPaint)
                        canvas.restore()
                    }

                    // 1c. Subtle top & bottom luminous hairlines
                    val eLeft = left + dp(6f)
                    val eRight = (right - dp(6f)).coerceAtLeast(eLeft)
                    val lineH = dp(1f)
                    if (eRight > eLeft) {
                        lineBgPaint.shader = LinearGradient(
                            eLeft, top, eRight, top,
                            intArrayOf(withAlpha(a0, 0.26f), withAlpha(a1, 0.15f), Color.TRANSPARENT),
                            floatArrayOf(0f, 0.55f, 1f),
                            Shader.TileMode.CLAMP,
                        )
                        edgeRect.set(eLeft, top, eRight, top + lineH)
                        canvas.drawRect(edgeRect, lineBgPaint)
                        edgeRect.set(eLeft, bot - lineH, eRight, bot)
                        canvas.drawRect(edgeRect, lineBgPaint)
                    }

                    // 1d. Left vertical gradient orbital accent rail
                    val rInsetY = dp(3f)
                    val rTop = top + rInsetY
                    val rBot = (bot - rInsetY).coerceAtLeast(rTop + dp(4f))
                    railRect.set(left + dp(1f), rTop, left + dp(3.5f), rBot)
                    lineBgPaint.shader = LinearGradient(
                        railRect.left, rTop, railRect.left, rBot,
                        intArrayOf(a0, a1),
                        null,
                        Shader.TileMode.CLAMP,
                    )
                    canvas.drawRoundRect(railRect, dp(1.25f), dp(1.25f), lineBgPaint)
                    lineBgPaint.shader = null
                }
            }

            // 2. Draw native text, selection, and cursor (sideways scrolling stays clear of the gutter)
            canvas.save()
            canvas.clipRect(sx + gutterW, sy, sx + width.toFloat(), sy + height.toFloat())
            super.onDraw(canvas)
            canvas.restore()

            // 3. Draw scroll-locked gutter + line numbers on top of the left margin
            // Rounded on the outer side like the editor surface under it.
            gutterBgPaint.color = gutterColor
            gutterPath.rewind()
            gutterPath.addRoundRect(
                sx, sy, sx + gutterW, sy + height.toFloat(),
                floatArrayOf(gutterRadius, gutterRadius, 0f, 0f, 0f, 0f, gutterRadius, gutterRadius),
                Path.Direction.CW,
            )
            canvas.drawPath(gutterPath, gutterBgPaint)
            dividerPaint.color = if (isLightTheme) Color.argb(45, 0x16, 0x1a, 0x33) else Color.argb(38, 0xff, 0xff, 0xff)
            dividerPaint.strokeWidth = dp(1f)
            canvas.drawLine(sx + gutterW, sy, sx + gutterW, sy + height.toFloat(), dividerPaint)

            if (lay != null) {
                val firstVis = lay.getLineForVertical((scrollY - totalPaddingTop).coerceAtLeast(0))
                val lastVis = lay.getLineForVertical((scrollY + height - totalPaddingTop).coerceAtLeast(0))
                val src = text
                // Compute logical 1-based line number at firstVis
                var logicalLine = 1
                val firstStart = lay.getLineStart(firstVis)
                for (i in 0 until firstStart.coerceAtMost(src.length)) {
                    if (src[i] == '\n') logicalLine++
                }
                val mutedCol = if (isLightTheme) Color.argb(140, 0x16, 0x1a, 0x33) else Color.argb(135, 0xd8, 0xe2, 0xff)
                gutterPaint.textSize = textSize * 0.90f
                gutterPaint.textAlign = Paint.Align.RIGHT
                for (vLine in firstVis..lastVis) {
                    val start = lay.getLineStart(vLine)
                    val isLogicalStart = (vLine == 0) || (start > 0 && start - 1 < src.length && src[start - 1] == '\n')
                    if (vLine > firstVis && isLogicalStart) logicalLine++
                    if (isLogicalStart) {
                        val isSelected = selStartLine >= 0 && vLine in selStartLine..selEndLine
                        gutterPaint.typeface = if (isSelected) Typeface.create(typeface, Typeface.BOLD) else typeface
                        gutterPaint.color = if (isSelected) accentColor else mutedCol
                        val base = lay.getLineBaseline(vLine) + totalPaddingTop.toFloat()
                        canvas.drawText(logicalLine.toString(), sx + gutterW - dp(4f), base, gutterPaint)
                    }
                    val mark = marks.getOrNull(logicalLine - 1)?.toInt() ?: 0
                    if (mark in 1..3) {
                        markPaint.color = markColours[mark - 1]
                        val top = (lay.getLineTop(vLine) + totalPaddingTop).toFloat()
                        val bottom = (lay.getLineBottom(vLine) + totalPaddingTop).toFloat()
                        // A deletion has no line of its own: a short tick under the one above it.
                        val lastRow = vLine + 1 >= lay.lineCount || lay.getLineEnd(vLine).let { it > 0 && src[it - 1] == '\n' }
                        if (mark != 3) {
                            canvas.drawRect(sx + gutterW - dp(2.5f), top, sx + gutterW, bottom, markPaint)
                        } else if (lastRow) {
                            canvas.drawRect(sx + gutterW - dp(8f), bottom - dp(2.5f), sx + gutterW, bottom, markPaint)
                        }
                    }
                }
            }
        }
    }

    /** A new line starts with the indentation of the line it breaks (micro's `autoindent`). */
    private fun autoIndentFilter(field: NaronCodeEditText) = InputFilter { source, start, end, dest, dstart, _ ->
        if (!field.codeMode || !field.autoIndent || end - start != 1 || source[start] != '\n') {
            null
        } else {
            var from = dstart
            while (from > 0 && dest[from - 1] != '\n') from--
            var to = from
            while (to < dstart && (dest[to] == ' ' || dest[to] == '\t')) to++
            if (to == from) null else "\n" + dest.subSequence(from, to)
        }
    }

    /** Rust: the diff gutter's marks and auto-indent of code field [key]. */
    @Suppress("unused") // called through JNI
    fun setFieldCode(key: Int, marks: ByteArray, added: Int, modified: Int, deleted: Int, autoIndent: Boolean) {
        runOnUiThread {
            val field = fields[key] as? NaronCodeEditText ?: return@runOnUiThread
            field.marks = marks
            field.markColours = intArrayOf(added, modified, deleted)
            field.autoIndent = autoIndent
            field.invalidate()
        }
    }

    /** Rust: colour `[start, end, colour]` runs of [text] in field [key], unless it was edited since. */
    @Suppress("unused") // called through JNI
    fun setFieldSpans(key: Int, text: String, runs: IntArray) {
        runOnUiThread {
            val ed = fields[key]?.text ?: return@runOnUiThread
            if (ed.toString() != text) return@runOnUiThread
            for (span in ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)) ed.removeSpan(span)
            for (i in 0..runs.size - 3 step 3) {
                // What is typed at the end of a run keeps its colour until the next runs arrive.
                ed.setSpan(ForegroundColorSpan(runs[i + 2]), runs[i], runs[i + 1], Spannable.SPAN_EXCLUSIVE_INCLUSIVE)
            }
        }
    }

    /** Rust: put the caret on a 1-based line and column and scroll there. */
    @Suppress("unused") // called through JNI
    fun revealLine(key: Int, line: Int, column: Int) {
        runOnUiThread {
            val field = fields[key] ?: return@runOnUiThread
            val text = field.text
            var at = 0
            var left = line - 1
            while (left > 0 && at < text.length) {
                if (text[at++] == '\n') left--
            }
            var to = at
            while (to < text.length && to - at < column - 1 && text[to] != '\n') to++
            field.setSelection(to)
            // Posted: a field made this frame has no layout yet.
            field.post { field.bringPointIntoView(to) }
        }
    }

    private fun createField(key: Int): EditText = NaronCodeEditText(this).apply {
        fieldKey = key
        filters = arrayOf(autoIndentFilter(this))
        background = null
        setPadding(0, 0, 0, 0)
        gravity = Gravity.TOP or Gravity.START
        // Keep the regular Naron composer visible in landscape instead of Android's fullscreen extract UI.
        imeOptions = EditorInfo.IME_ACTION_NONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (codeMode) applySyntaxHighlight(s)
                nativeFieldText(key, s?.toString() ?: "")
                post { reportHeights(key, this@apply) }
            }
        })
        setOnFocusChangeListener { _, hasFocus -> nativeFieldFocus(key, hasFocus) }
        setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_DONE) {
                nativeFieldSubmit(key)
                true
            } else {
                false
            }
        }
        addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ -> reportHeights(key, v as EditText) }
        fieldLayer.addView(this, FrameLayout.LayoutParams(0, 0))
    }

    private fun reportHeights(key: Int, field: EditText) {
        val layout = field.layout ?: return
        // Compound padding, not totalPadding: the total includes the centre-gravity offset, which
        // always fills the view's current height, so a grown field could never shrink again.
        nativeFieldHeights(key, layout.height + field.compoundPaddingTop + field.compoundPaddingBottom, field.lineHeight)
    }

    /** Rust: create or move/restyle field [key]. Rect and visible band in surface pixels. */
    @Suppress("unused") // called through JNI
    fun updateField(
        key: Int, left: Int, top: Int, width: Int, height: Int, visibleTop: Int, visibleBottom: Int,
        multiline: Boolean, hint: String, textSizePx: Float, textColour: Int, hintColour: Int, accent: Int,
        kind: Int, systemFont: Boolean, gutterColour: Int, gutterRadius: Float, wrap: Boolean,
    ) {
        runOnUiThread {
            val field = fields.getOrPut(key) { createField(key) }
            (field.layoutParams as FrameLayout.LayoutParams).let { lp ->
                if (lp.leftMargin != left || lp.topMargin != top || lp.width != width || lp.height != height) {
                    lp.leftMargin = left
                    lp.topMargin = top
                    lp.width = width
                    lp.height = height
                    field.layoutParams = lp
                }
            }
            // Partly scrolled out of its egui scroll area: show only the visible band.
            field.clipBounds = if (visibleTop > top || visibleBottom < top + height) {
                Rect(0, visibleTop - top, width, visibleBottom - top)
            } else {
                null
            }
            field.visibility = if (visibleBottom > visibleTop) View.VISIBLE else View.INVISIBLE
            // kind (Rust `FieldKind`): 0 text, 1 URL, 2 secret (token/password), 3 code
            val type = when (kind) {
                1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                2 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                3 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
                    (if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0)
                else -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or
                    InputType.TYPE_TEXT_FLAG_AUTO_CORRECT or (if (multiline) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0)
            }
            if (field.inputType != type) {
                field.inputType = type
                field.isSingleLine = !multiline
                // setSingleLine replaces the transformation, so the dots go back on after it
                field.transformationMethod = if (kind == 2) PasswordTransformationMethod.getInstance() else null
                val baseIme = if (multiline) EditorInfo.IME_ACTION_NONE else EditorInfo.IME_ACTION_DONE
                field.imeOptions = baseIme or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
                field.gravity = if (kind == 3 && multiline) (Gravity.TOP or Gravity.START) else (Gravity.CENTER_VERTICAL or Gravity.START)
            }
            if (field is NaronCodeEditText) {
                field.setWrap(wrap || !multiline)
                if (field.gutterColor != gutterColour || field.gutterRadius != gutterRadius) {
                    field.gutterColor = gutterColour
                    field.gutterRadius = gutterRadius
                    field.invalidate()
                }
                field.configureCodeMode(kind == 3 && multiline, accent, textColour)
            }
            // Settings -> Font: Naron (Inter / JetBrains Mono) or System (Roboto / monospace)
            val face = when {
                kind == 3 && systemFont -> Typeface.MONOSPACE
                kind == 3 -> monoTypeface
                systemFont -> Typeface.DEFAULT
                else -> interTypeface
            }
            if (field.typeface != face) field.typeface = face
            if (field.hint?.toString() != hint) field.hint = hint
            if (field.textSize != textSizePx) {
                field.setTextSize(TypedValue.COMPLEX_UNIT_PX, textSizePx)
                if (field is NaronCodeEditText && field.codeMode) {
                    field.updateCodePadding()
                }
            }
            if (field.currentTextColor != textColour) field.setTextColor(textColour)
            if (field.currentHintTextColor != hintColour) field.setHintTextColor(hintColour)
            applyAccent(field, accent)
        }
    }

    private val fieldAccent = HashMap<EditText, Int>()

    /** Cursor, selection handles and highlight in the agent's accent colour. */
    private fun applyAccent(field: EditText, accent: Int) {
        if (fieldAccent[field] == accent) return
        fieldAccent[field] = accent
        field.highlightColor = Color.argb(0x66, Color.red(accent), Color.green(accent), Color.blue(accent))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val density = resources.displayMetrics.density
            field.textCursorDrawable = GradientDrawable().apply {
                setColor(accent)
                setSize((2 * density).toInt(), 0)
            }
            val tint = ColorStateList.valueOf(accent)
            field.textSelectHandle?.setTintList(tint)
            field.textSelectHandleLeft?.setTintList(tint)
            field.textSelectHandleRight?.setTintList(tint)
        }
    }

    /** Rust: the app changed the text (e.g. cleared it after Send); cursor goes to the end. */
    @Suppress("unused") // called through JNI
    fun setFieldText(key: Int, text: String) {
        runOnUiThread {
            val field = fields.getOrPut(key) { createField(key) }
            if (field.text.toString() != text) {
                // An edit to the open file (indent, replace, undo) leaves the caret where it was.
                val keep = if ((field as? NaronCodeEditText)?.codeMode == true && field.length() > 0) {
                    movedCaret(field.text, text, field.selectionStart)
                } else {
                    -1
                }
                // The app's own text is not typing: no auto-indent.
                val filters = field.filters
                field.filters = emptyArray()
                field.setText(text)
                field.filters = filters
                field.setSelection(if (keep >= 0) keep else text.length)
            }
        }
    }

    /** Where [caret] belongs once [old] has become [new]: after the change it follows its text. */
    private fun movedCaret(old: CharSequence, new: String, caret: Int): Int {
        val shortest = minOf(old.length, new.length)
        var prefix = 0
        while (prefix < shortest && old[prefix] == new[prefix]) prefix++
        var suffix = 0
        while (suffix < shortest - prefix && old[old.length - 1 - suffix] == new[new.length - 1 - suffix]) suffix++
        val moved = if (caret >= old.length - suffix && caret > prefix) caret + new.length - old.length else caret
        return moved.coerceIn(0, new.length)
    }

    /** Rust: focus the new inline rename field and open the Android keyboard. */
    @Suppress("unused") // called through JNI
    fun focusField(key: Int) {
        runOnUiThread {
            val field = fields[key] ?: return@runOnUiThread
            field.post {
                if (fields[key] === field && field.requestFocus()) {
                    field.setSelection(field.length())
                    getSystemService(InputMethodManager::class.java)?.showSoftInput(field, InputMethodManager.SHOW_IMPLICIT)
                }
            }
        }
    }

    /** Rust: the field isn't drawn any more. */
    @Suppress("unused") // called through JNI
    fun removeField(key: Int) {
        runOnUiThread {
            val field = fields.remove(key) ?: return@runOnUiThread
            fieldAccent.remove(field)
            if (field.hasFocus()) {
                getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(field.windowToken, 0)
            }
            fieldLayer.removeView(field)
        }
    }

    /** The native TextView over conversation text (see [NaronTextOverlay], font parity). */
    private val textOverlay by lazy {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) NaronTextOverlay(this, fieldLayer, interTypeface, groteskTypeface, monoTypeface) else null
    }

    /** Rust: whether [updateTextOverlay] works here (Android 9+). */
    @Suppress("unused") // called through JNI
    fun hasTextOverlay(): Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P

    /** Rust: show or move the selectable copy of one conversation text block. */
    @Suppress("unused", "NewApi") // called through JNI; textOverlay is null below Android 9
    fun updateTextOverlay(
        left: Int, top: Int, width: Int, visibleTop: Int, visibleBottom: Int, pressX: Int, pressY: Int,
        text: String, runs: IntArray, lineHeight: Int, accent: Int, systemFont: Boolean,
    ) {
        textOverlay?.update(left, top, width, visibleTop, visibleBottom, pressX, pressY, text, runs, lineHeight, accent, systemFont)
    }

    @Suppress("unused", "NewApi") // called through JNI
    fun removeTextOverlay() {
        textOverlay?.remove()
    }

    /** Rust: encrypt an API key with AndroidKeyStore AES-256-GCM before saving settings.json; null if that fails. */
    @Suppress("unused") // called through JNI
    fun encryptSecret(plain: String): String? = KeystoreCrypto.encrypt(plain)

    /** Rust: decrypt an API key read from settings.json (legacy plaintext passes through). */
    @Suppress("unused") // called through JNI
    fun decryptSecret(value: String): String = KeystoreCrypto.decrypt(value)

    /** Rust: restart under another launcher icon (an id of `RestartActivity.ALIASES`). */
    @Suppress("unused") // called through JNI
    fun setLauncherIcon(iconId: String): Boolean =
        runCatching { RestartActivity.switchIcon(this, iconId) }.isSuccess

    /** Rust: the id of the launcher icon shown now, or "". */
    @Suppress("unused") // called through JNI
    fun launcherIcon(): String = runCatching { RestartActivity.shownIcon(this) }.getOrNull().orEmpty()

    /**
     * The Rust event loop can only be created once per process: a process kept alive after its
     * activity is gone would open a blank app the next time.
     */
    override fun onDestroy() {
        super.onDestroy()
        Process.killProcess(Process.myPid())
    }

    /**
     * GameActivity always draws edge-to-edge (the backdrop fills the screen, under the system
     * bars). The UI itself keeps out of the system bars, display cutout and soft keyboard.
     */
    override fun onApplyWindowInsets(v: View, insets: WindowInsetsCompat): WindowInsetsCompat {
        val result = super.onApplyWindowInsets(v, insets)
        val types = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        val i = insets.getInsetsIgnoringVisibility(types)
        val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
        nativeOnInsets(i.left, i.top, i.right, i.bottom, keyboard.bottom)
        return result
    }
}
