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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.VideoSourceMode
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.SegmentedChoiceBar
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.components.StereoLevelMeter
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon
import kotlin.math.roundToInt

/**
 * Tab 1: Stream ("串流") — aligned 1-to-1 with redesigned iOS `StreamTabView`:
 * 1. Hero status & target card (target summary, routing tags, status pill, master Start/Stop button)
 * 2. Audio Capture card ("音频采集": 麦克风 | 系统音 | 混合, input picker, gain slider 0..150%)
 * 3. Video Stream card ("视频流": 摄像头 | 录屏, master toggle & live status)
 * 4. Speaker card ("扬声器": PC audio receive output, mute & volume slider)
 * Adapts to 2-column studio layout on Android Pad (`isLargeScreen = true`).
 */
@Composable
fun StreamTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onToggleSession: () -> Unit,
    onToggleSendTarget: (String, Boolean) -> Unit,
    onToggleReceiveSource: (String, Boolean) -> Unit,
    onGoToDevices: () -> Unit,
    onOpenDiagnostics: () -> Unit,
    onToggleMic: (Boolean) -> Unit,
    onSelectAudioCaptureMode: (AudioCaptureMode) -> Unit,
    onChangeMicGainPercent: (Int) -> Unit,
    onRequestSystemAudioAuth: () -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onSelectDenoise: (Int) -> Unit,
    onRequestMicPermission: () -> Unit,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onSelectVideoSourceMode: (VideoSourceMode) -> Unit,
    onGoToVideo: () -> Unit,
    onTogglePlayback: (Boolean) -> Unit,
    onTogglePlaybackMuted: (Boolean) -> Unit,
    onChangePlaybackGain: (Float) -> Unit,
    onDismissPowerSavingNotice: () -> Unit
) {
    var showRoutingDialog by remember { mutableStateOf(false) }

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
                    HeroStatusCard(
                        state = state,
                        onOpenRouting = { showRoutingDialog = true },
                        onOpenDiagnostics = onOpenDiagnostics,
                        onToggleSession = onToggleSession
                    )
                    AudioCaptureCard(
                        state = state,
                        onToggleMic = onToggleMic,
                        onSelectAudioCaptureMode = onSelectAudioCaptureMode,
                        onChangeMicGainPercent = onChangeMicGainPercent,
                        onRequestSystemAudioAuth = onRequestSystemAudioAuth,
                        onSelectInputDevice = onSelectInputDevice,
                        onSelectDenoise = onSelectDenoise,
                        onRequestMicPermission = onRequestMicPermission
                    )
                }
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(14.dp)
                ) {
                    VideoStreamCard(
                        state = state,
                        onToggleVideoEnabled = onToggleVideoEnabled,
                        onSelectVideoSourceMode = onSelectVideoSourceMode,
                        onGoToVideo = onGoToVideo
                    )
                    SpeakerReceiveCard(
                        state = state,
                        onTogglePlayback = onTogglePlayback,
                        onTogglePlaybackMuted = onTogglePlaybackMuted,
                        onChangePlaybackGain = onChangePlaybackGain
                    )
                }
            }
        } else {
            HeroStatusCard(
                state = state,
                onOpenRouting = { showRoutingDialog = true },
                onOpenDiagnostics = onOpenDiagnostics,
                onToggleSession = onToggleSession
            )
            AudioCaptureCard(
                state = state,
                onToggleMic = onToggleMic,
                onSelectAudioCaptureMode = onSelectAudioCaptureMode,
                onChangeMicGainPercent = onChangeMicGainPercent,
                onRequestSystemAudioAuth = onRequestSystemAudioAuth,
                onSelectInputDevice = onSelectInputDevice,
                onSelectDenoise = onSelectDenoise,
                onRequestMicPermission = onRequestMicPermission
            )
            VideoStreamCard(
                state = state,
                onToggleVideoEnabled = onToggleVideoEnabled,
                onSelectVideoSourceMode = onSelectVideoSourceMode,
                onGoToVideo = onGoToVideo
            )
            SpeakerReceiveCard(
                state = state,
                onTogglePlayback = onTogglePlayback,
                onTogglePlaybackMuted = onTogglePlaybackMuted,
                onChangePlaybackGain = onChangePlaybackGain
            )
        }
    }

    if (showRoutingDialog) {
        RemoteRoutingDialog(
            state = state,
            onToggleSendTarget = onToggleSendTarget,
            onToggleReceiveSource = onToggleReceiveSource,
            onManageDevices = onGoToDevices,
            onDismiss = { showRoutingDialog = false }
        )
    }
}

