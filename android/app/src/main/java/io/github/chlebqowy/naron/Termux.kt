package io.github.chlebqowy.naron

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler

/**
 * Termux control shared by both apps: the WebView app (`MainActivity.AndroidBridgeImpl`, for
 * `window.AndroidBridge`) and Naron (`EguiActivity`, called from Rust over JNI).
 *
 * Everything goes through Termux's `RUN_COMMAND` service, which needs the
 * `com.termux.permission.RUN_COMMAND` runtime grant for this app and
 * `allow-external-apps = true` in `~/.termux/termux.properties`.
 */
object Termux {
    const val PERMISSION_RUN = "com.termux.permission.RUN_COMMAND"
    private const val APP_ID = "io.github.chlebqowy.naron"
    private const val BASH = "/data/data/com.termux/files/usr/bin/bash"

    /**
     * `""` for Naron (and the legacy web app), `"testing"` for Naron Testing: a separate app that
     * gets its own folders, ports and commands in Termux, so it breaks nothing in Naron.
     */
    fun instance(ctx: Context): String = if (ctx.packageName == APP_ID || ctx.packageName == "$APP_ID.web") "" else "testing"

    /** The port of the same-device bridge listener of this app. */
    fun localPort(ctx: Context): Int = if (instance(ctx).isEmpty()) 8787 else 8797

    /**
     * Shell that sets `NARON_INSTANCE`, `NARON_HOME` (the launcher folder: `start-bridge.sh`, `bridge/`),
     * `NARON_LOCAL_PORT` and `NARON_APP_ID`. A new install lives in the XDG data folder
     * (`~/.local/share/naron/launcher`); one that already has its launcher in the folder the apps used
     * before (`~/.naron`) stays there. The folder is never mixed: the first of these that holds
     * `start-bridge.sh` is the one, so every command, script and the bridge agree. Keep in step with
     * `naron_resolve_home` in `bridge/naron-setup-lib.sh` and `launcherDir` in `bridge/storage.mjs`.
     */
    fun env(ctx: Context): String {
        val instance = instance(ctx)
        return "NARON_INSTANCE='$instance'; _n=\"naron\${NARON_INSTANCE:+-\$NARON_INSTANCE}\"; " +
            "case \"\${XDG_DATA_HOME:-}\" in /*) _x=\"\$XDG_DATA_HOME/\$_n/launcher\" ;; *) _x= ;; esac; NARON_HOME=; " +
            "for _d in \"\$_x\" \"\$HOME/.local/share/\$_n/launcher\" \"\$HOME/.\$_n\"; do " +
            "[ -n \"\$_d\" ] && [ -f \"\$_d/start-bridge.sh\" ] && { NARON_HOME=\$_d; break; }; done; " +
            "[ -n \"\$NARON_HOME\" ] || NARON_HOME=\"\${_x:-\$HOME/.local/share/\$_n/launcher}\"; " +
            "NARON_LOCAL_PORT=${localPort(ctx)}; NARON_APP_ID='${ctx.packageName}'; " +
            "export NARON_INSTANCE NARON_HOME NARON_LOCAL_PORT NARON_APP_ID; "
    }

    /** Starts the bridge (or, with [restart], restarts it); `--keep-alive` holds Termux's service. */
    fun startBridge(ctx: Context, restart: Boolean = false, token: String = ""): Boolean {
        val args = if (restart) arrayOf("--restart", "--keep-alive") else arrayOf("--keep-alive")
        // A 3.5 bundle omitted this import. That server cannot receive its own socket update.
        val helper = ctx.assets.open("bridge/codex-approval.mjs").use {
            android.util.Base64.encodeToString(it.readBytes(), android.util.Base64.NO_WRAP)
        }
        val repair = "d=\"\$NARON_HOME/bridge\"; f=\"\$d/codex-approval.mjs\"; " +
            "if [ -f \"\$d/server.mjs\" ] && [ ! -s \"\$f\" ]; then " +
            "printf %s '$helper' | base64 -d > \"\$f.\$\$\" && mv \"\$f.\$\$\" \"\$f\" || exit 1; fi; "
        return runScript(
            ctx,
            BASH,
            arrayOf("-c", env(ctx) + repair + "exec \"\$NARON_HOME/start-bridge.sh\" \"\$@\"", "naron-start") +
                if (isToken(token)) args + arrayOf("--local-token", token) else args,
        )
    }

