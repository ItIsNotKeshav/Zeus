package app.zeus.android.ui.common

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.rounded.AccessTime
import androidx.compose.material.icons.rounded.Done
import androidx.compose.material.icons.rounded.DoneAll
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.layout.ContentScale
import app.zeus.android.engine.Avatars
import coil3.compose.AsyncImage
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.zeus.android.data.Status
import app.zeus.android.notify.Notifier
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Zeus
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

/** Gives every avatar below it the app's profile pictures. */
val LocalAvatars = staticCompositionLocalOf<Avatars?> { null }

/**
 * A round avatar: the person's or group's picture once we have it, fading in
 * over their initials on their colour.
 */
@Composable
fun Avatar(name: String, seed: String, size: Dp, group: Boolean = false) {
    val initials = remember(name) { Notifier.initials(name) }
    val avatars = LocalAvatars.current
    val files = avatars?.files?.collectAsState()
    val file = files?.value?.get(seed)
    LaunchedEffect(seed, avatars) { avatars?.request(seed) }
    Box(
        modifier = Modifier
            .size(size)
            .clip(CircleShape)
            .background(Color(Notifier.avatarColor(seed))),
        contentAlignment = Alignment.Center,
    ) {
        when {
            group -> Icon(Icons.Rounded.Groups, null, tint = Color.White, modifier = Modifier.size(size * 0.55f))
            initials.isEmpty() -> Icon(Icons.Outlined.Person, null, tint = Color.White, modifier = Modifier.size(size * 0.55f))
            else -> Text(
                initials,
                color = Color.White,
                fontWeight = FontWeight.SemiBold,
                fontSize = (size.value * 0.38f).sp,
            )
        }
        if (file != null) {
            var shown by remember(file) { mutableStateOf(false) }
            val alpha by animateFloatAsState(if (shown) 1f else 0f, Motion.panel(), label = "avatar")
            AsyncImage(
                model = file,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                onSuccess = { shown = true },
                modifier = Modifier.matchParentSize().graphicsLayer { this.alpha = alpha },
            )
        }
    }
}

/** Presses sink a little, with Zeus's quick ease. */
@Composable
fun Modifier.pressable(onClick: () -> Unit): Modifier {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.94f else 1f, Motion.quick(), label = "press")
    return this
        .graphicsLayer {
            scaleX = scale
            scaleY = scale
        }
        .clickable(interactionSource = interaction, indication = null, onClick = onClick)
}

@Composable
fun GlyphButton(icon: ImageVector, description: String, tint: Color = Zeus.colors.text, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .size(44.dp)
            .clip(CircleShape)
            .pressable(onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, description, tint = tint, modifier = Modifier.size(24.dp))
    }
}

@Composable
fun StatusTick(status: Int, tint: Color, modifier: Modifier = Modifier) {
    val colors = Zeus.colors
    val (icon, color) = when (status) {
        Status.PENDING -> Icons.Rounded.AccessTime to tint
        Status.SENT -> Icons.Rounded.Done to tint
        Status.DELIVERED -> Icons.Rounded.DoneAll to tint
        Status.READ, Status.PLAYED -> Icons.Rounded.DoneAll to colors.read
        Status.FAILED -> Icons.Rounded.ErrorOutline to colors.danger
        else -> return
    }
    Icon(icon, null, tint = color, modifier = modifier.size(15.dp))
}

private val timeFormat = SimpleDateFormat("h:mm a", Locale.getDefault())
private val dayFormat = SimpleDateFormat("EEE", Locale.getDefault())
private val dateFormat = SimpleDateFormat("d MMM", Locale.getDefault())
private val longDateFormat = SimpleDateFormat("EEEE, d MMMM", Locale.getDefault())

fun clockTime(seconds: Long): String = timeFormat.format(Date(seconds * 1000))

/** The chat list's time: a clock today, a weekday this week, else a date. */
fun listTime(seconds: Long): String {
    if (seconds <= 0) return ""
    val then = Calendar.getInstance().apply { timeInMillis = seconds * 1000 }
    val now = Calendar.getInstance()
    val days = daysBetween(then, now)
    return when {
        days == 0 -> timeFormat.format(then.time)
        days == 1 -> "Yesterday"
        days < 7 -> dayFormat.format(then.time)
        else -> dateFormat.format(then.time)
    }
}

/** A date separator's words. */
fun dayLabel(seconds: Long): String {
    val then = Calendar.getInstance().apply { timeInMillis = seconds * 1000 }
    return when (daysBetween(then, Calendar.getInstance())) {
        0 -> "Today"
        1 -> "Yesterday"
        else -> longDateFormat.format(then.time)
    }
}

fun sameDay(a: Long, b: Long): Boolean {
    val x = Calendar.getInstance().apply { timeInMillis = a * 1000 }
    val y = Calendar.getInstance().apply { timeInMillis = b * 1000 }
    return x.get(Calendar.YEAR) == y.get(Calendar.YEAR) && x.get(Calendar.DAY_OF_YEAR) == y.get(Calendar.DAY_OF_YEAR)
}

private fun daysBetween(then: Calendar, now: Calendar): Int {
    fun start(c: Calendar) = (c.clone() as Calendar).apply {
        set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
    }.timeInMillis
    return ((start(now) - start(then)) / 86_400_000L).toInt()
}

fun duration(seconds: Int): String = "%d:%02d".format(seconds / 60, seconds % 60)
