package com.airrelay.android.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon

/**
 * Borderless tonal surface card with concentric rounded corners (no strokes, no divider lines).
 */
@Composable
fun SurfaceCard(
    modifier: Modifier = Modifier,
    containerColor: Color = AirRelayTokens.SurfaceCard,
    cornerRadius: Dp = 20.dp,
    contentPadding: Dp = 16.dp,
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    val shape = RoundedCornerShape(cornerRadius)
    val baseModifier = modifier
        .fillMaxWidth()
        .shadow(elevation = 4.dp, shape = shape, ambientColor = Color.Black.copy(alpha = 0.25f), spotColor = Color.Black.copy(alpha = 0.25f))
        .clip(shape)
        .background(containerColor)
        .let { if (onClick != null) it.clickable(onClick = onClick) else it }
        .padding(contentPadding)

    Column(modifier = baseModifier, content = content)
}

@Composable
fun SectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    trailing: (@Composable RowScope.() -> Unit)? = null
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        Text(
            text = title,
            color = AirRelayTokens.TextSecondary,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = 0.4.sp
        )
        if (trailing != null) {
            Row(verticalAlignment = Alignment.CenterVertically, content = trailing)
        }
    }
}

@Composable
fun StatusBadgePill(
    text: String,
    foreground: Color,
    background: Color,
    modifier: Modifier = Modifier
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(background)
            .padding(horizontal = 9.dp, vertical = 4.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text = text,
            color = foreground,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
fun IconBadgeBox(
    icon: AirRelayIcon,
    tint: Color,
    background: Color,
    boxSize: Dp = 36.dp,
    iconSize: Dp = 18.dp,
    cornerRadius: Dp = 11.dp
) {
    Box(
        modifier = Modifier
            .size(boxSize)
            .clip(RoundedCornerShape(cornerRadius))
            .background(background),
        contentAlignment = Alignment.Center
    ) {
        PhosphorIcon(icon = icon, contentDescription = null, size = iconSize, tint = tint)
    }
}

@Composable
fun SegmentedChoiceBar(
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(AirRelayTokens.SurfaceElevated)
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        options.forEachIndexed { index, label ->
            val selected = index == selectedIndex
            Box(
                modifier = Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(9.dp))
                    .background(if (selected) AirRelayTokens.SurfacePill else Color.Transparent)
                    .clickable { onSelect(index) }
                    .padding(vertical = 8.dp, horizontal = 6.dp),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = label,
                    color = if (selected) AirRelayTokens.TextPrimary else AirRelayTokens.TextSecondary,
                    fontSize = 12.sp,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
fun StereoLevelMeter(
    left: Float,
    right: Float,
    accent: Color = AirRelayTokens.StatusGreen,
    modifier: Modifier = Modifier
) {
    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        MeterBarRow(label = "L", value = left.coerceIn(0f, 1f), accent = accent)
        MeterBarRow(label = "R", value = right.coerceIn(0f, 1f), accent = accent)
    }
}

@Composable
private fun MeterBarRow(label: String, value: Float, accent: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Text(
            text = label,
            color = AirRelayTokens.TextMuted,
            fontSize = 10.sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.width(14.dp)
        )
        Box(
            modifier = Modifier
                .weight(1f)
                .height(7.dp)
                .clip(CircleShape)
                .background(AirRelayTokens.SurfaceElevated)
        ) {
            if (value > 0.005f) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth(value)
                        .fillMaxHeight()
                        .clip(CircleShape)
                        .background(
                            Brush.horizontalGradient(
                                listOf(accent.copy(alpha = 0.78f), accent)
                            )
                        )
                )
            }
        }
    }
}

@Composable
fun StatusDot(color: Color, size: Dp = 8.dp) {
    Box(
        modifier = Modifier
            .size(size)
            .shadow(elevation = 4.dp, shape = CircleShape, ambientColor = color, spotColor = color)
            .clip(CircleShape)
            .background(color)
    )
}

enum class AirRelayButtonStyle {
    Primary,
    Secondary,
    Destructive,
    DangerTint
}

enum class AirRelayButtonSize(
    val minHeight: Dp,
    val minWidth: Dp,
    val horizontalPadding: Dp,
    val cornerRadius: Dp,
    val fontSizeSp: Int
) {
    Compact(minHeight = 36.dp, minWidth = 72.dp, horizontalPadding = 16.dp, cornerRadius = 10.dp, fontSizeSp = 13),
    Standard(minHeight = 44.dp, minWidth = 88.dp, horizontalPadding = 18.dp, cornerRadius = 12.dp, fontSizeSp = 14),
    Large(minHeight = 50.dp, minWidth = 120.dp, horizontalPadding = 20.dp, cornerRadius = 14.dp, fontSizeSp = 15)
}

/**
 * Standardized AirRelay button enforcing `docs/design-tokens.md` proportions & WCAG AA+ contrast
 * in both Dark and Light themes (no borders/strokes, guaranteed readable foreground on background).
 */
@Composable
fun AirRelayButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: AirRelayButtonStyle = AirRelayButtonStyle.Primary,
    size: AirRelayButtonSize = AirRelayButtonSize.Standard,
    enabled: Boolean = true,
    leadingIcon: AirRelayIcon? = null
) {
    val bgColor = when {
        !enabled -> AirRelayTokens.SurfaceElevated
        style == AirRelayButtonStyle.Primary -> AirRelayTokens.ActionPrimary
        style == AirRelayButtonStyle.Secondary -> AirRelayTokens.SurfaceElevated
        style == AirRelayButtonStyle.Destructive -> AirRelayTokens.StatusRed
        style == AirRelayButtonStyle.DangerTint -> AirRelayTokens.StatusRed.copy(alpha = 0.14f)
        else -> AirRelayTokens.ActionPrimary
    }
    val fgColor = when {
        !enabled -> AirRelayTokens.TextMuted
        style == AirRelayButtonStyle.Primary -> AirRelayTokens.OnActionPrimary
        style == AirRelayButtonStyle.Secondary -> AirRelayTokens.TextPrimary
        style == AirRelayButtonStyle.Destructive -> AirRelayTokens.OnStatusDanger
        style == AirRelayButtonStyle.DangerTint -> AirRelayTokens.StatusRed
        else -> AirRelayTokens.OnActionPrimary
    }

    val shape = RoundedCornerShape(size.cornerRadius)
    Row(
        modifier = modifier
            .defaultMinSize(minWidth = size.minWidth, minHeight = size.minHeight)
            .clip(shape)
            .background(bgColor)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = size.horizontalPadding),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center
    ) {
        if (leadingIcon != null) {
            PhosphorIcon(
                icon = leadingIcon,
                contentDescription = null,
                size = if (size == AirRelayButtonSize.Compact) 14.dp else 16.dp,
                tint = fgColor
            )
            Spacer(modifier = Modifier.width(6.dp))
        }
        Text(
            text = text,
            color = fgColor,
            fontSize = size.fontSizeSp.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}