    private fun isToken(token: String) = token.matches(Regex("[A-Za-z0-9._-]+"))

    /** Shell that leaves [token] where the bridge reads it, or nothing. */
    private fun saveToken(token: String) = if (!isToken(token)) "" else
        "D=\"\${XDG_STATE_HOME:-\$HOME/.local/state}/\$_n\"; " +
            "(umask 077; mkdir -p \"\$D\" && printf '%s\\n' '$token' > \"\$D/local.token\"); "

    /** Re-runs the installed termux-setup.sh (never a /sdcard staging copy: it can be stale). */
    fun runSetup(ctx: Context, token: String = ""): Boolean = runScript(
        ctx,
        BASH,
        arrayOf(
            "-lc",
            env(ctx) + saveToken(token) +
                "if [ -f \"\$NARON_HOME/bridge/termux-setup.sh\" ]; then bash \"\$NARON_HOME/bridge/termux-setup.sh\"; " +
                "else \"\$NARON_HOME/start-bridge.sh\" --restart; fi",
        ),
    )

    /** The bundled bridge's build tag (`assets/bridge/bridge-version.txt`), or "". */
    fun bundledBuildTag(ctx: Context): String = try {
        ctx.assets.open("bridge/bridge-version.txt").bufferedReader().use { it.readText().trim() }
    } catch (_: Exception) {
        ""
    }

    /**
     * First-time setup on a fresh Termux: there is no bridge in Termux yet, and Naron can't
     * write into Termux's private home. So the bundled bridge files travel inside the
     * RUN_COMMAND itself: a gzipped tar, base64-encoded, split into arguments below Linux's
     * 128 KiB per-argument limit (~85 KiB today). One visible Termux session unpacks them
     * with its built-in tar and runs termux-setup.sh.
     * (It used to serve them from a loopback server in Naron, but Android freezes Naron's
     * process once Termux is in front, so curl timed out.)
     * Returns false if the command couldn't be sent.
     */
    fun bootstrap(ctx: Context, token: String = ""): Boolean {
        val names = try {
            ctx.assets.list("bridge")?.filter { it.matches(Regex("[A-Za-z0-9._-]+")) } ?: emptyList()
        } catch (_: Exception) {
            emptyList()
        }
        if (names.isEmpty()) return false
        val payload = try {
            val bytes = java.io.ByteArrayOutputStream()
            java.util.zip.GZIPOutputStream(bytes).use { gz ->
                for (name in names) {
                    val data = ctx.assets.open("bridge/$name").use { it.readBytes() }
                    val exec = name.endsWith(".sh") || name.endsWith(".py") || name.endsWith(".mjs")
                    writeTarEntry(gz, name, data, if (exec) "755" else "644")
                }
                gz.write(ByteArray(1024)) // end-of-archive: two empty blocks
            }
            android.util.Base64.encodeToString(bytes.toByteArray(), android.util.Base64.NO_WRAP)
        } catch (_: Exception) {
            return false
        }
        // One intent can't carry the whole payload (Android rejects parcels around half a megabyte, and
        // strings cost two bytes a character), so it goes over in small background commands that each
        // write one part. The visible session waits for all of them, then unpacks.
        val parts = payload.chunked(60_000)
        val dir = "\$NARON_HOME/bootstrap-parts"
        val write = env(ctx) + "mkdir -p \"$dir\" && printf '%s' \"\$2\" > \"$dir/\$1.tmp\" && mv \"$dir/\$1.tmp\" \"$dir/\$1\""
        if (parts.indices.any { i ->
                !runScript(ctx, BASH, arrayOf("-c", write, "naron-part", "part-%03d".format(i), parts[i]), background = true)
            }) return false
        val name = if (instance(ctx).isEmpty()) "Naron" else "Naron Testing"
        val setup = "set -e; " + env(ctx) + saveToken(token) + "echo '$name: unpacking bridge files…'; " +
            "D=\"$dir\"; n=${parts.size}; t=0; " +
            "while [ \"\$(ls \"\$D\"/part-??? 2>/dev/null | wc -l)\" -lt \"\$n\" ] && [ \$t -lt 120 ]; do sleep 1; t=\$((t+1)); done; " +
            "[ \"\$(ls \"\$D\"/part-??? 2>/dev/null | wc -l)\" -eq \"\$n\" ] || { echo '$name: the files did not arrive. Try again.'; exit 1; }; " +
            "B=\"\$NARON_HOME/bridge-bootstrap\"; mkdir -p \"\$B\"; cd \"\$B\"; " +
            "cat \"\$D\"/part-??? | base64 -d | tar -xzf -; rm -rf \"\$D\"; bash termux-setup.sh"
        val session = "if bash -c \"\$1\" naron-setup; then " +
            "echo '$name: setup finished. Switch back to $name: it carries on by itself.'; else " +
            "echo '$name: setup stopped. Switch back to $name: it says what to do, and Try again continues.'; fi; exec bash -i"
        val started = runScript(ctx, BASH, arrayOf("-c", session, "naron-session", setup), background = false)
        if (started) {
            // Naron can open the activity even when Android blocks Termux's service from doing so.
            Handler(ctx.mainLooper).postDelayed({ open(ctx) }, 700)
        }
        return started
    }

