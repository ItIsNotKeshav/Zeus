package app.zeus.android.service

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import app.zeus.android.Settings

/** Reconnects after a restart or an update, when staying connected is on. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val settings = Settings(context)
        if (settings.stayConnected && settings.linkedBefore) ConnectionService.start(context)
    }
}
