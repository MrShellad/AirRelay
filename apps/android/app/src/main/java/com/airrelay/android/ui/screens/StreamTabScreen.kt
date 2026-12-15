package com.airrelay.android.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.AppTab
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.components.StereoLevelMeter
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon
import kotlin.math.roundToInt

/**
 * Tab 1: Stream ("串流") — mirrors iOS `StreamTabView`.
 * Adapts from a single vertical stack on Phone to a balanced 2-column studio layout on Android Pad.
 */
@Composable
fun StreamTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onSelectTargetDevice: (String) -> Unit,
    onGoToDevices: () -> Unit,
    onToggleMic: (Boolean) -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onRequestMicPermission: () -> Unit,
    onTogglePlayback: (Boolean) -> Unit,
    onTogglePlaybackMuted: (Boolean) -> Unit,
    onChangePlaybackGain: (Float) -> Unit,
    onGoToVideo: () -> Unit,
    onDismissPowerSavingNotice: () -> Unit
) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        if (state.isPausedByInterruption) {
            InterruptionBanner(autoResume = state.autoResumeAfterInterruption)
        }
        state.powerSavingNotice?.let { notice ->
            PowerSavingBanner(message = notice, onDismiss = onDismissPowerSavingNotice)
        }
        if (state.isSessionCurrentlyIdle) {
            IdleStandbyStrip(countdown = state.formattedIdleCountdown)
        }

        if (isLargeScreen) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
                verticalAlignment = Alignment.Top
            ) {
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    TargetRoutingCard(
                        state = state,
                        onSelectTargetDevice = onSelectTargetDevice,
                        onGoToDevices = onGoToDevices
                    )
                    MicrophoneCard(
                        state = state,
                        onToggleMic = onToggleMic,
                        onSelectInputDevice = onSelectInputDevice,
                        onRequestMicPermission = onRequestMicPermission
                    )
                }
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    PcAudioReceiveCard(
                        state = state,
                        onTogglePlayback = onTogglePlayback,
                        onTogglePlaybackMuted = onTogglePlaybackMuted,
                        onChangePlaybackGain = onChangePlaybackGain
                    )
                    VideoQuickEntryCard(state = state, onGoToVideo = onGoToVideo)
                    PipelineSummaryStrip(state = state)
                }
            }
        } else {
            TargetRoutingCard(
                state = state,
                onSelectTargetDevice = onSelectTargetDevice,
                onGoToDevices = onGoToDevices
            )
            MicrophoneCard(
                state = state,
                onToggleMic = onToggleMic,
                onSelectInputDevice = onSelectInputDevice,
                onRequestMicPermission = onRequestMicPermission
            )
            PcAudioReceiveCard(
                state = state,
                onTogglePlayback = onTogglePlayback,
                onTogglePlaybackMuted = onTogglePlaybackMuted,
                onChangePlaybackGain = onChangePlaybackGain
            )
            VideoQuickEntryCard(state = state, onGoToVideo = onGoToVideo)
            PipelineSummaryStrip(state = state)
        }
    }
}

@Composable
private fun InterruptionBanner(autoResume: Boolean) {
    SurfaceCard(contentPadding = 14.dp) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            IconBadgeBox(
                icon = AirRelayIcon.Pause,
                tint = AirRelayTokens.StatusAmber,
                background = AirRelayTokens.StatusAmber.copy(alpha = 0.16f),
                boxSize = 30.dp,
                iconSize = 15.dp,
                cornerRadius = 9.dp
            )
            Text(
                text = if (autoResume) "通话 / 语音避让中 · 结束后自动恢复" else "通话 / 语音避让中",
                color = AirRelayTokens.StatusAmber,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}

@Composable
private fun PowerSavingBanner(message: String, onDismiss: () -> Unit) {
    SurfaceCard(contentPadding = 14.dp) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            IconBadgeBox(
                icon = AirRelayIcon.ShieldCheck,
                tint = AirRelayTokens.StatusGreen,
                background = AirRelayTokens.StatusGreen.copy(alpha = 0.16f),
                boxSize = 28.dp,
                iconSize = 15.dp,
                cornerRadius = 8.dp
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "已进入省电状态",
                    color = AirRelayTokens.StatusGreen,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Spacer(modifier = Modifier.height(3.dp))
                Text(
                    text = message,
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
            }
            Text(
                text = "忽略",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.clickable(onClick = onDismiss)
            )
        }
    }
}

@Composable
private fun IdleStandbyStrip(countdown: String?) {
    SurfaceCard(contentPadding = 12.dp) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text(
                text = "串流待命中（暂无活跃媒体流）",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium
            )
            if (countdown != null) {
                StatusBadgePill(
                    text = "$countdown 后省电",
                    foreground = AirRelayTokens.AccentCyan,
                    background = AirRelayTokens.AccentCyan.copy(alpha = 0.16f)
                )
            }
        }
    }
}

