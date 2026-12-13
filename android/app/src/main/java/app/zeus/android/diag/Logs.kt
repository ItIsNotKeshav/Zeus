package app.zeus.android.diag

import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.core.content.FileProvider
import java.io.File
import java.io.FileOutputStream
import java.io.PrintWriter
import java.io.StringWriter
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.Executors
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * The app's log: logcat, plus a small rotating file that Settings can export
 * beside the engine's own. Nothing here is ever sent anywhere by the app.
 *
 * Never log message text. Every run of five or more digits is masked, so
 * phone numbers and ids stay out, as in the engine's log.
 */
object Logs {
    private const val MAX_BYTES = 1L shl 20
    private val writer = Executors.newSingleThreadExecutor { Thread(it, "zeus-log").apply { isDaemon = true } }
    private val stamp = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US).apply {
        timeZone = TimeZone.getTimeZone("UTC")
    }
    private val digits = Regex("\\d{5,}")

    @Volatile private var file: File? = null
    @Volatile var verbose = false
        private set

    /** Where both logs live: the app's and the engine's. */
    fun dir(context: Context): File = File(context.filesDir, "logs").apply { mkdirs() }

    fun init(context: Context, verbose: Boolean) {
        this.verbose = verbose
        file = File(dir(context), "app.log")
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            // Written on this thread: the process is about to end.
            write("E", "crash", "uncaught on ${thread.name}", error, sync = true)
            previous?.uncaughtException(thread, error)
        }
        i("app", "Zeus ${versionName(context)} on Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}), ${Build.MANUFACTURER} ${Build.MODEL}")
    }

    fun setVerbose(on: Boolean) {
        verbose = on
        i("app", "detailed logging ${if (on) "on" else "off"}")
    }

    fun d(tag: String, message: String) {
        if (verbose) write("D", tag, message, null)
    }

    fun i(tag: String, message: String) = write("I", tag, message, null)
    fun w(tag: String, message: String, error: Throwable? = null) = write("W", tag, message, error)
    fun e(tag: String, message: String, error: Throwable? = null) = write("E", tag, message, error)

    fun redact(text: String): String = digits.replace(text, "<n>").replace('\n', ' ').take(600)

    private fun write(level: String, tag: String, message: String, error: Throwable?, sync: Boolean = false) {
        val clean = redact(message)
        val trace = error?.let { redactTrace(it) }
        when (level) {
            "E" -> Log.e("Zeus/$tag", clean)
            "W" -> Log.w("Zeus/$tag", clean)
            "I" -> Log.i("Zeus/$tag", clean)
            else -> Log.d("Zeus/$tag", clean)
        }
        val line = buildString {
            append(synchronized(stamp) { stamp.format(Date()) }).append(' ').append(level).append(' ')
            append(tag).append(": ").append(clean).append('\n')
            if (trace != null) append(trace)
        }
        val job = Runnable { append(line) }
        if (sync) job.run() else writer.execute(job)
    }

    private fun redactTrace(error: Throwable): String {
        val out = StringWriter()
        error.printStackTrace(PrintWriter(out))
        // Exception messages can quote ids; the frames themselves are safe.
        return out.toString().lineSequence().take(40)
            .joinToString("\n", postfix = "\n") { "    " + digits.replace(it, "<n>") }
    }

    @Synchronized
    private fun append(line: String) {
        val target = file ?: return
        runCatching {
            if (target.length() > MAX_BYTES) {
                target.renameTo(File(target.parentFile, "app.log.1"))
            }
            FileOutputStream(target, true).use { it.write(line.toByteArray()) }
        }
    }

    /**
     * Zips both logs with a short note about the device and opens the share
     * sheet. The person chooses where it goes.
     */
    fun export(context: Context, summary: String): Intent {
        val out = File(context.cacheDir, "logs").apply { mkdirs(); listFiles()?.forEach { it.delete() } }
        val name = "zeus-android-logs-${SimpleDateFormat("yyyyMMdd-HHmm", Locale.US).format(Date())}.zip"
        val zip = File(out, name)
        writer.submit(Runnable {}).get() // Let pending lines land first.
        ZipOutputStream(FileOutputStream(zip)).use { stream ->
            stream.putNextEntry(ZipEntry("about.txt"))
            stream.write(about(context, summary).toByteArray())
            stream.closeEntry()
            dir(context).listFiles()?.sortedBy { it.name }?.forEach { log ->
                stream.putNextEntry(ZipEntry(log.name))
                log.inputStream().use { it.copyTo(stream) }
                stream.closeEntry()
            }
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", zip)
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "application/zip"
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_SUBJECT, "Zeus for Android logs")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return Intent.createChooser(send, "Export logs")
    }

    private fun about(context: Context, summary: String): String = buildString {
        appendLine("Zeus for Android ${versionName(context)}")
        appendLine("Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
        appendLine("Device ${Build.MANUFACTURER} ${Build.MODEL}, ABIs ${Build.SUPPORTED_ABIS.joinToString()}")
        appendLine("Exported ${synchronized(stamp) { stamp.format(Date()) }}")
        appendLine("Detailed logging ${if (verbose) "on" else "off"}")
        appendLine()
        appendLine(digits.replace(summary, "<n>"))
    }

    private fun versionName(context: Context): String = runCatching {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName
    }.getOrNull() ?: "?"
}
