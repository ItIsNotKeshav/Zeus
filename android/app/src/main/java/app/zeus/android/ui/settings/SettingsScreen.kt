package app.zeus.android.ui.settings

import android.content.Intent
import android.provider.Settings as SystemSettings
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.BuildConfigCompat
import app.zeus.android.ThemeMode
import app.zeus.android.ZeusApp
import app.zeus.android.data.formatId
import app.zeus.android.service.ConnectionService
import app.zeus.android.ui.common.Avatar
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.link.Segmented
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import kotlinx.coroutines.launch

@Composable
fun SettingsScreen(app: ZeusApp) {
    val colors = Zeus.colors
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val me by app.engine.me.collectAsStateWithLifecycle()
    val theme by app.settings.theme.collectAsStateWithLifecycle()
    val stay by app.settings.stayConnectedFlow.collectAsStateWithLifecycle()
    var confirmLogout by remember { mutableStateOf(false) }
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 96.dp
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = top + 12.dp, bottom = bottom),
    ) {
        item {
            Text("Settings", style = MaterialTheme.typography.headlineMedium, color = colors.text, modifier = Modifier.padding(start = 4.dp))
            Spacer(Modifier.height(16.dp))
            Card {
                Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    val name = me?.second ?: me?.first?.let { formatId(it) } ?: "Not linked"
                    Avatar(name, me?.first ?: "me", 56.dp)
                    Spacer(Modifier.width(14.dp))
                    Column {
                        Text(name, color = colors.text, fontWeight = FontWeight.SemiBold, fontSize = 18.sp)
                        me?.first?.let { Text(formatId(it), color = colors.secondary, fontSize = 14.sp) }
                    }
                }
            }
            Spacer(Modifier.height(20.dp))
            Label("Appearance")
            Card {
                Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Theme", color = colors.text, fontSize = 16.sp, modifier = Modifier.weight(1f))
                    Segmented(
                        options = listOf("System", "Dark", "Light"),
                        selected = theme.ordinal,
                        onSelect = { app.settings.setTheme(ThemeMode.entries[it]) },
                    )
                }
            }
            Spacer(Modifier.height(20.dp))
            Label("Connection")
            Card {
                Column {
                    SwitchRow(
                        title = "Stay connected in the background",
                        detail = "Messages and notifications arrive while Zeus is closed. Shows a quiet notification.",
                        on = stay,
                    ) {
                        app.settings.setStayConnected(it)
                        if (it) ConnectionService.start(context) else ConnectionService.stop(context)
                    }
                    Divider()
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .pressable {
                                context.startActivity(
                                    Intent(SystemSettings.ACTION_APP_NOTIFICATION_SETTINGS)
                                        .putExtra(SystemSettings.EXTRA_APP_PACKAGE, context.packageName),
                                )
                            }
                            .padding(16.dp),
                    ) {
                        Text("Notification settings", color = colors.text, fontSize = 16.sp)
                    }
                }
            }
            Spacer(Modifier.height(20.dp))
            Label("Account")
            Card {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .pressable { confirmLogout = true }
                        .padding(16.dp),
                ) {
                    Text("Unlink this phone", color = colors.danger, fontSize = 16.sp)
                }
            }
            Spacer(Modifier.height(20.dp))
            Text(
                "Zeus ${BuildConfigCompat.versionName(context)} for Android. Same engine as Zeus for desktop.",
                color = colors.dim,
                fontSize = 12.sp,
                modifier = Modifier.padding(start = 4.dp),
            )
        }
    }
    if (confirmLogout) {
        AlertDialog(
            onDismissRequest = { confirmLogout = false },
            shape = RoundedCornerShape(Radius.dialog),
            containerColor = colors.panel,
            title = { Text("Unlink this phone?", color = colors.text) },
            text = { Text("Zeus forgets your chats here. Your phone and other devices keep them.", color = colors.secondary) },
            confirmButton = {
                TextButton(onClick = {
                    confirmLogout = false
                    scope.launch { app.engine.logout() }
                }) { Text("Unlink", color = colors.danger) }
            },
            dismissButton = {
                TextButton(onClick = { confirmLogout = false }) { Text("Cancel", color = colors.text) }
            },
        )
    }
}

@Composable
private fun Label(text: String) {
    Text(
        text.uppercase(),
        color = Zeus.colors.dim,
        fontSize = 12.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(start = 16.dp, bottom = 8.dp),
    )
}

@Composable
private fun Card(content: @Composable () -> Unit) {
    Box(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Radius.card))
            .background(Zeus.colors.panel),
    ) { content() }
}

@Composable
private fun Divider() {
    Box(Modifier.fillMaxWidth().padding(start = 16.dp).height(0.6.dp).background(Zeus.colors.outline))
}

@Composable
private fun SwitchRow(title: String, detail: String, on: Boolean, onChange: (Boolean) -> Unit) {
    val colors = Zeus.colors
    Row(
        Modifier
            .fillMaxWidth()
            .pressable { onChange(!on) }
            .padding(16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = colors.text, fontSize = 16.sp)
            Text(detail, color = colors.secondary, fontSize = 13.sp)
        }
        Spacer(Modifier.width(12.dp))
        ZeusSwitch(on)
    }
}

/** A capsule switch with the desktop's knob timing. */
@Composable
private fun ZeusSwitch(on: Boolean) {
    val colors = Zeus.colors
    val track by animateColorAsState(if (on) colors.accent else colors.surfaceActive, Motion.quick(), label = "track")
    val knob by animateDpAsState(if (on) 20.dp else 2.dp, androidx.compose.animation.core.tween(120, easing = Motion.EaseOut), label = "knob")
    Box(Modifier.size(width = 46.dp, height = 28.dp).clip(Radius.pill).background(track)) {
        Box(
            Modifier
                .offset(x = knob, y = 2.dp)
                .size(24.dp)
                .clip(Radius.pill)
                .background(if (on) colors.onAccent else colors.panel),
        )
    }
}
