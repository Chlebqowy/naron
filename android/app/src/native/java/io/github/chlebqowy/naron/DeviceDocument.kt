package io.github.chlebqowy.naron

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import android.system.Os
import java.io.ByteArrayOutputStream
import java.io.File

/**
 * Reads and writes Android documents (`content://` and `file://` URIs) opened from
 * another app such as Files via `ACTION_VIEW`, `ACTION_EDIT`, or `ACTION_SEND`.
 */
object DeviceDocument {
    private const val MAX_BYTES = 8 * 1024 * 1024
    private val ELF = byteArrayOf(0x7f, 'E'.code.toByte(), 'L'.code.toByte(), 'F'.code.toByte())
    private val TERMUX_READS = listOf("/storage/", "/data/data/com.termux/files/", "/data/user/0/com.termux/files/")

    data class Opened(
        val uri: String,
        val name: String,
        val bytes: ByteArray,
        val writable: Boolean,
        val error: String,
    )

    fun displayName(resolver: ContentResolver, uri: Uri): String {
        if (uri.scheme == "file") {
            return uri.lastPathSegment?.takeIf { it.isNotBlank() } ?: "file.txt"
        }
        val queried = runCatching {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull()
        if (!queried.isNullOrBlank()) return queried
        val tail = uri.lastPathSegment.orEmpty()
        val leaf = tail.substringAfterLast('/').substringAfterLast(':')
        return leaf.ifBlank { "file.txt" }
    }

    /**
     * Where a Linux program (ELF) is really stored, or null: Termux runs it by path, and the open
     * file itself says which. Only places Termux can read count.
     */
    fun programPath(resolver: ContentResolver, uri: Uri): String? = runCatching {
        resolver.openFileDescriptor(uri, "r")?.use { file ->
            val magic = ByteArray(4)
            if (Os.pread(file.fileDescriptor, magic, 0, 4, 0) != 4 || !magic.contentEquals(ELF)) return null
            Os.readlink("/proc/self/fd/${file.fd}").takeIf { path -> TERMUX_READS.any(path::startsWith) }
        }
    }.getOrNull()

    fun readBytes(resolver: ContentResolver, uri: Uri): ByteArray {
        val stream = if (uri.scheme == "file") {
            val p = uri.path ?: throw RuntimeException("missing file path")
            File(p).inputStream()
        } else {
            resolver.openInputStream(uri) ?: throw RuntimeException("could not open file")
        }
        return stream.use { input ->
            val out = ByteArrayOutputStream()
            val chunk = ByteArray(64 * 1024)
            var total = 0
            while (true) {
                val n = input.read(chunk)
                if (n < 0) break
                total += n
                if (total > MAX_BYTES) throw RuntimeException("file is larger than 8 MB")
                out.write(chunk, 0, n)
            }
            out.toByteArray()
        }
    }

    fun read(resolver: ContentResolver, uri: Uri, writableHint: Boolean): Opened {
        val name = displayName(resolver, uri)
        val uriStr = uri.toString()
        return try {
            val bytes = readBytes(resolver, uri)
            val writable = writableHint || (uri.scheme == "file" && File(uri.path ?: "").canWrite())
            Opened(uriStr, name, bytes, writable, "")
        } catch (e: Exception) {
            Opened(uriStr, name, ByteArray(0), false, e.message ?: "Could not read file")
        }
    }

    /** Returns an empty string on success, or an error message. */
    fun write(resolver: ContentResolver, uriStr: String, bytes: ByteArray): String {
        return try {
            val uri = Uri.parse(uriStr)
            if (uri.scheme == "naron" || uri.scheme == "orbit") {
                return "This shared text cannot be saved back to the source app"
            }
            if (uri.scheme == "file") {
                val p = uri.path ?: return "Missing file path"
                File(p).writeBytes(bytes)
                return ""
            }
            val stream = runCatching { resolver.openOutputStream(uri, "wt") }.getOrNull()
                ?: resolver.openOutputStream(uri, "w")
                ?: resolver.openOutputStream(uri)
                ?: return "The source app did not grant write access"
            stream.use {
                it.write(bytes)
                it.flush()
            }
            ""
        } catch (e: Exception) {
            e.message ?: "Could not save file"
        }
    }
}
