package io.github.chlebqowy.naron

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap

/**
 * Answers from Termux's RUN_COMMAND service, kept until Rust takes them (`EguiActivity.takeTermuxResult`).
 * Termux fills the PendingIntent's extras itself, so the intent is mutable and explicit to this app.
 */
object TermuxResults {
    private const val ACTION = "io.github.chlebqowy.naron.TERMUX_RESULT"
    private const val EXTRA_ID = "id"
    private val results = ConcurrentHashMap<Int, String>()

    /** Runs [script] in Termux; the result is kept under [id]. False if the command couldn't be sent. */
    fun run(ctx: Context, id: Int, script: String): Boolean {
        results.remove(id)
        val intent = Intent(ctx, TermuxResultReceiver::class.java).setAction(ACTION).putExtra(EXTRA_ID, id)
        val pending = PendingIntent.getBroadcast(
            ctx, id, intent, PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Termux.runForResult(ctx, script, pending)
    }

    /** The JSON result for [id] ({exit, err, errmsg, stdout, stderr}), once; or null if none yet. */
    fun take(id: Int): String? = results.remove(id)

    fun put(id: Int, json: String) {
        results[id] = json
    }
}

class TermuxResultReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getIntExtra("id", -1)
        if (id < 0) return
        val bundle = intent.getBundleExtra("result")
        val json = JSONObject()
        // Termux's own error code (err) is 0 when it ran the command; exitCode is the command's.
        json.put("exit", bundle?.getInt("exitCode", -1) ?: -1)
        json.put("err", if (bundle == null) -1 else bundle.getInt("err", 0))
        json.put("errmsg", bundle?.getString("errmsg") ?: "")
        json.put("stdout", bundle?.getString("stdout") ?: "")
        json.put("stderr", bundle?.getString("stderr") ?: "")
        TermuxResults.put(id, json.toString())
    }
}
