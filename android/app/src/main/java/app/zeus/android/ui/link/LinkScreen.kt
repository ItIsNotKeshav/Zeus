package app.zeus.android.ui.link

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.R
import app.zeus.android.engine.Engine
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.LinkState
import app.zeus.core.qrMatrix
import kotlinx.coroutines.launch

private enum class Way { Phone, Qr }

@Composable
fun LinkScreen(engine: Engine) {
    val colors = Zeus.colors
    val link by engine.link.collectAsStateWithLifecycle()
    var way by rememberSaveable { mutableStateOf(Way.Phone) }
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.window)
            .safeDrawingPadding()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Spacer(Modifier.height(40.dp))
        Box(
            Modifier
                .size(88.dp)
                .clip(RoundedCornerShape(26.dp))
                .background(colors.surface)
                .border(0.6.dp, colors.glassEdge, RoundedCornerShape(26.dp)),
            contentAlignment = Alignment.Center,
        ) {
            androidx.compose.foundation.Image(
                painterResource(R.drawable.ic_notification),
                contentDescription = null,
                modifier = Modifier.size(52.dp),
                colorFilter = androidx.compose.ui.graphics.ColorFilter.tint(colors.text),
            )
        }
        Spacer(Modifier.height(20.dp))
        Text("Zeus", style = MaterialTheme.typography.headlineMedium, color = colors.text)
        Spacer(Modifier.height(6.dp))
        Text(
            "Your WhatsApp, fast and private. Link this phone as a device of your account.",
            color = colors.secondary,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyLarge,
        )
        Spacer(Modifier.height(28.dp))
        Segmented(
            options = listOf("Phone number", "QR code"),
            selected = way.ordinal,
            onSelect = { way = Way.entries[it] },
        )
        Spacer(Modifier.height(20.dp))
        AnimatedContent(
            targetState = way,
            transitionSpec = {
                (fadeIn(Motion.panel()) + scaleIn(Motion.panel(), initialScale = Motion.POPUP_SCALE))
                    .togetherWith(fadeOut(Motion.closing(Motion.PANEL)))
            },
            label = "way",
        ) { target ->
            when (target) {
                Way.Phone -> PhoneLink(engine)
                Way.Qr -> QrLink(engine)
            }
        }
        Spacer(Modifier.height(16.dp))
        when (val state = link) {
            is LinkState.Failed -> Text(state.message, color = colors.danger, textAlign = TextAlign.Center)
            is LinkState.Banned -> Text(
                "WhatsApp is refusing this account for now. Try again later.",
                color = colors.danger,
                textAlign = TextAlign.Center,
            )
            LinkState.Connecting -> Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(16.dp), color = colors.secondary, strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Text("Connecting…", color = colors.secondary)
            }
            else -> {}
        }
        Spacer(Modifier.height(24.dp))
        Text(
            "Zeus is an unofficial client. It acts like WhatsApp Web: no bots, no bulk messages.",
            color = colors.dim,
            textAlign = TextAlign.Center,
            fontSize = 12.sp,
        )
        Spacer(Modifier.height(24.dp))
    }
}

@Composable
fun Segmented(options: List<String>, selected: Int, onSelect: (Int) -> Unit) {
    val colors = Zeus.colors
    Row(
        Modifier
            .clip(Radius.pill)
            .background(colors.surface)
            .padding(4.dp),
    ) {
        options.forEachIndexed { index, label ->
            val on = index == selected
            val fill by androidx.compose.animation.animateColorAsState(
                if (on) colors.panel else Color.Transparent,
                Motion.quick(),
                label = "segment",
            )
            Box(
                Modifier
                    .clip(Radius.pill)
                    .background(fill)
                    .pressable { onSelect(index) }
                    .padding(horizontal = 18.dp, vertical = 9.dp),
            ) {
                Text(
                    label,
                    color = if (on) colors.text else colors.secondary,
                    fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                    fontSize = 14.sp,
                )
            }
        }
    }
}

