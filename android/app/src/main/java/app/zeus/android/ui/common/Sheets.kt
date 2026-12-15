package app.zeus.android.ui.common

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus

/** One answer in a [ChoiceDialog]. */
data class Choice(val label: String, val danger: Boolean = false, val onClick: () -> Unit)

/** A dialog with a few stacked answers, as WhatsApp asks "Delete message?". */
@Composable
fun ChoiceDialog(title: String, message: String?, choices: List<Choice>, onDismiss: () -> Unit) {
    val colors = Zeus.colors
    AlertDialog(
        onDismissRequest = onDismiss,
        shape = RoundedCornerShape(Radius.dialog),
        containerColor = colors.panel,
        title = { Text(title, color = colors.text) },
        text = if (message != null) {
            { Text(message, color = colors.secondary) }
        } else {
            null
        },
        confirmButton = {
            Column(horizontalAlignment = Alignment.End) {
                choices.forEach { choice ->
                    TextButton(onClick = {
                        onDismiss()
                        choice.onClick()
                    }) {
                        Text(choice.label, color = if (choice.danger) colors.danger else colors.accent)
                    }
                }
                TextButton(onClick = onDismiss) { Text("Cancel", color = colors.text) }
            }
        },
    )
}

/**
 * A panel that rises from the bottom over a dimmed screen, for actions on
 * one thing. On a tablet it stays phone-wide, centred.
 */
@Composable
fun ActionSheet(
    visible: Boolean,
    onDismiss: () -> Unit,
    title: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = Zeus.colors
    AnimatedVisibility(visible = visible, enter = fadeIn(Motion.quick()), exit = fadeOut(Motion.closing(Motion.PANEL))) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = if (colors.dark) 0.45f else 0.25f))
                .pointerInput(Unit) { detectTapGestures { onDismiss() } },
            contentAlignment = Alignment.BottomCenter,
        ) {
            Column(
                Modifier
                    .animateEnterExit(
                        enter = slideInVertically(Motion.panel()) { it },
                        exit = slideOutVertically(Motion.closing(Motion.PANEL)) { it },
                    )
                    .widthIn(max = 520.dp)
                    .fillMaxWidth()
                    .padding(horizontal = 8.dp)
                    .navigationBarsPadding()
                    .padding(bottom = 8.dp)
                    .clip(RoundedCornerShape(Radius.panel))
                    .background(colors.panel)
                    // Taps inside the panel must not close it.
                    .pointerInput(Unit) { detectTapGestures { } }
                    .padding(vertical = 8.dp),
            ) {
                if (title != null) {
                    Text(
                        title,
                        color = colors.secondary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                    )
                }
                content()
            }
        }
    }
    if (visible) BackHandler(onBack = onDismiss)
}

/** A row in an [ActionSheet] or a menu. */
@Composable
fun SheetItem(label: String, icon: ImageVector, danger: Boolean = false, onClick: () -> Unit) {
    val colors = Zeus.colors
    Row(
        Modifier
            .fillMaxWidth()
            .pressable(onClick)
            .padding(horizontal = 20.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, tint = if (danger) colors.danger else colors.secondary, modifier = Modifier.size(22.dp))
        Spacer(Modifier.width(16.dp))
        Text(label, color = if (danger) colors.danger else colors.text, fontSize = 16.sp)
    }
}

/** Unix seconds for "now". */
fun nowSeconds(): Long = System.currentTimeMillis() / 1000