    /** One ustar entry (header block + data padded to 512 bytes). */
    private fun writeTarEntry(out: java.io.OutputStream, name: String, data: ByteArray, mode: String) {
        val h = ByteArray(512)
        fun put(off: Int, len: Int, text: String) {
            val b = text.toByteArray(Charsets.US_ASCII)
            System.arraycopy(b, 0, h, off, minOf(b.size, len))
        }
        fun octal(off: Int, len: Int, v: Long) = put(off, len, v.toString(8).padStart(len - 1, '0'))
        put(0, 100, name)
        octal(100, 8, mode.toLong(8))
        octal(108, 8, 0)
        octal(116, 8, 0)
        octal(124, 12, data.size.toLong())
        octal(136, 12, System.currentTimeMillis() / 1000)
        for (i in 148 until 156) h[i] = ' '.code.toByte()
        h[156] = '0'.code.toByte()
        put(257, 6, "ustar")
        put(263, 2, "00")
        val sum = h.sumOf { it.toInt() and 0xff }
        put(148, 8, sum.toString(8).padStart(6, '0') + "\u0000 ")
        out.write(h)
        out.write(data)
        val pad = (512 - data.size % 512) % 512
        if (pad > 0) out.write(ByteArray(pad))
    }

    /** Whether the Termux app is installed (starting it reports success even when it is not). */
    fun isInstalled(ctx: Context): Boolean = try {
        ctx.packageManager.getPackageInfo("com.termux", 0)
        true
    } catch (_: Exception) {
        false
    }

    /**
     * Runs [script] in a background Termux session and hands the result (stdout, stderr, exit and
     * Termux's own error code) to [pending] when it is done: the only way to read anything from
     * Termux's private home without a bridge. Without `allow-external-apps` Termux answers with an
     * error code instead of running it.
     */
    fun runForResult(ctx: Context, script: String, pending: android.app.PendingIntent): Boolean =
        runScript(ctx, BASH, arrayOf("-c", env(ctx) + script), pending = pending)

    fun runScript(
        ctx: Context,
        path: String,
        args: Array<String>?,
        background: Boolean = true,
        pending: android.app.PendingIntent? = null,
    ): Boolean {
        return try {
            val intent = Intent().apply {
                setClassName("com.termux", "com.termux.app.RunCommandService")
                action = "com.termux.RUN_COMMAND"
                putExtra("com.termux.RUN_COMMAND_PATH", path)
                if (args != null) {
                    putExtra("com.termux.RUN_COMMAND_ARGUMENTS", args)
                }
                putExtra("com.termux.RUN_COMMAND_WORKDIR", "/data/data/com.termux/files/home")
                putExtra("com.termux.RUN_COMMAND_BACKGROUND", background)
                putExtra("com.termux.RUN_COMMAND_SESSION_ACTION", "0")
                if (pending != null) putExtra("com.termux.RUN_COMMAND_PENDING_INTENT", pending)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                ctx.startForegroundService(intent)
            } else {
                ctx.startService(intent)
            }
            true
        } catch (_: Exception) {
            false
        }
    }

    fun open(ctx: Context): Boolean {
        return try {
            val launch = ctx.packageManager.getLaunchIntentForPackage("com.termux") ?: return false
            launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            ctx.startActivity(launch)
            true
        } catch (_: Exception) {
            false
        }
    }

    fun copyToClipboard(ctx: Context, text: String) {
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("Naron", text))
    }
}
