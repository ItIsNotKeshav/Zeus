package app.zeus.android.media

import android.media.AudioAttributes
import android.media.MediaPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** One voice message or audio clip playing at a time. */
object VoicePlayer {
    data class State(val key: String, val position: Int, val duration: Int, val playing: Boolean)

    private val _state = MutableStateFlow<State?>(null)
    val state: StateFlow<State?> = _state

    private var player: MediaPlayer? = null
    private var ticker: Job? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    fun toggle(key: String, path: String) {
        val current = _state.value
        val running = player
        if (current?.key == key && running != null) {
            if (running.isPlaying) running.pause() else running.start()
            _state.value = current.copy(playing = running.isPlaying)
            return
        }
        stop()
        val next = MediaPlayer().apply {
            setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            try {
                setDataSource(path)
                prepare()
            } catch (_: Exception) {
                release()
                return
            }
            setOnCompletionListener { stop() }
            start()
        }
        player = next
        _state.value = State(key, 0, next.duration, true)
        ticker = scope.launch {
            while (isActive) {
                val p = player ?: break
                _state.value = _state.value?.copy(position = p.currentPosition, playing = p.isPlaying)
                delay(50)
            }
        }
    }

    fun seek(key: String, fraction: Float) {
        val p = player ?: return
        if (_state.value?.key != key) return
        p.seekTo((p.duration * fraction).toInt())
    }

    fun stop() {
        ticker?.cancel()
        player?.release()
        player = null
        _state.value = null
    }
}
