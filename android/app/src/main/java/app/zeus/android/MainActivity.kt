package app.zeus.android

import android.Manifest
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.service.ConnectionService
import app.zeus.android.ui.ZeusRoot
import app.zeus.android.ui.theme.ZeusTheme
import kotlinx.coroutines.flow.MutableStateFlow

class MainActivity : ComponentActivity() {
    /** A chat a notification asked to open. */
    val requestedChat = MutableStateFlow<String?>(null)

    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {}

    override fun onCreate(savedInstanceState: Bundle?) {
        installSplashScreen()
        super.onCreate(savedInstanceState)
        val app = application as ZeusApp
        app.engine.start()
        requestedChat.value = intent.getStringExtra(EXTRA_CHAT)
        setContent {
            val mode by app.settings.theme.collectAsStateWithLifecycle()
            ZeusTheme(mode) {
                ZeusRoot(app = app, requestedChat = requestedChat)
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    override fun onStart() {
        super.onStart()
        val app = application as ZeusApp
        val dark = when (app.settings.theme.value) {
            ThemeMode.Dark -> true
            ThemeMode.Light -> false
            ThemeMode.System -> (resources.configuration.uiMode and
                android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
                android.content.res.Configuration.UI_MODE_NIGHT_YES
        }
        val bars = if (dark) {
            SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
        } else {
            SystemBarStyle.light(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT)
        }
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        if (app.settings.stayConnected && app.settings.linkedBefore) ConnectionService.start(this)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.getStringExtra(EXTRA_CHAT)?.let { requestedChat.value = it }
    }

    companion object {
        const val EXTRA_CHAT = "chat"
    }
}
