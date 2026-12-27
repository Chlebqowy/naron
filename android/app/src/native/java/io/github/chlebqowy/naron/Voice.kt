package io.github.chlebqowy.naron

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.icu.util.ULocale
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.ModelDownloadListener
import android.speech.RecognitionListener
import android.speech.RecognitionSupport
import android.speech.RecognitionSupportCallback
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.util.Log
import android.view.textclassifier.TextClassificationManager
import android.view.textclassifier.TextLanguage
import androidx.annotation.RequiresApi
import java.util.Locale
import java.util.concurrent.Executors
import kotlin.concurrent.thread

/**
 * Speech in and out with what the phone already has: its [SpeechRecognizer] (the on-device one
 * where Android offers it) and its [TextToSpeech] engine. Nothing is bundled, and nothing runs until
 * the microphone or the loudspeaker is tapped; a missing language is then installed by the phone's
 * own speech service. When the linked computer does the work, this only records ([record]) and
 * plays ([play]). What happens goes to Rust (`android-egui/src/voice.rs`) through [nativeVoice];
 * [HandsFree] uses the same object.
 */
object Voice {
    init {
        System.loadLibrary("naron_egui")
    }

    // Rust: `voice::Event::from_native`.
    private const val READY = 0
    private const val LEVEL = 1
    private const val PARTIAL = 2
    private const val FINAL = 3
    private const val HEARD_NOTHING = 4
    private const val LISTEN_FAILED = 5
    private const val SPEAKING = 6
    private const val SPOKEN = 7
    private const val SPEAK_FAILED = 8
    /** One `tag\t1 (installed) or 0\tname` per line. */
    private const val LANGUAGES = 9
    private const val NOTICE = 10
    /** The language being listened for. */
    private const val USING = 11
    /** One sentence or sound is over. */
    private const val SAID = 12
    /** [record] ended. */
    private const val RECORDED = 13

    @JvmStatic private external fun nativeVoice(kind: Int, text: String, level: Float)

    /** 16 kHz mono 16-bit sound of the microphone, for the linked computer. */
    @JvmStatic private external fun nativeSound(pcm: ByteArray)

    private val main = Handler(Looper.getMainLooper())

    // ---- listening ----

    private var recognizer: SpeechRecognizer? = null
    /**
     * Ways to ask, best first; a refused language moves on to the next and stays there. Without
     * a language the recogniser uses its own setting (a phone's region may be one it doesn't know).
     */
    private enum class Way(val local: Boolean, val language: Boolean) {
        LOCAL(true, true), LOCAL_DEFAULT(true, false), SERVICE(false, true), SERVICE_DEFAULT(false, false)
    }
    private var way = Way.LOCAL
    /** Answers of an older recogniser are ignored. */
    private var listenId = 0

    fun canListen(context: Context): Boolean = SpeechRecognizer.isRecognitionAvailable(context) || onDevice(context)

