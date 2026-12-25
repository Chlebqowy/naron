package io.github.chlebqowy.naron

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.view.textclassifier.TextClassificationManager
import android.view.textclassifier.TextLanguage
import java.util.Locale
import java.util.concurrent.Executors

/**
 * Speech in and out with what the phone already has: its [SpeechRecognizer] (the on-device one
 * where Android offers it) and its [TextToSpeech] engine. Nothing is bundled or downloaded, and
 * nothing runs until the microphone or the loudspeaker is tapped. What happens goes to Rust
 * (`android-egui/src/voice.rs`) through [nativeVoice]; [CarService] uses the same object.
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

    @JvmStatic private external fun nativeVoice(kind: Int, text: String, level: Float)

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

    /** Listens for one stretch of speech. */
    fun listen(context: Context) {
        main.post {
            release()
            hush()
            start(context.applicationContext)
        }
    }

    private fun start(context: Context) {
        if (way.local && !onDevice(context)) way = Way.SERVICE
        val asked = way
        val id = ++listenId
        try {
            val made = if (asked.local && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            } else {
                SpeechRecognizer.createSpeechRecognizer(context)
            }
            recognizer = made
            made.setRecognitionListener(Listener(context, id))
            made.startListening(
                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                    putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                    if (asked.language) putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
                    putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, context.packageName)
                    putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                    putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
                    // Room to think in the middle of a sentence; not every recogniser honours it.
                    putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, 2200L)
                    putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, 1600L)
                },
            )
        } catch (e: Exception) {
            release()
            nativeVoice(LISTEN_FAILED, e.message ?: "The speech recogniser didn't start", 0f)
        }
    }

    /** Ends listening: with the text so far, or dropping it. */
    fun stopListening(keep: Boolean) {
        main.post { if (keep) recognizer?.stopListening() else release() }
    }

    private fun release() {
        listenId++
        recognizer?.runCatching { destroy() }
        recognizer = null
    }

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
            if (current()) nativeVoice(LEVEL, "", ((rmsdB + 2f) / 12f).coerceIn(0f, 1f))
        }

        override fun onBufferReceived(buffer: ByteArray?) {}
        override fun onEndOfSpeech() {}

        override fun onPartialResults(partialResults: Bundle?) {
            val text = best(partialResults)
            if (current() && text.isNotEmpty()) nativeVoice(PARTIAL, text, 0f)
        }

        override fun onResults(results: Bundle?) {
            if (!current()) return
            release()
            val text = best(results)
            nativeVoice(if (text.isEmpty()) HEARD_NOTHING else FINAL, text, 0f)
        }

        override fun onError(error: Int) {
            if (!current()) return
            release()
            // 12 and 13: the language isn't supported, or its model isn't downloaded (Android 12+).
            val next = Way.entries.getOrNull(way.ordinal + 1)
            if ((error == 12 || error == 13) && next != null && (next.local || SpeechRecognizer.isRecognitionAvailable(context))) {
                way = next
                start(context)
                return
            }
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
        12, 13 -> "The speech service has no ${Locale.getDefault().displayLanguage} model"
        else -> "The speech service failed (error $error)"
    }

    // ---- speaking ----

    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private val waiting = ArrayDeque<String>()
    private var pending = 0
    private var utterance = 0
    /** Language detection may not run on the main thread, and must keep the sentences in order. */
    private val worker = Executors.newSingleThreadExecutor()
    private var spokenEpoch = 0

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
                    engine.isLanguageAvailable(language) >= TextToSpeech.LANG_AVAILABLE
                ) {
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
