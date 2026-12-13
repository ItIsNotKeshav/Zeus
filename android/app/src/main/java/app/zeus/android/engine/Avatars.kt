package app.zeus.android.engine

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import app.zeus.android.diag.Logs
import app.zeus.core.CoreException
import app.zeus.core.ZeusCore
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

/**
 * Profile pictures, kept as small files in the app's folder.
 *
 * A picture is asked for when its avatar first shows, a few at a time, as
 * WhatsApp's own clients do: never in bulk for every chat at once. A known
 * picture is checked again after a day, and at once when WhatsApp says it
 * changed. Someone without one (or who hides it) is remembered for a day too.
 */
class Avatars(context: Context, private val scope: CoroutineScope, private val core: () -> ZeusCore?) {
    private val dir = File(context.filesDir, "avatars").apply { mkdirs() }

    /** Picture file per chat or contact id; an id missing here has none (yet). */
    private val _files = MutableStateFlow<Map<String, File>>(emptyMap())
    val files: StateFlow<Map<String, File>> = _files.asStateFlow()

    private val gate = Semaphore(3)
    private val asked = mutableSetOf<String>()
    private val waiting = linkedSetOf<String>()
    private val failures = java.util.concurrent.ConcurrentHashMap<String, Int>()
    @Volatile private var connected = false

    init {
        scope.launch {
            val known = dir.listFiles().orEmpty()
                .filter { it.extension == "jpg" && it.length() > 0 }
                .associateBy { unsafe(it.nameWithoutExtension) }
            _files.update { known + it }
        }
    }

    /** Called when an avatar shows. Cheap when the picture is fresh. */
    fun request(id: String) {
        if (id.isBlank() || id == "me") return
        synchronized(asked) {
            if (!asked.add(id)) return
            if (fresh(id)) return
            if (!connected) {
                waiting += id
                asked -= id
                return
            }
        }
        fetch(id)
    }

    fun setConnected(value: Boolean) {
        connected = value
        if (!value) return
        val due = synchronized(asked) { waiting.toList().also { waiting.clear() } }
        due.forEach { request(it) }
    }

    /** WhatsApp said the picture changed: forget ours and ask again. */
    fun changed(id: String, removed: Boolean) {
        Logs.d(TAG, "picture changed, removed=$removed")
        file(id).delete()
        marker(id).delete()
        if (removed) {
            marker(id).createNewFile()
            _files.update { it - id }
            return
        }
        synchronized(asked) { asked -= id }
        request(id)
    }

    /** A small round-ready bitmap for notifications, if we have one. */
    fun bitmap(id: String, size: Int): Bitmap? {
        val file = _files.value[id] ?: return null
        return runCatching {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            val sample = maxOf(1, minOf(bounds.outWidth, bounds.outHeight) / size)
            BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample })
        }.getOrNull()
    }

    fun clear() {
        dir.listFiles()?.forEach { it.delete() }
        _files.value = emptyMap()
        synchronized(asked) {
            asked.clear()
            waiting.clear()
        }
    }

    private fun fresh(id: String): Boolean {
        val now = System.currentTimeMillis()
        val picture = file(id)
        if (picture.exists() && now - picture.lastModified() < DAY) return true
        val none = marker(id)
        return none.exists() && now - none.lastModified() < DAY
    }

    private fun fetch(id: String) {
        scope.launch {
            gate.withPermit {
                val core = core() ?: run {
                    synchronized(asked) { asked -= id; waiting += id }
                    return@withPermit
                }
                try {
                    val picture = core.profilePicture(id, false)
                    if (picture == null) {
                        file(id).delete()
                        marker(id).apply { delete(); createNewFile() }
                        _files.update { it - id }
                        Logs.d(TAG, "no picture")
                        return@withPermit
                    }
                    download(picture.url, file(id))
                    marker(id).delete()
                    _files.update { it + (id to file(id)) }
                    failures.remove(id)
                } catch (error: CoreException) {
                    retryLater(id, error.reason())
                } catch (error: Exception) {
                    retryLater(id, error.toString())
                }
            }
        }
    }

    private fun retryLater(id: String, reason: String) {
        val tries = (failures[id] ?: 0) + 1
        failures[id] = tries
        Logs.w(TAG, "picture not fetched (try $tries): $reason")
        // Two more tries after a reconnect, then leave it for this run.
        if (tries < 3) synchronized(asked) { asked -= id; waiting += id }
    }

    private fun download(url: String, target: File) {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 20_000
        try {
            val code = connection.responseCode
            if (code !in 200..299) throw IllegalStateException("picture server answered $code")
            val part = File(target.parentFile, target.name + ".part")
            connection.inputStream.use { input -> part.outputStream().use { input.copyTo(it) } }
            if (part.length() == 0L) throw IllegalStateException("empty picture")
            if (!part.renameTo(target)) throw IllegalStateException("could not save the picture")
            target.setLastModified(System.currentTimeMillis())
        } finally {
            connection.disconnect()
        }
    }

    private fun file(id: String) = File(dir, "${safe(id)}.jpg")
    private fun marker(id: String) = File(dir, "${safe(id)}.none")

    companion object {
        private const val TAG = "avatars"
        private const val DAY = 24L * 60 * 60 * 1000

        /** File names keep '@' and '.', which ids use; ':' never appears in a canonical id. */
        private fun safe(id: String) = id.replace("/", "_")
        private fun unsafe(name: String) = name
    }
}