@Composable
private fun PhoneLink(engine: Engine) {
    val colors = Zeus.colors
    val code by engine.pairCode.collectAsStateWithLifecycle()
    var phone by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
        Crossfade(targetState = code, animationSpec = Motion.panel(), label = "code") { shown ->
            if (shown == null) {
                Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
                    Text(
                        "Type the number of your WhatsApp account, with its country code.",
                        color = colors.secondary,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(16.dp))
                    BasicTextField(
                        value = phone,
                        onValueChange = { value -> phone = value.filter { it.isDigit() || it == '+' || it == ' ' } },
                        singleLine = true,
                        textStyle = TextStyle(color = colors.text, fontSize = 20.sp, textAlign = TextAlign.Center),
                        cursorBrush = SolidColor(colors.text),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(Radius.control))
                            .background(colors.surface)
                            .padding(16.dp),
                        decorationBox = { inner ->
                            Box(contentAlignment = Alignment.Center) {
                                if (phone.isEmpty()) {
                                    Text("+91 98765 43210", color = colors.dim, fontSize = 20.sp)
                                }
                                inner()
                            }
                        },
                    )
                    Spacer(Modifier.height(16.dp))
                    PrimaryButton(
                        label = if (busy) "Asking WhatsApp…" else "Get link code",
                        enabled = !busy && phone.count { it.isDigit() } >= 7,
                    ) {
                        busy = true
                        error = null
                        scope.launch {
                            engine.linkWithPhone(phone).onFailure { error = it.message }
                            busy = false
                        }
                    }
                    error?.let {
                        Spacer(Modifier.height(10.dp))
                        Text(it, color = colors.danger, textAlign = TextAlign.Center)
                    }
                }
            } else {
                Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        shown.forEachIndexed { index, char ->
                            if (index == 4) Spacer(Modifier.width(8.dp))
                            Box(
                                Modifier
                                    .size(width = 34.dp, height = 46.dp)
                                    .clip(RoundedCornerShape(Radius.small))
                                    .background(colors.surface),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    char.toString(),
                                    color = colors.text,
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.Bold,
                                    fontSize = 22.sp,
                                )
                            }
                        }
                    }
                    Spacer(Modifier.height(14.dp))
                    Text(
                        "Copy",
                        color = colors.text,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier
                            .clip(Radius.pill)
                            .background(colors.surface)
                            .pressable { clipboard.setText(AnnotatedString(shown)) }
                            .padding(horizontal = 18.dp, vertical = 8.dp),
                    )
                    Spacer(Modifier.height(18.dp))
                    Steps(
                        listOf(
                            "Open WhatsApp and tap the notification it shows, or go to Settings > Linked devices",
                            "Tap Link a device, then Link with phone number instead",
                            "Type this code",
                        ),
                    )
                }
            }
        }
    }
}

@Composable
private fun QrLink(engine: Engine) {
    val colors = Zeus.colors
    val qr by engine.qr.collectAsStateWithLifecycle()
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth()) {
        Box(
            Modifier
                .size(264.dp)
                .clip(RoundedCornerShape(Radius.panel))
                .background(Color.White)
                .padding(16.dp),
            contentAlignment = Alignment.Center,
        ) {
            Crossfade(targetState = qr, animationSpec = Motion.panel(), label = "qr") { code ->
                if (code == null) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(color = Color.Black, strokeWidth = 2.dp, modifier = Modifier.size(28.dp))
                    }
                } else {
                    val matrix = remember(code) { runCatching { qrMatrix(code) }.getOrNull() }
                    if (matrix != null) {
                        Canvas(Modifier.fillMaxSize()) {
                            val n = matrix.size.toInt()
                            val cell = size.minDimension / n
                            for (y in 0 until n) for (x in 0 until n) {
                                if (matrix.modules[y * n + x].toInt() == 1) {
                                    drawRect(Color.Black, Offset(x * cell, y * cell), Size(cell + 0.5f, cell + 0.5f))
                                }
                            }
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(18.dp))
        Steps(
            listOf(
                "On the phone with your WhatsApp, open Settings > Linked devices",
                "Tap Link a device",
                "Point the camera at this code",
            ),
        )
    }
}

@Composable
private fun Steps(steps: List<String>) {
    val colors = Zeus.colors
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Radius.card))
            .background(colors.panel)
            .padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        steps.forEachIndexed { index, step ->
            Row(verticalAlignment = Alignment.Top) {
                Box(
                    Modifier
                        .size(22.dp)
                        .clip(Radius.pill)
                        .background(colors.surface),
                    contentAlignment = Alignment.Center,
                ) {
                    Text("${index + 1}", color = colors.text, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                }
                Spacer(Modifier.width(12.dp))
                Text(step, color = colors.secondary, fontSize = 14.sp)
            }
        }
    }
}

@Composable
fun PrimaryButton(label: String, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = Zeus.colors
    val alpha by androidx.compose.animation.core.animateFloatAsState(
        if (enabled) 1f else 0.4f,
        Motion.quick(),
        label = "enabled",
    )
    Box(
        Modifier
            .fillMaxWidth()
            .height(52.dp)
            .clip(Radius.pill)
            .background(colors.accent.copy(alpha = alpha))
            .pressable { if (enabled) onClick() },
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = colors.onAccent, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
    }
}
