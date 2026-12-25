package io.github.chlebqowy.naron

import android.app.Activity
import android.app.ActivityManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Process

/**
 * Reopens the native app after a resource change or launcher icon switch. Disabling the alias a task was started from
 * makes Android remove that task, so this runs in a process of its own (`:restart`): it ends the
 * app, switches the aliases and starts it again under the new one.
 */
class RestartActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val target = intent.getStringExtra(EXTRA_ALIAS)
        val pid = intent.getIntExtra(EXTRA_PID, 0)
        if (intent.action == RECREATE && pid > 0) {
            Process.killProcess(pid)
            startActivity(Intent.makeRestartActivityTask(ComponentName(this, EguiActivity::class.java)))
        } else if (target != null && target in ALIASES.values) {
            if (pid > 0) Process.killProcess(pid)
            // The old task is rooted in the old alias: reused, it would be removed again the
            // moment that alias is disabled.
            getSystemService(ActivityManager::class.java).appTasks
                .filter { it.taskInfo.baseIntent.component?.className != javaClass.name }
                .forEach { it.finishAndRemoveTask() }
            // The chosen alias first, so there is always a launcher entry.
            enable(target, true)
            ALIASES.values.filter { it != target }.forEach { enable(it, false) }
            startActivity(Intent.makeRestartActivityTask(ComponentName(packageName, target)))
        }
        finish()
        Process.killProcess(Process.myPid())
    }

    private fun enable(alias: String, on: Boolean) {
        packageManager.setComponentEnabledSetting(
            ComponentName(packageName, alias),
            if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
    }

    companion object {
        private const val RECREATE = "io.github.chlebqowy.naron.RECREATE"
        private const val EXTRA_ALIAS = "alias"
        private const val EXTRA_PID = "pid"
        private val ALIASES = mapOf(
            "testing" to "io.github.chlebqowy.naron.LauncherTesting",
            "claude" to "io.github.chlebqowy.naron.LauncherClaude",
            "agy" to "io.github.chlebqowy.naron.LauncherAgy",
            "codex" to "io.github.chlebqowy.naron.LauncherCodex",
            "kimi" to "io.github.chlebqowy.naron.LauncherKimi",
            "local" to "io.github.chlebqowy.naron.LauncherLocal",
        )

        private fun restartIntent(context: Context) =
            Intent(context, RestartActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                .putExtra(EXTRA_PID, Process.myPid())

        fun recreateNativeApp(context: Context) {
            context.startActivity(restartIntent(context).setAction(RECREATE))
        }

        /**
         * The launcher icon shown now. An update can add one that is on by default next to the
         * chosen one: then the one [activity] was opened from stays, else the chosen one.
         */
        fun shownIcon(activity: Activity): String? {
            val pm = activity.packageManager
            val state = ALIASES.mapValues { (_, name) -> pm.getComponentEnabledSetting(ComponentName(activity.packageName, name)) }
            val shown = ALIASES.keys.filter { id ->
                when (state[id]) {
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
                    PackageManager.COMPONENT_ENABLED_STATE_DEFAULT ->
                        pm.getActivityInfo(ComponentName(activity.packageName, ALIASES.getValue(id)), PackageManager.MATCH_DISABLED_COMPONENTS).enabled
                    else -> false
                }
            }
            val keep = shown.find { ALIASES[it] == activity.intent?.component?.className }
                ?: shown.find { state[it] == PackageManager.COMPONENT_ENABLED_STATE_ENABLED }
                ?: shown.firstOrNull()
            for (id in shown - setOfNotNull(keep)) {
                pm.setComponentEnabledSetting(
                    ComponentName(activity.packageName, ALIASES.getValue(id)),
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    PackageManager.DONT_KILL_APP,
                )
            }
            return keep
        }

        /** Restarts the calling app under the launcher icon [iconId]. */
        fun switchIcon(context: Context, iconId: String) {
            context.startActivity(
                restartIntent(context).putExtra(EXTRA_ALIAS, ALIASES[iconId] ?: ALIASES.getValue("claude")),
            )
        }
    }
}
