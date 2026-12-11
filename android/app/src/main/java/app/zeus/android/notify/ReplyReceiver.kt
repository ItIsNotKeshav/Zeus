package app.zeus.android.notify

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput
import app.zeus.android.ZeusApp

/** Handles Reply and Mark as read from a message notification. */
class ReplyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val chat = intent.getStringExtra(EXTRA_CHAT) ?: return
        val engine = (context.applicationContext as ZeusApp).engine
        engine.start()
        when (intent.action) {
            ACTION_REPLY -> {
                val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(KEY_TEXT)?.toString()
                if (!text.isNullOrBlank()) engine.replyFromNotification(chat, text)
            }
            ACTION_READ -> engine.markReadFromNotification(chat)
        }
    }

    companion object {
        const val ACTION_REPLY = "app.zeus.android.REPLY"
        const val ACTION_READ = "app.zeus.android.READ"
        const val EXTRA_CHAT = "chat"
        const val KEY_TEXT = "text"
    }
}