@Composable
private fun HeroStatusCard(
    state: AirRelayUiState,
    onOpenRouting: () -> Unit,
    onOpenDiagnostics: () -> Unit,
    onToggleSession: () -> Unit
) {
    val sendCount = state.sendTargetDevices.size
    val recvCount = state.receiveSourceDevices.size
    val enabledCount = state.enabledRemoteServices.size
    val hasAnyRoute = sendCount > 0 || recvCount > 0
    val target = state.selectedTargetDevice
    val streaming = state.snapshot?.streaming
    val receiving = state.snapshot?.receiving

    val dotColor = when {
        !state.isSessionActive && !state.videoTelemetry.active -> AirRelayTokens.TextMuted
        state.isPausedByInterruption -> AirRelayTokens.StatusAmber
        streaming?.status == "connecting" || streaming?.status == "reconnecting" -> AirRelayTokens.StatusAmber
        streaming?.status == "rejected_unpaired" -> AirRelayTokens.StatusRed
        else -> AirRelayTokens.StatusGreen
    }
    val statusText = when {
        !state.isSessionActive && !state.videoTelemetry.active -> "待机中"
        state.isPausedByInterruption -> "避让中"
        streaming?.active == true -> when (streaming.status) {
            "connecting" -> "连接中"
            "reconnecting" -> "重连中"
            "rejected_unpaired" -> "未配对"
            else -> "串流中"
        }
        receiving?.active == true || state.videoTelemetry.active || state.isSystemAudioActive -> "串流中"
        else -> "待命中"
    }

    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Row(
                modifier = Modifier
                    .weight(1f)
                    .clickable(onClick = onOpenRouting),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                IconBadgeBox(
                    icon = target?.let { AirRelayIcon.forDeviceIconKind(state.iconKindFor(it)) } ?: AirRelayIcon.DevicePc,
                    tint = AirRelayTokens.TextPrimary,
                    background = AirRelayTokens.SurfaceElevated,
                    boxSize = 42.dp,
                    iconSize = 20.dp,
                    cornerRadius = 11.dp
                )

                Column(modifier = Modifier.weight(1f)) {
                    if (target != null && hasAnyRoute) {
                        val name = state.displayNameFor(target)
                        Text(
                            text = if (enabledCount > 1) "$name 等 $enabledCount 台" else name,
                            color = AirRelayTokens.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.Bold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Spacer(modifier = Modifier.height(4.dp))
                        val hostOnly = target.address.substringBefore(':')
                        val subtitle = if (state.isSessionActive && state.effectiveLatencyMs != null) {
                            "$hostOnly · ${state.effectiveLatencyMs} ms"
                        } else {
                            hostOnly
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            Text(
                                text = subtitle,
                                color = AirRelayTokens.TextSecondary,
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            if (sendCount > 0) {
                                StatusBadgePill(
                                    text = "输入 $sendCount",
                                    foreground = AirRelayTokens.TextSecondary,
                                    background = AirRelayTokens.SurfaceElevated
                                )
                            }
                            if (recvCount > 0) {
                                StatusBadgePill(
                                    text = "输出 $recvCount",
                                    foreground = AirRelayTokens.TextSecondary,
                                    background = AirRelayTokens.SurfaceElevated
                                )
                            }
                        }
                    } else {
                        Text(
                            text = "未选择目标设备",
                            color = AirRelayTokens.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.Bold
                        )
                        Spacer(modifier = Modifier.height(3.dp))
                        Text(
                            text = "点击选择输入或输出设备",
                            color = AirRelayTokens.TextSecondary,
                            fontSize = 12.sp
                        )
                    }
                }
            }

            Row(
                modifier = Modifier
                    .clip(CircleShape)
                    .background(AirRelayTokens.SurfaceElevated)
                    .clickable(onClick = onOpenDiagnostics)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                StatusDot(color = dotColor, size = 7.dp)
                Text(
                    text = statusText,
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }
        }

        Spacer(modifier = Modifier.height(14.dp))

        AirRelayButton(
            text = if (state.isSessionActive) "停止串流" else "开始串流",
            onClick = onToggleSession,
            style = if (state.isSessionActive) AirRelayButtonStyle.Destructive else AirRelayButtonStyle.Primary,
            size = AirRelayButtonSize.Large,
            leadingIcon = if (state.isSessionActive) AirRelayIcon.Stop else AirRelayIcon.Play,
            modifier = Modifier.fillMaxWidth()
        )
    }
}

@Composable
private fun AudioCaptureCard(
    state: AirRelayUiState,
    onToggleMic: (Boolean) -> Unit,
    onSelectAudioCaptureMode: (AudioCaptureMode) -> Unit,
    onChangeMicGainPercent: (Int) -> Unit,
    onRequestSystemAudioAuth: () -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onSelectDenoise: (Int) -> Unit,
    onRequestMicPermission: () -> Unit
) {
    val streaming = state.snapshot?.streaming
    val mode = state.audioCaptureMode
    val isAudioActive = state.isSessionActive && state.micEnabled &&
        (streaming?.active == true || (mode.usesSystemAudio && state.isSystemAudioActive))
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
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.Microphone,
                    tint = if (state.micEnabled) AirRelayTokens.StatusGreen else AirRelayTokens.TextSecondary,
                    background = if (state.micEnabled) AirRelayTokens.StatusGreen.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated,
                    boxSize = 34.dp,
                    iconSize = 17.dp
                )
                Text(
                    text = "音频采集",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Bold
                )
                StatusBadgePill(
                    text = if (state.bitratePreset.isHiRes24Bit) "Hi-Res 24-bit" else state.bitratePreset.shortLabel,
                    foreground = if (state.bitratePreset.isHiRes24Bit) AirRelayTokens.StatusAmber else AirRelayTokens.ActionPrimary,
                    background = (if (state.bitratePreset.isHiRes24Bit) AirRelayTokens.StatusAmber else AirRelayTokens.ActionPrimary).copy(alpha = 0.15f)
                )
            }
            Switch(
                checked = state.micEnabled,
                onCheckedChange = { want ->
                    if (want && mode.usesMicrophone && !state.hasMicPermission) {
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

        if (state.micEnabled) {
            Spacer(modifier = Modifier.height(12.dp))
            SegmentedChoiceBar(
                options = AudioCaptureMode.entries.map { it.shortTitle },
                selectedIndex = AudioCaptureMode.entries.indexOf(mode).coerceAtLeast(0),
                onSelect = { idx -> onSelectAudioCaptureMode(AudioCaptureMode.entries[idx]) }
            )

            if (mode.usesMicrophone && !state.hasMicPermission) {
                Spacer(modifier = Modifier.height(10.dp))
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

            if (mode.usesMicrophone) {
                Spacer(modifier = Modifier.height(10.dp))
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
                    Text(text = "输入设备", color = AirRelayTokens.TextSecondary, fontSize = 13.sp)
                    Box {
                        Text(
                            text = selectedInputName,
                            color = AirRelayTokens.ActionPrimary,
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

                Spacer(modifier = Modifier.height(10.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                ) {
                    Text(
                        text = "语音降噪",
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 13.sp
                    )
                    Box(modifier = Modifier.weight(1f)) {
                        SegmentedChoiceBar(
                            options = listOf("关闭", "标准", "强力"),
                            selectedIndex = state.denoiseLevel.coerceIn(0, 2),
                            onSelect = onSelectDenoise
                        )
                    }
                }
            }

            if (mode.usesSystemAudio) {
                Spacer(modifier = Modifier.height(10.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text(
                        text = when {
                            state.isSystemAudioActive -> "系统内录运行中 · 48 kHz"
                            state.hasSystemAudioAuth -> "系统内录已授权 · 开始串流后生效"
                            else -> "系统内录（MediaProjection）"
                        },
                        color = if (state.isSystemAudioActive || state.hasSystemAudioAuth) AirRelayTokens.StatusGreen else AirRelayTokens.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    )
                    if (!state.isSystemAudioActive && !state.hasSystemAudioAuth) {
                        AirRelayButton(
                            text = "授权内录",
                            onClick = onRequestSystemAudioAuth,
                            style = AirRelayButtonStyle.Primary,
                            size = AirRelayButtonSize.Compact
                        )
                    }
                }
            }

            Spacer(modifier = Modifier.height(12.dp))
            StereoLevelMeter(
                left = if (isAudioActive) streaming?.levelL ?: 0f else 0f,
                right = if (isAudioActive) streaming?.levelR ?: 0f else 0f,
                accent = AirRelayTokens.StatusGreen
            )

            if (mode.usesMicrophone) {
                Spacer(modifier = Modifier.height(10.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(text = "输入增益调节", color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
                    Text(
                        text = "${state.micGainPercent}% (${state.micGainDbText})",
                        color = AirRelayTokens.ActionPrimary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace
                    )
                }
                Slider(
                    value = state.micGainPercent.toFloat(),
                    onValueChange = { onChangeMicGainPercent((it / 5f).roundToInt() * 5) },
                    valueRange = 0f..150f,
                    colors = SliderDefaults.colors(
                        thumbColor = AirRelayTokens.ActionPrimary,
                        activeTrackColor = AirRelayTokens.ActionPrimary,
                        inactiveTrackColor = AirRelayTokens.SurfaceElevated
                    )
                )
            }
        }
    }
}

@Composable
private fun VideoStreamCard(
    state: AirRelayUiState,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onSelectVideoSourceMode: (VideoSourceMode) -> Unit,
    onGoToVideo: () -> Unit
) {
    val tel = state.videoTelemetry
    val isLive = state.videoEnabled && tel.active

    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.VideoCamera,
                    tint = if (state.videoEnabled) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary,
                    background = if (state.videoEnabled) AirRelayTokens.ActionPrimary.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated,
                    boxSize = 34.dp,
                    iconSize = 17.dp
                )
                Text(
                    text = "视频流",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Bold
                )
                if (isLive) {
                    StatusBadgePill(
                        text = if (tel.fps > 0) "${tel.fps} fps" else "H.264",
                        foreground = AirRelayTokens.StatusGreen,
                        background = AirRelayTokens.StatusGreen.copy(alpha = 0.15f)
                    )
                }
            }
            Switch(
                checked = state.videoEnabled,
                onCheckedChange = onToggleVideoEnabled,
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = AirRelayTokens.StatusGreen,
                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
        }

        Spacer(modifier = Modifier.height(12.dp))
        SegmentedChoiceBar(
            options = VideoSourceMode.entries.map { it.shortTitle },
            selectedIndex = VideoSourceMode.entries.indexOf(state.videoSourceMode).coerceAtLeast(0),
            onSelect = { idx -> onSelectVideoSourceMode(VideoSourceMode.entries[idx]) }
        )

        if (state.videoEnabled) {
            Spacer(modifier = Modifier.height(12.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "${state.videoSourceMode.title} · ${state.videoResolution.label} ${state.videoFps.label}",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (isLive) "TCP AVS1 / UDP H.264 推流中" else "前往「视频」页调整取景、码率或发起录屏",
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 11.sp
                    )
                }
                AirRelayButton(
                    text = "画面设置",
                    onClick = onGoToVideo,
                    style = AirRelayButtonStyle.Secondary,
                    size = AirRelayButtonSize.Compact
                )
            }
        }
    }
}

@Composable
private fun SpeakerReceiveCard(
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
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                IconBadgeBox(
                    icon = AirRelayIcon.Headphones,
                    tint = if (state.playbackEnabled) AirRelayTokens.AccentCyan else AirRelayTokens.TextSecondary,
                    background = if (state.playbackEnabled) AirRelayTokens.AccentCyan.copy(alpha = 0.16f) else AirRelayTokens.SurfaceElevated,
                    boxSize = 34.dp,
                    iconSize = 17.dp
                )
                Column {
                    Text(
                        text = "扬声器",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Bold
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

        if (state.playbackEnabled) {
            Spacer(modifier = Modifier.height(12.dp))
            val speakerIcon = when {
                state.playbackMuted -> AirRelayIcon.SpeakerX
                state.playbackGain <= 0.01f -> AirRelayIcon.SpeakerNone
                state.playbackGain <= 0.50f -> AirRelayIcon.SpeakerLow
                else -> AirRelayIcon.SpeakerHigh
            }
            val speakerTint = when {
                state.playbackMuted -> AirRelayTokens.StatusRed
                state.playbackGain <= 0.01f -> AirRelayTokens.TextMuted
                else -> AirRelayTokens.AccentCyan
            }
            val speakerBg = when {
                state.playbackMuted -> AirRelayTokens.StatusRed.copy(alpha = 0.16f)
                state.playbackGain <= 0.01f -> AirRelayTokens.SurfaceElevated
                else -> AirRelayTokens.AccentCyan.copy(alpha = 0.16f)
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Box(
                    modifier = Modifier
                        .size(38.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(speakerBg)
                        .clickable { onTogglePlaybackMuted(!state.playbackMuted) },
                    contentAlignment = Alignment.Center
                ) {
                    PhosphorIcon(
                        icon = speakerIcon,
                        contentDescription = if (state.playbackMuted) "取消静音" else "静音",
                        size = 19.dp,
                        tint = speakerTint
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
                    fontFamily = FontFamily.Monospace,
                    modifier = Modifier.width(42.dp)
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
                    foreground = AirRelayTokens.ActionPrimary,
                    background = AirRelayTokens.ActionPrimary.copy(alpha = 0.15f)
                )
            }
        }
    }
}
