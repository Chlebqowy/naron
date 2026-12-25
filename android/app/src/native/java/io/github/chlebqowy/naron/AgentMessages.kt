package io.github.chlebqowy.naron

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat

/**
 * An agent's news as a message notification: it can be answered from the shade, a watch, or by
 * voice in Android Auto, which reads it aloud and never shows its text while driving.
 */
object AgentMessages {
    private const val CHANNEL = "naron_agent_events"
    const val REPLY_KEY = "reply"

    fun ensureChannel(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(CHANNEL) != null) return
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Agent alerts", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Alerts when an agent finishes, asks a question, or needs approval"
            },
        )
    }

    /** Naron is on screen. Drive mode's own notification stays. */
    fun clear(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        manager.activeNotifications.filter { it.notification.channelId == CHANNEL }.forEach { manager.cancel(it.tag, it.id) }
    }

    fun allowed(context: Context): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java)
        if (manager != null && !manager.areNotificationsEnabled()) return false
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
    }

    /** [answer]: what the user just replied, shown under the message it answers. */
    fun show(context: Context, id: Int, title: String, body: String, session: String, answer: String? = null) {
        if (!allowed(context)) return
        runCatching {
            ensureChannel(context)
            val open = PendingIntent.getActivity(
                context,
                id,
                Intent(context, EguiActivity::class.java).setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val now = System.currentTimeMillis()
            val style = NotificationCompat.MessagingStyle(Person.Builder().setName("You").build())
                .addMessage(body, now, Person.Builder().setName(title).setKey(session).setBot(true).build())
            answer?.let { style.addMessage(it, now, null as Person?) }
            val note = NotificationCompat.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_launcher_foreground)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(style)
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                .setContentIntent(open)
                .setOnlyAlertOnce(answer != null)
                .setAutoCancel(true)
            if (session.isNotEmpty()) {
                note.addAction(replyAction(context, id, title, body, session))
                note.addInvisibleAction(
                    NotificationCompat.Action.Builder(0, "Mark as read", handler(context, MessageReceiver.READ, id, title, body, session, PendingIntent.FLAG_IMMUTABLE))
                        .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ)
                        .setShowsUserInterface(false)
                        .build(),
                )
            }
            context.getSystemService(NotificationManager::class.java)?.notify(id, note.build())
        }
    }

    private fun replyAction(context: Context, id: Int, title: String, body: String, session: String): NotificationCompat.Action {
        // Android fills in the reply, so this one has to be mutable (it names its receiver).
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return NotificationCompat.Action.Builder(0, "Reply", handler(context, MessageReceiver.REPLY, id, title, body, session, mutable))
            .addRemoteInput(RemoteInput.Builder(REPLY_KEY).setLabel("Reply, or say approve, deny, stop").build())
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
            .setShowsUserInterface(false)
            .build()
    }

    private fun handler(context: Context, action: String, id: Int, title: String, body: String, session: String, flag: Int): PendingIntent =
        PendingIntent.getBroadcast(
            context,
            id,
            Intent(context, MessageReceiver::class.java).setAction(action)
                .putExtra("id", id).putExtra("title", title).putExtra("body", body).putExtra("session", session),
            PendingIntent.FLAG_UPDATE_CURRENT or flag,
        )
}

/** Answers from a message notification (not exported: only our own PendingIntents get here). */
class MessageReceiver : BroadcastReceiver() {
    companion object {
        const val REPLY = "io.github.chlebqowy.naron.REPLY"
        const val READ = "io.github.chlebqowy.naron.READ"

        init {
            System.loadLibrary("naron_egui")
        }

        /** Rust `notify::reply`: false if the bridge can't be reached from here. */
        @JvmStatic private external fun nativeReply(session: String, text: String): Boolean
    }

    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getIntExtra("id", 0)
        if (intent.action == READ) {
            context.getSystemService(NotificationManager::class.java)?.cancel(id)
            return
        }
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(AgentMessages.REPLY_KEY)?.toString()?.trim().orEmpty()
        val title = intent.getStringExtra("title").orEmpty()
        val body = intent.getStringExtra("body").orEmpty()
        val session = intent.getStringExtra("session").orEmpty()
        if (text.isEmpty()) return
        val pending = goAsync()
        Thread {
            // Posting it again also ends the "sending" state Android shows on the reply.
            if (nativeReply(session, text)) {
                AgentMessages.show(context, id, title, body, session, text)
            } else {
                AgentMessages.show(context, id, title, "Your reply wasn't sent. Open Naron and try again.", session)
            }
            pending.finish()
        }.start()
    }
}