@Composable
private fun TargetRoutingCard(
    state: AirRelayUiState,
    onSelectTargetDevice: (String) -> Unit,
    onGoToDevices: () -> Unit
) {
    val paired = state.snapshot?.pairedDevices.orEmpty()
    val target = state.selectedTargetDevice
    var showTargetMenu by remember { mutableStateOf(false) }

    SurfaceCard(onClick = {
        if (paired.isEmpty()) onGoToDevices() else showTargetMenu = true
    }) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                IconBadgeBox(
                    icon = target?.let { AirRelayIcon.forDeviceIconKind(state.iconKindFor(it)) } ?: AirRelayIcon.DevicePc,
                    tint = AirRelayTokens.ActionPrimary,
                    background = AirRelayTokens.ActionPrimary.copy(alpha = 0.14f),
                    boxSize = 30.dp,
                    iconSize = 16.dp,
                    cornerRadius = 9.dp
                )
                Text(
                    text = "输入轨与输出轨目标",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )
            }
            Box {
                StatusBadgePill(
                    text = if (paired.isEmpty()) "去配对" else "切换目标",
                    foreground = AirRelayTokens.AccentCyan,
                    background = AirRelayTokens.SurfaceElevated
                )
                DropdownMenu(
                    expanded = showTargetMenu,
                    onDismissRequest = { showTargetMenu = false },
                    modifier = Modifier.background(AirRelayTokens.SurfaceElevated)
                ) {
                    paired.forEach { device ->
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = "${device.displayName} (${device.address})",
                                    color = AirRelayTokens.TextPrimary,
                                    fontSize = 13.sp
                                )
                            },
                            onClick = {
                                showTargetMenu = false
                                onSelectTargetDevice(device.deviceId)
                            }
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(10.dp))

        if (target != null) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                StatusDot(color = if (target.online) AirRelayTokens.StatusGreen else AirRelayTokens.TextMuted)
                Text(
                    text = state.displayNameFor(target),
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = "${target.address} · ${target.transportBadge} · ${if (target.online) "在线" else "离线"}",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp
            )
        } else {
            Text(
                text = "尚未配对电脑",
                color = AirRelayTokens.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = "前往「设备」页自动发现或手动输入 IP 完成 6 位配对",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp
            )
        }
    }
}

