package app.zeus.android.media

import android.content.Context
import android.media.MediaRecorder
import java.io.File
import java.util.UUID

/** Records a voice note as Ogg Opus, the format WhatsApp's voice notes use. */
class Recorder(private val context: Context) {
    private var recorder: MediaRecorder? = null
    private var file: File? = null
    private var started = 0L

    /** The loudness of the last moment, 0 to 1, for the live bars. */
    fun level(): Float = ((recorder?.maxAmplitude ?: 0) / 22_000f).coerceIn(0f, 1f)

    fun start(): Boolean {
        val dir = File(context.cacheDir, "voice").apply { mkdirs() }
        val target = File(dir, "${UUID.randomUUID()}.ogg")
        val next = MediaRecorder(context)
        return try {
            next.setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            next.setOutputFormat(MediaRecorder.OutputFormat.OGG)
            next.setAudioEncoder(MediaRecorder.AudioEncoder.OPUS)
            next.setAudioChannels(1)
            next.setAudioSamplingRate(48_000)
            next.setAudioEncodingBitRate(32_000)
            next.setOutputFile(target.path)
            next.prepare()
            next.start()
            recorder = next
            file = target
            started = System.currentTimeMillis()
            true
        } catch (_: Exception) {
            next.release()
            false
        }
    }

    fun elapsedSeconds(): Int = if (recorder == null) 0 else ((System.currentTimeMillis() - started) / 1000).toInt()

    /** Stops and returns the file and its length, or null when too short. */
    fun finish(): Pair<String, Int>? {
        val seconds = elapsedSeconds()
        val path = file?.path
        release()
        if (path == null || seconds < 1) {
            path?.let { File(it).delete() }
            return null
        }
        return path to seconds
    }

    fun cancel() {
        val path = file?.path
        release()
        path?.let { File(it).delete() }
    }

    private fun release() {
        try {
            recorder?.stop()
        } catch (_: Exception) {
        }
        recorder?.release()
        recorder = null
        file = null
    }
}
