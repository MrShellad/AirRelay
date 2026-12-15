package com.airrelay.android.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import com.airrelay.android.core.AppAppearanceMode

data class AirRelayPalette(
    val surfaceCanvas: Color,
    val surfaceRail: Color,
    val surfaceCard: Color,
    val surfaceElevated: Color,
    val surfacePill: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textMuted: Color,
    val actionPrimary: Color,
    val onActionPrimary: Color,
    val accentCyan: Color,
    val accentBlue: Color,
    val statusGreen: Color,
    val statusAmber: Color,
    val statusRed: Color,
    val onStatusDanger: Color
)

private val DarkPalette = AirRelayPalette(
    surfaceCanvas = Color(0xFF0D1117),
    surfaceRail = Color(0xFF121721),
    surfaceCard = Color(0xFF161C26),
    surfaceElevated = Color(0xFF1F2735),
    surfacePill = Color(0xFF253042),
    textPrimary = Color(0xFFF3F6FA),
    textSecondary = Color(0xFF9AA7BA),
    textMuted = Color(0xFF6B788C),
    actionPrimary = Color(0xFF3578F6),
    onActionPrimary = Color(0xFFFFFFFF),
    accentCyan = Color(0xFF38BDF8),
    accentBlue = Color(0xFF3578F6),
    statusGreen = Color(0xFF22C55E),
    statusAmber = Color(0xFFF59E0B),
    statusRed = Color(0xFFEF4444),
    onStatusDanger = Color(0xFFFFFFFF)
)

private val LightPalette = AirRelayPalette(
    surfaceCanvas = Color(0xFFEAF0F5),
    surfaceRail = Color(0xFFE0E8F0),
    surfaceCard = Color(0xFFFFFFFF),
    surfaceElevated = Color(0xFFE8EFF6),
    surfacePill = Color(0xFFD8E3EE),
    textPrimary = Color(0xFF0B1F33),
    textSecondary = Color(0xFF3D556B),
    textMuted = Color(0xFF647B91),
    actionPrimary = Color(0xFF0284C7),
    onActionPrimary = Color(0xFFFFFFFF),
    accentCyan = Color(0xFF0284C7),
    accentBlue = Color(0xFF2563EB),
    statusGreen = Color(0xFF15803D),
    statusAmber = Color(0xFFB45309),
    statusRed = Color(0xFFDC2626),
    onStatusDanger = Color(0xFFFFFFFF)
)

private val LocalAirRelayPalette = staticCompositionLocalOf { DarkPalette }

/**
 * AirRelay design tokens (aligned with `docs/design-tokens.md` & `docs/ui-ux.md`):
 * - No strokes, borders, divider lines, or side color strips.
 * - Hierarchy is expressed exclusively via solid surface elevation steps and concentric radii.
 */
object AirRelayTokens {
    val SurfaceCanvas: Color @Composable get() = LocalAirRelayPalette.current.surfaceCanvas
    val SurfaceRail: Color @Composable get() = LocalAirRelayPalette.current.surfaceRail
    val SurfaceCard: Color @Composable get() = LocalAirRelayPalette.current.surfaceCard
    val SurfaceElevated: Color @Composable get() = LocalAirRelayPalette.current.surfaceElevated
    val SurfacePill: Color @Composable get() = LocalAirRelayPalette.current.surfacePill

    val TextPrimary: Color @Composable get() = LocalAirRelayPalette.current.textPrimary
    val TextSecondary: Color @Composable get() = LocalAirRelayPalette.current.textSecondary
    val TextMuted: Color @Composable get() = LocalAirRelayPalette.current.textMuted

    val ActionPrimary: Color @Composable get() = LocalAirRelayPalette.current.actionPrimary
    val OnActionPrimary: Color @Composable get() = LocalAirRelayPalette.current.onActionPrimary
    val AccentCyan: Color @Composable get() = LocalAirRelayPalette.current.accentCyan
    val AccentBlue: Color @Composable get() = LocalAirRelayPalette.current.accentBlue
    val StatusGreen: Color @Composable get() = LocalAirRelayPalette.current.statusGreen
    val StatusAmber: Color @Composable get() = LocalAirRelayPalette.current.statusAmber
    val StatusRed: Color @Composable get() = LocalAirRelayPalette.current.statusRed
    val OnStatusDanger: Color @Composable get() = LocalAirRelayPalette.current.onStatusDanger
}

@Composable
fun AirRelayTheme(
    appearanceMode: AppAppearanceMode = AppAppearanceMode.DARK,
    content: @Composable () -> Unit
) {
    val dark = when (appearanceMode) {
        AppAppearanceMode.DARK -> true
        AppAppearanceMode.LIGHT -> false
        AppAppearanceMode.SYSTEM -> isSystemInDarkTheme()
    }
    val palette = if (dark) DarkPalette else LightPalette
    val colorScheme = if (dark) {
        darkColorScheme(
            primary = palette.accentCyan,
            onPrimary = Color(0xFF04131D),
            secondary = palette.accentBlue,
            onSecondary = Color.White,
            background = palette.surfaceCanvas,
            onBackground = palette.textPrimary,
            surface = palette.surfaceCard,
            onSurface = palette.textPrimary,
            surfaceVariant = palette.surfaceElevated,
            onSurfaceVariant = palette.textSecondary,
            error = palette.statusRed,
            onError = Color.White
        )
    } else {
        lightColorScheme(
            primary = palette.accentCyan,
            onPrimary = Color.White,
            secondary = palette.accentBlue,
            onSecondary = Color.White,
            background = palette.surfaceCanvas,
            onBackground = palette.textPrimary,
            surface = palette.surfaceCard,
            onSurface = palette.textPrimary,
            surfaceVariant = palette.surfaceElevated,
            onSurfaceVariant = palette.textSecondary,
            error = palette.statusRed,
            onError = Color.White
        )
    }

    CompositionLocalProvider(LocalAirRelayPalette provides palette) {
        MaterialTheme(
            colorScheme = colorScheme,
            content = content
        )
    }
}
