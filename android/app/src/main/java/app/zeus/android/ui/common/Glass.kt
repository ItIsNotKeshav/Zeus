package app.zeus.android.ui.common

import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.zeus.android.ui.theme.Zeus
import dev.chrisbanes.haze.HazeInput
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.glass.GlassStyle
import dev.chrisbanes.haze.glass.hazeGlass

/**
 * Liquid glass: what scrolls behind refracts and blurs through, tinted with
 * the theme, with a hairline edge. Haze draws a translucent fill on phones
 * that cannot blur.
 */
@Composable
fun Modifier.glass(state: HazeState, radius: Dp, clear: Boolean = false): Modifier {
    val colors = Zeus.colors
    val shape = RoundedCornerShape(radius)
    val style = remember(colors, radius, clear) {
        (if (clear) GlassStyle.clear else GlassStyle.regular).then {
            tint(colors.glassTint)
            shape(shape)
        }
    }
    return this
        .hazeGlass(input = HazeInput.Sources(state), style = style)
        .border(0.6.dp, colors.glassEdge, shape)
}

/** A hairline in the theme's glass edge colour. */
@Composable
fun Modifier.hairline(shape: Shape): Modifier = border(0.6.dp, Zeus.colors.glassEdge, shape)