@Composable
private fun MicrophoneCard(
    state: AirRelayUiState,
    onToggleMic: (Boolean) -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onRequestMicPermission: () -> Unit
) {
    val streaming = state.snapshot?.streaming
    var showInputMenu by remember { mutableStateOf(false) }
    val selectedInputName = state.inputDevices
        .firstOrNull { it.id == state.selectedInputDeviceId }
        ?.name ?: "本机麦克风"

    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.Microphone,
                    tint = if (state.micEnabled) AirRelayTokens.StatusGreen else AirRelayTokens.TextSecondary,
                    background = if (state.micEnabled) AirRelayTokens.StatusGreen.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated
                )
                Column {
                    Text(
                        text = "无线麦克风（发送到电脑）",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (streaming?.active == true) {
                            "${streaming.codec ?: "Opus"} · ${state.bitratePreset.label}"
                        } else {
                            "48 kHz 立体声 · ${state.bitratePreset.label}"
                        },
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp
                    )
                }
            }
            Switch(
                checked = state.micEnabled,
                onCheckedChange = { want ->
                    if (want && !state.hasMicPermission) {
                        onRequestMicPermission()
                    } else {
                        onToggleMic(want)
                    }
                },
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = AirRelayTokens.StatusGreen,
                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
        }

        if (!state.hasMicPermission) {
            Spacer(modifier = Modifier.height(12.dp))
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(AirRelayTokens.StatusAmber.copy(alpha = 0.14f))
                    .clickable(onClick = onRequestMicPermission)
                    .padding(horizontal = 12.dp, vertical = 10.dp)
            ) {
                Text(
                    text = "未授予麦克风权限 · 点击授权以启用无线麦",
                    color = AirRelayTokens.StatusAmber,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.Medium
                )
            }
        }

        Spacer(modifier = Modifier.height(12.dp))

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(AirRelayTokens.SurfaceElevated)
                .clickable { showInputMenu = true }
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text(text = "输入源", color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
            Box {
                Text(
                    text = selectedInputName,
                    color = AirRelayTokens.AccentCyan,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                DropdownMenu(
                    expanded = showInputMenu,
                    onDismissRequest = { showInputMenu = false },
                    modifier = Modifier.background(AirRelayTokens.SurfaceElevated)
                ) {
                    state.inputDevices.forEach { dev ->
                        DropdownMenuItem(
                            text = { Text(dev.name, color = AirRelayTokens.TextPrimary, fontSize = 13.sp) },
                            onClick = {
                                showInputMenu = false
                                onSelectInputDevice(dev.id)
                            }
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(12.dp))
        StereoLevelMeter(
            left = streaming?.levelL ?: 0f,
            right = streaming?.levelR ?: 0f,
            accent = AirRelayTokens.StatusGreen
        )
    }
}

@Composable
private fun PcAudioReceiveCard(
    state: AirRelayUiState,
    onTogglePlayback: (Boolean) -> Unit,
    onTogglePlaybackMuted: (Boolean) -> Unit,
    onChangePlaybackGain: (Float) -> Unit
) {
    val receiving = state.snapshot?.receiving

    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.Headphones,
                    tint = if (state.playbackEnabled) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary,
                    background = if (state.playbackEnabled) AirRelayTokens.AccentCyan.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated
                )
                Column {
                    Text(
                        text = "接收电脑声音（本机监听）",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (receiving?.active == true) {
                            "来源：${receiving.sourceDeviceName ?: "电脑"} · 缓冲 ${receiving.bufferDepthMs} ms"
                        } else {
                            "低延迟 AudioTrack 48 kHz 输出"
                        },
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp
                    )
                }
            }
            Switch(
                checked = state.playbackEnabled,
                onCheckedChange = onTogglePlayback,
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = AirRelayTokens.AccentCyan,
                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
        }

        Spacer(modifier = Modifier.height(12.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(
                        if (state.playbackMuted) AirRelayTokens.StatusRed.copy(alpha = 0.2f)
                        else AirRelayTokens.SurfaceElevated
                    )
                    .clickable { onTogglePlaybackMuted(!state.playbackMuted) }
                    .padding(horizontal = 10.dp, vertical = 7.dp)
            ) {
                Text(
                    text = if (state.playbackMuted) "已静音" else "静音",
                    color = if (state.playbackMuted) AirRelayTokens.StatusRed else AirRelayTokens.TextSecondary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }
            Slider(
                value = state.playbackGain,
                onValueChange = onChangePlaybackGain,
                valueRange = 0f..2f,
                modifier = Modifier.weight(1f),
                colors = SliderDefaults.colors(
                    thumbColor = AirRelayTokens.AccentCyan,
                    activeTrackColor = AirRelayTokens.AccentCyan,
                    inactiveTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
            Text(
                text = "${(state.playbackGain * 100).roundToInt()}%",
                color = AirRelayTokens.TextSecondary,
                fontSize = 12.sp,
                modifier = Modifier.width(40.dp)
            )
        }

        Spacer(modifier = Modifier.height(8.dp))
        StereoLevelMeter(
            left = receiving?.levelL ?: 0f,
            right = receiving?.levelR ?: 0f,
            accent = AirRelayTokens.AccentCyan
        )
    }
}

@Composable
private fun VideoQuickEntryCard(state: AirRelayUiState, onGoToVideo: () -> Unit) {
    SurfaceCard(onClick = onGoToVideo) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.VideoCamera,
                    tint = if (state.videoTelemetry.active) AirRelayTokens.StatusRed else AirRelayTokens.AccentBlue,
                    background = (if (state.videoTelemetry.active) AirRelayTokens.StatusRed else AirRelayTokens.AccentBlue).copy(alpha = 0.16f)
                )
                Column {
                    Text(
                        text = "摄像头与屏幕共享",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (state.videoTelemetry.active) {
                            "${state.videoTelemetry.sourceLabel} · ${state.videoTelemetry.resolutionLabel} · ${state.videoTelemetry.fps} fps"
                        } else {
                            "硬件 H.264 低延迟推流至电脑"
                        },
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp
                    )
                }
            }
            StatusBadgePill(
                text = if (state.videoTelemetry.active) "推流中" else "前往配置",
                foreground = if (state.videoTelemetry.active) AirRelayTokens.StatusRed else AirRelayTokens.TextSecondary,
                background = AirRelayTokens.SurfaceElevated
            )
        }
    }
}

@Composable
private fun PipelineSummaryStrip(state: AirRelayUiState) {
    val latencyText = state.effectiveLatencyMs?.let { "$it ms" } ?: "—"
    val modeText = if (state.encryptedTransport) "QUIC TLS 1.3" else "局域网直连 UDP"
    val portText = "UDP ${state.snapshot?.servicePort ?: 8899}"

    SurfaceCard(contentPadding = 12.dp) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                PhosphorIcon(
                    icon = AirRelayIcon.WifiHigh,
                    contentDescription = null,
                    size = 15.dp,
                    tint = AirRelayTokens.TextSecondary
                )
                Text(
                    text = "$modeText · $portText",
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp
                )
            }
            Text(
                text = "延迟 $latencyText",
                color = AirRelayTokens.TextPrimary,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}