    fun mayListen(context: Context): Boolean =
        context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private fun onDevice(context: Context): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)

    /** Reports that listening can't start, for [why]. */
    fun refuse(why: String) = nativeVoice(LISTEN_FAILED, why, 0f)

    // ---- which language ----

    private fun prefs(context: Context) = context.getSharedPreferences("voice", Context.MODE_PRIVATE)

    /** The chosen language, or the phone's. */
    private fun wanted(context: Context): Locale =
        prefs(context).getString("language", "").orEmpty().let { if (it.isEmpty()) Locale.getDefault() else Locale.forLanguageTag(it) }

    /** The model that answers to [wanted], once it is known to be installed. */
    private var resolved: Pair<String, String>? = null

    /** Remembers [tag] (empty: the phone's language); [install] fetches it now if it is missing. */
    fun setLanguage(context: Context, tag: String, install: Boolean) {
        val app = context.applicationContext
        prefs(app).edit().putString("language", tag).apply()
        main.post {
            release()
            resolved = null
            way = Way.LOCAL
            if (install) prepare(app) { nativeVoice(NOTICE, "", 0f); languages(app) }
        }
    }

    /** Reports the languages there are ([LANGUAGES]). */
    fun languages(context: Context) {
        val app = context.applicationContext
        main.post {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !onDevice(app) || recognizer != null) return@post
            val made = SpeechRecognizer.createOnDeviceSpeechRecognizer(app)
            support(app, made) { made.destroy() }
        }
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun support(context: Context, from: SpeechRecognizer, done: (RecognitionSupport?) -> Unit) {
        var open = true
        fun finish(found: RecognitionSupport?) {
            if (!open) return
            open = false
            if (found != null) nativeVoice(LANGUAGES, listed(found), 0f)
            done(found)
        }
        main.postDelayed({ finish(null) }, 3000)
        val callback = object : RecognitionSupportCallback {
            override fun onSupportResult(support: RecognitionSupport) = finish(support)
            override fun onError(error: Int) = finish(null)
        }
        runCatching { from.checkRecognitionSupport(request(context, null), context.mainExecutor, callback) }.onFailure { finish(null) }
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun listed(found: RecognitionSupport): String {
        val installed = found.installedOnDeviceLanguages.toSet()
        return (installed + found.pendingOnDeviceLanguages + found.supportedOnDeviceLanguages)
            .map { Triple(it, it in installed, Locale.forLanguageTag(it).let { l -> l.getDisplayName(l).replaceFirstChar(Char::titlecase) }) }
            .sortedBy { it.third }
            .joinToString("\n") { (tag, here, name) -> "$tag\t${if (here) 1 else 0}\t$name" }
    }

    /** "cmn-Hans-CN" and "zh-CN" are the same language. */
    private fun language(tag: String): String = Locale.forLanguageTag(tag).language.let { if (it == "cmn") "zh" else it }

    /**
     * The one of [tags] that fits [locale] best: itself, the region the language is most spoken in
     * (a phone may be set to one no speech model knows, like English in Myanmar), or any region.
     */
    private fun match(locale: Locale, tags: Collection<String>): String? {
        val same = tags.filter { language(it) == language(locale.toLanguageTag()) }
        val likely = ULocale.addLikelySubtags(ULocale(locale.language)).country
        return same.find { it.equals(locale.toLanguageTag(), true) }
            ?: same.find { Locale.forLanguageTag(it).country == locale.country }
            ?: same.find { Locale.forLanguageTag(it).country == likely }
            ?: same.firstOrNull()
    }

    /**
     * Calls [then] once the wanted language can be recognised on the phone, installing its model
     * first if need be, or once it is clear that it can't be ([way] then says what to use).
     */
    private fun prepare(context: Context, then: () -> Unit) {
        val locale = wanted(context)
        val key = locale.toLanguageTag()
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !way.local || !onDevice(context) || resolved?.first == key) return then()
        val id = ++listenId
        val made = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        recognizer = made
        fun go(tag: String?, next: Way) {
            if (id != listenId) return
            release()
            if (tag != null) resolved = key to tag
            way = next
            then()
        }
        support(context, made) { found ->
            if (id != listenId) return@support
            if (found == null) return@support go(null, way)
            val installed = found.installedOnDeviceLanguages
            // An installed region is as good as another, unless exactly this one was chosen.
            val exact = prefs(context).getString("language", "") == key
            val here = match(locale, installed)
            if (here != null && (!exact || here.equals(key, true))) return@support go(here, Way.LOCAL)
            val online = if (SpeechRecognizer.isRecognitionAvailable(context)) match(locale, found.onlineLanguages) else null
            val missing = match(locale, found.supportedOnDeviceLanguages + found.pendingOnDeviceLanguages)
                ?: return@support go(here ?: online, if (here != null) Way.LOCAL else Way.SERVICE)
            install(context, made, missing, id) { ok ->
                if (ok) go(missing, Way.LOCAL) else go(here ?: online, if (here != null) Way.LOCAL else Way.SERVICE)
            }
        }
    }

    /** The phone's speech service downloads the model of [tag]. */
    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun install(context: Context, with: SpeechRecognizer, tag: String, id: Int, done: (Boolean) -> Unit) {
        val name = Locale.forLanguageTag(tag).displayLanguage
        fun notice(text: String) { if (id == listenId) nativeVoice(NOTICE, text, 0f) }
        notice("Installing $name speech…")
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // Android 13 doesn't tell when it is done: ask now and then, for two minutes.
            runCatching { with.triggerModelDownload(request(context, tag)) }.onFailure { return done(false) }
            fun poll(left: Int) {
                if (id != listenId) return
                if (left == 0) return done(false)
                main.postDelayed({
                    if (id == listenId) support(context, with) { if (it != null && tag in it.installedOnDeviceLanguages) done(true) else poll(left - 1) }
                }, 4000)
            }
            return poll(30)
        }
        val listener = object : ModelDownloadListener {
            override fun onProgress(completedPercent: Int) = notice("Installing $name speech… $completedPercent%")
            override fun onSuccess() = done(true)
            // Android waits for a better moment (Wi-Fi, say); the service does without until then.
            override fun onScheduled() = done(false)
            override fun onError(error: Int) = done(false)
        }
        runCatching { with.triggerModelDownload(request(context, tag), context.mainExecutor, listener) }.onFailure { done(false) }
    }

    private fun request(context: Context, language: String?) = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
        putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
        if (language != null) putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
        putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, context.packageName)
        putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        // Room to think in the middle of a sentence; not every recogniser honours it.
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, if (carMode) 1100L else 2200L)
        putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, if (carMode) 850L else 1600L)
    }

    // ---- recognising ----

    /** Another microphone than the phone's, while one is listened to. */
    private var source: (() -> CarMicrophone.Sound)? = null
    private var sound: CarMicrophone.Sound? = null
    private var retries = 0

    var waitingForWake = false
        private set(value) {
            field = value
            HandsFree.car?.update()
        }
    private var carMode = false

    private fun listenForWake(context: Context) {
        if (!onDevice(context)) {
            waitingForWake = false
            return refuse("Wake listening needs on-device speech recognition")
        }
        waitingForWake = true
        retries = 0
        val token = listenId
        main.postDelayed({ if (token == listenId && waitingForWake) start(context) }, 300)
    }

    /** Listens for one stretch of speech, with the phone's microphone or [from] another. */
    fun listen(context: Context, carMode: Boolean = false, from: (() -> CarMicrophone.Sound)? = null) {
        val app = context.applicationContext
        main.post {
            release()
            hush()
            waitingForWake = false
            Voice.carMode = carMode
            source = from
            retries = 0
            prepare(app) { start(app) }
        }
    }

    private fun start(context: Context) {
        if (way.local && !onDevice(context)) way = Way.SERVICE
        val asked = if (waitingForWake) Way.LOCAL else way
        val tag = resolved?.takeIf { it.first == wanted(context).toLanguageTag() }?.second ?: wanted(context).toLanguageTag()
        val id = ++listenId
        try {
            val made = if (asked.local && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            } else {
                SpeechRecognizer.createSpeechRecognizer(context)
            }
            recognizer = made
            made.setRecognitionListener(Listener(context, id))
            made.startListening(request(context, if (asked.language) tag else null).also(::hearSource))
            nativeVoice(USING, if (asked.language) tag else "", 0f)
        } catch (e: Exception) {
            release()
            waitingForWake = false
            nativeVoice(LISTEN_FAILED, e.message ?: "The speech recogniser didn't start", 0f)
        }
    }

    /** Lets the recogniser hear [source] instead of the phone's microphone. */
    private fun hearSource(request: Intent) {
        val from = source ?: return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        val opened = from().also { sound = it }
        request.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, opened.fd)
        request.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
        request.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
        request.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, RATE)
    }

    /** Ends listening: with the text so far, or dropping it. */
    fun stopListening(keep: Boolean) {
        recording = false
        main.post { if (keep && !waitingForWake) recognizer?.stopListening() else { waitingForWake = false; release() } }
    }

    @Volatile private var recording = false

    /** Records for the linked computer until [stopListening]; the sound goes to [nativeSound]. */
    @SuppressLint("MissingPermission") // EguiActivity asks for it first
    fun record() {
        main.post {
            release()
            hush()
            recording = true
            thread(name = "naron-microphone") {
                val chunk = ByteArray(RATE / 20) // 25 ms
                val space = maxOf(AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT), chunk.size * 16)
                val made = runCatching {
                    AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, space)
                }.getOrNull()
                if (made?.state != AudioRecord.STATE_INITIALIZED) {
                    made?.release()
                    recording = false
                    refuse("The microphone is in use or unavailable")
                    return@thread
                }
                try {
                    made.startRecording()
                    nativeVoice(READY, "", 0f)
                    while (recording) {
                        val read = made.read(chunk, 0, chunk.size)
                        if (read < 0) {
                            refuse("The microphone stopped working")
                            break
                        }
                        if (read > 0) nativeSound(chunk.copyOf(read))
                    }
                    made.stop()
                } catch (e: IllegalStateException) {
                    refuse("The microphone is in use or unavailable")
                } finally {
                    recording = false
                    made.release()
                    nativeVoice(RECORDED, "", 0f)
                }
            }
        }
    }

    private fun release() {
        listenId++
        recognizer?.runCatching { destroy() }
        recognizer = null
        sound?.close()
        sound = null
    }

    private const val RATE = 16000

    private class Listener(val context: Context, val id: Int) : RecognitionListener {
        private fun current() = id == listenId

        private fun best(results: Bundle?) =
            results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()

        override fun onReadyForSpeech(params: Bundle?) {
            if (current()) nativeVoice(READY, "", 0f)
        }

        override fun onBeginningOfSpeech() {}

        /** About -2 dB (silence) to 10 dB (loud), as Google's recogniser reports it. */
        override fun onRmsChanged(rmsdB: Float) {
            if (current() && carMode && !waitingForWake) CarWave.push(((rmsdB + 2f) / 12f).coerceIn(0f, 1f))
            if (current() && !waitingForWake) nativeVoice(LEVEL, "", ((rmsdB + 2f) / 12f).coerceIn(0f, 1f))
        }

        override fun onBufferReceived(buffer: ByteArray?) {}
        override fun onEndOfSpeech() {}

        override fun onPartialResults(partialResults: Bundle?) {
            val text = best(partialResults)
            if (current() && !waitingForWake && text.isNotEmpty()) nativeVoice(PARTIAL, text, 0f)
        }

        override fun onResults(results: Bundle?) {
            if (!current()) return
            release()
            val text = best(results)
            if (carMode) {
                val words = text.lowercase().trim().trimEnd('.', '?', '!', ',')
                if (waitingForWake) {
                    if (words != "hey naron") return listenForWake(context)
                    waitingForWake = false
                    retries = 0
                    start(context)
                    return
                }
                if (words == "wait for hey naron") return listenForWake(context)
            }
            nativeVoice(if (text.isEmpty()) HEARD_NOTHING else FINAL, text, 0f)
        }

        override fun onError(error: Int) {
            if (!current()) return
            release()
            if (waitingForWake) {
                if (error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) return listenForWake(context)
                waitingForWake = false
                return refuse(reason(error))
            }
            // 12 and 13: the language isn't supported, or its model isn't downloaded (Android 12+).
            if (error == 12 || error == 13) resolved = null
            val next = Way.entries.getOrNull(way.ordinal + 1)
            if ((error == 12 || error == 13) && next != null && (next.local || SpeechRecognizer.isRecognitionAvailable(context))) {
                way = next
                start(context)
                return
            }
            // The service was busy closing the last recogniser (11: it hung up): a moment later it works.
            if (error in listOf(SpeechRecognizer.ERROR_CLIENT, SpeechRecognizer.ERROR_RECOGNIZER_BUSY, 11) && retries < 3) {
                retries++
                val again = listenId
                main.postDelayed({ if (again == listenId) start(context) }, 400L * retries)
                return
            }
            Log.w("Naron", "speech recognition failed: $error ($way)")
            when (error) {
                SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> nativeVoice(HEARD_NOTHING, "", 0f)
                else -> nativeVoice(LISTEN_FAILED, reason(error), 0f)
            }
        }

        override fun onEvent(eventType: Int, params: Bundle?) {}
    }

    private fun reason(error: Int): String = when (error) {
        SpeechRecognizer.ERROR_AUDIO -> "The microphone is in use or unavailable"
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "Naron or the speech service may not use the microphone"
        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT, SpeechRecognizer.ERROR_SERVER ->
            "The phone's speech service needs a connection, or an offline language pack"
        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "The speech service is busy. Try again"
        12, 13 -> "The speech service doesn't know the chosen language"
        else -> "The speech service failed (error $error)"
    }

    // ---- speaking ----

    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private val waiting = ArrayDeque<String>()
    private var pending = 0
    private var utterance = 0
    /** Plays what the linked computer said, one sound after the other. */
    private val player = Executors.newSingleThreadExecutor()
    /** Language detection may not run on the main thread, and must keep the sentences in order. */
    private val worker = Executors.newSingleThreadExecutor()
    @Volatile private var spokenEpoch = 0

    private val speech = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_ASSISTANT)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK).setAudioAttributes(speech).build()
    private var audio: AudioManager? = null

    /** Speaks [text] after what is already queued. */
    fun speak(context: Context, text: String) {
        val app = context.applicationContext
        main.post {
            audio = app.getSystemService(AudioManager::class.java)
            pending++
            if (ttsReady) {
                say(app, text)
                return@post
            }
            waiting.add(text)
            if (tts != null) return@post
            tts = TextToSpeech(app) { status ->
                main.post {
                    if (status != TextToSpeech.SUCCESS) {
                        tts?.shutdown()
                        tts = null
                        waiting.clear()
                        pending = 0
                        nativeVoice(SPEAK_FAILED, "This phone has no working text-to-speech engine", 0f)
                        return@post
                    }
                    ttsReady = true
                    tts?.setAudioAttributes(speech)
                    tts?.setOnUtteranceProgressListener(Progress)
                    while (waiting.isNotEmpty()) say(app, waiting.removeFirst())
                }
            }
        }
    }

    /** Plays 16-bit mono [pcm] after what is already queued. */
    fun play(context: Context, pcm: ByteArray, rate: Int) {
        val app = context.applicationContext
        main.post {
            audio = app.getSystemService(AudioManager::class.java)
            pending++
            val epoch = spokenEpoch
            player.execute {
                runCatching { sound(pcm, rate, epoch) }
                main.post { finished(epoch) }
            }
        }
    }

    private fun sound(pcm: ByteArray, rate: Int, epoch: Int) {
        if (epoch != spokenEpoch || pcm.size < 2) return
        val format = AudioFormat.Builder().setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()
        val space = maxOf(AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT), rate / 5 * 2)
        val track = AudioTrack.Builder().setAudioAttributes(speech).setAudioFormat(format).setBufferSizeInBytes(space).build()
        try {
            audio?.requestAudioFocus(focus)
            track.play()
            main.post { if (epoch == spokenEpoch) nativeVoice(SPEAKING, "", 0f) }
            var at = 0
            while (at < pcm.size && epoch == spokenEpoch) {
                val wrote = track.write(pcm, at, minOf(pcm.size - at, rate / 10 * 2))
                if (wrote <= 0) return
                at += wrote
            }
            // `stop` plays out what is buffered; it has to be waited for.
            track.stop()
            val until = SystemClock.uptimeMillis() + 1000
            while (epoch == spokenEpoch && track.playbackHeadPosition < pcm.size / 2 && SystemClock.uptimeMillis() < until) Thread.sleep(20)
        } finally {
            track.release()
        }
    }

    /** Stops speaking and forgets what was queued. */
    fun silence() {
        main.post { hush() }
    }

    private fun hush() {
        spokenEpoch++
        waiting.clear()
        if (pending == 0) return
        pending = 0
        tts?.stop()
        audio?.abandonAudioFocusRequest(focus)
        nativeVoice(SPOKEN, "", 0f)
    }

    private fun say(context: Context, text: String) {
        val epoch = spokenEpoch
        worker.execute {
            val language = languageOf(context, text)
            main.post {
                val engine = tts
                if (engine == null || epoch != spokenEpoch) return@post
                if (language != null && language.language != engine.voice?.locale?.language &&
                    engine.isLanguageAvailable(language) != TextToSpeech.LANG_NOT_SUPPORTED
                ) {
                    // Asking for a voice that isn't there makes the engine fetch it for next time.
                    engine.language = language
                }
                audio?.requestAudioFocus(focus)
                if (engine.speak(text, TextToSpeech.QUEUE_ADD, null, "$epoch/${utterance++}") != TextToSpeech.SUCCESS) finished(epoch)
            }
        }
    }

    /** What [text] is written in, so that an English reply isn't read with, say, Polish rules. */
    private fun languageOf(context: Context, text: String): Locale? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
        return runCatching {
            val classifier = context.getSystemService(TextClassificationManager::class.java).textClassifier
            val found = classifier.detectLanguage(TextLanguage.Request.Builder(text).build())
            if (found.localeHypothesisCount == 0) return null
            val best = found.getLocale(0)
            if (found.getConfidenceScore(best) < 0.8f) null else Locale.forLanguageTag(best.toLanguageTag())
        }.getOrNull()
    }

    private fun finished(epoch: Int) {
        if (epoch != spokenEpoch || pending == 0) return
        nativeVoice(SAID, "", 0f)
        if (--pending == 0) {
            audio?.abandonAudioFocusRequest(focus)
            nativeVoice(SPOKEN, "", 0f)
        }
    }

    private object Progress : UtteranceProgressListener() {
        private fun epoch(id: String?) = id?.substringBefore('/')?.toIntOrNull() ?: -1

        override fun onStart(id: String?) {
            main.post { if (epoch(id) == spokenEpoch) nativeVoice(SPEAKING, "", 0f) }
        }

        override fun onDone(id: String?) {
            main.post { finished(epoch(id)) }
        }

        @Deprecated("Deprecated in Java")
        override fun onError(id: String?) {
            main.post { finished(epoch(id)) }
        }
    }
}
