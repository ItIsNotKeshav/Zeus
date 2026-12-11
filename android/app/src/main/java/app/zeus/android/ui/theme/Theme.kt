package app.zeus.android.ui.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.zeus.android.ThemeMode

/** Zeus's palette, from desktop's design-system/tokens.json (Dark and Light). */
@Immutable
data class ZeusColors(
    val dark: Boolean,
    val window: Color,
    val panel: Color,
    val surface: Color,
    val surfaceHover: Color,
    val surfaceActive: Color,
    val outline: Color,
    val text: Color,
    val secondary: Color,
    val dim: Color,
    val accent: Color,
    val onAccent: Color,
    val danger: Color,
    val warning: Color,
    val chat: Color,
    val bubbleIn: Color,
    val bubbleOut: Color,
    val link: Color,
    val read: Color,
    val glassTint: Color,
    val glassEdge: Color,
    val tintField: Color,
    val tintSelected: Color,
    val shadow: Color,
)

val DarkColors = ZeusColors(
    dark = true,
    window = Color(0xFF080808),
    panel = Color(0xFF131313),
    surface = Color(0xFF222222),
    surfaceHover = Color(0xFF303030),
    surfaceActive = Color(0xFF3B3B3B),
    outline = Color(0xFF353535),
    text = Color(0xFFF5F5F5),
    secondary = Color(0xFFB8B8B8),
    dim = Color(0xFF9B9B9B),
    accent = Color(0xFFF4F4F4),
    onAccent = Color(0xFF121212),
    danger = Color(0xFFF15C6D),
    warning = Color(0xFFFFD279),
    chat = Color(0xFF0D0D0D),
    bubbleIn = Color(0xFF252525),
    bubbleOut = Color(0xFF4A4A4A),
    link = Color(0xFFD6D6D6),
    read = Color(0xFF68A4F6),
    glassTint = Color(0x8C0D0D0D),
    glassEdge = Color(0x14F5F5F5),
    tintField = Color(0x14F5F5F5),
    tintSelected = Color(0x1FF5F5F5),
    shadow = Color(0x8C000000),
)

val LightColors = ZeusColors(
    dark = false,
    window = Color(0xFFF7F7F7),
    panel = Color(0xFFFFFFFF),
    surface = Color(0xFFEFEFEF),
    surfaceHover = Color(0xFFE4E4E4),
    surfaceActive = Color(0xFFD8D8D8),
    outline = Color(0xFFD9D9D9),
    text = Color(0xFF141414),
    secondary = Color(0xFF5E5E5E),
    dim = Color(0xFF6B6B6B),
    accent = Color(0xFF1A1A1A),
    onAccent = Color(0xFFFFFFFF),
    danger = Color(0xFFEA0038),
    warning = Color(0xFFA06B00),
    chat = Color(0xFFF7F7F7),
    bubbleIn = Color(0xFFFFFFFF),
    bubbleOut = Color(0xFFE2E2E2),
    link = Color(0xFF353535),
    read = Color(0xFF0066CC),
    glassTint = Color(0x99F7F7F7),
    glassEdge = Color(0x14141414),
    tintField = Color(0x14141414),
    tintSelected = Color(0x1F141414),
    shadow = Color(0x32000000),
)

/** Corner radii from the desktop tokens: bubbles small, glass big. */
object Radius {
    val bubbleJoin = 4.dp
    val small = 8.dp
    val control = 12.dp
    val medium = 14.dp
    val bubble = 18.dp
    val menu = 20.dp
    val card = 20.dp
    val panel = 24.dp
    val dialog = 28.dp
    val pill = RoundedCornerShape(percent = 50)
}

/**
 * Motion tokens, the same durations and curves as desktop Zeus
 * (theme::MOTION_* and design-system easing). Closing runs at 0.7 of the
 * opening time and shrinks to 0.96.
 */
object Motion {
    const val QUICK = 140
    const val PANEL = 220
    const val ENTRANCE = 280
    const val SCREEN = 350
    const val CLOSE = 0.7f
    const val CLOSE_SCALE = 0.96f
    const val POPUP_SCALE = 0.92f

    /** egui quadratic_out: popups, controls, hover lifts. */
    val EaseOut = CubicBezierEasing(0.5f, 1f, 0.89f, 1f)

    /** egui cubic_out: slides, panels, screens. */
    val EaseOutStrong = CubicBezierEasing(0.33f, 1f, 0.68f, 1f)

    /** egui cubic_in_out: things landing. */
    val InOut = CubicBezierEasing(0.65f, 0f, 0.35f, 1f)

    fun <T> quick(): FiniteAnimationSpec<T> = tween(QUICK, easing = EaseOut)
    fun <T> panel(): FiniteAnimationSpec<T> = tween(PANEL, easing = EaseOutStrong)
    fun <T> screen(): FiniteAnimationSpec<T> = tween(SCREEN, easing = EaseOutStrong)
    fun <T> closing(duration: Int): FiniteAnimationSpec<T> =
        tween((duration * CLOSE).toInt(), easing = EaseOutStrong)
}

val LocalZeusColors = staticCompositionLocalOf { DarkColors }

object Zeus {
    val colors: ZeusColors
        @Composable get() = LocalZeusColors.current
}

private fun scheme(colors: ZeusColors): ColorScheme {
    val base = if (colors.dark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = colors.accent,
        onPrimary = colors.onAccent,
        secondary = colors.secondary,
        background = colors.window,
        onBackground = colors.text,
        surface = colors.panel,
        onSurface = colors.text,
        surfaceVariant = colors.surface,
        onSurfaceVariant = colors.secondary,
        surfaceContainer = colors.panel,
        surfaceContainerHigh = colors.surface,
        surfaceContainerHighest = colors.surfaceHover,
        outline = colors.outline,
        outlineVariant = colors.outline,
        error = colors.danger,
    )
}

private val ZeusTypography = Typography().let { base ->
    base.copy(
        displaySmall = base.displaySmall.copy(fontWeight = FontWeight.Bold, letterSpacing = (-0.5).sp),
        headlineMedium = TextStyle(fontSize = 32.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.6).sp),
        titleLarge = base.titleLarge.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.2).sp),
        titleMedium = base.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        bodyLarge = base.bodyLarge.copy(fontSize = 16.sp, lineHeight = 21.sp),
    )
}

@Composable
fun ZeusTheme(mode: ThemeMode, content: @Composable () -> Unit) {
    val dark = when (mode) {
        ThemeMode.System -> isSystemInDarkTheme()
        ThemeMode.Dark -> true
        ThemeMode.Light -> false
    }
    val colors = if (dark) DarkColors else LightColors
    CompositionLocalProvider(LocalZeusColors provides colors) {
        MaterialTheme(colorScheme = scheme(colors), typography = ZeusTypography, content = content)
    }
}
