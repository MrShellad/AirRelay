package com.airrelay.android.ui

import androidx.camera.core.ImageProxy
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.material3.windowsizeclass.WindowWidthSizeClass
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.app.ToastNotice
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AppTab
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.DeviceIconKind
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.core.TallyState
import com.airrelay.android.core.VideoBitratePreset
import com.airrelay.android.core.VideoFpsPreset
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.screens.DevicesTabScreen
import com.airrelay.android.ui.screens.DiagnosticsDialog
import com.airrelay.android.ui.screens.PairingConfirmDialog
import com.airrelay.android.ui.screens.SettingsTabScreen
import com.airrelay.android.ui.screens.StreamTabScreen
import com.airrelay.android.ui.screens.VideoTabScreen
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon

/**
 * Root responsive shell for AirRelay Android:
 * - Compact Phone (< 600dp): iPhone-aligned bottom 4-tab bar + adaptive header.
 * - Medium/Expanded Android Pad (>= 600dp): Left borderless NavigationRail + 2-column studio pages.
 */
@Composable
fun AirRelayAppRoot(
    state: AirRelayUiState,
    widthSizeClass: WindowWidthSizeClass,
    onSelectTab: (AppTab) -> Unit,
    onToggleSession: () -> Unit,
    onToggleSendTarget: (String, Boolean) -> Unit,
    onToggleReceiveSource: (String, Boolean) -> Unit,
    onToggleMic: (Boolean) -> Unit,
    onSelectAudioCaptureMode: (AudioCaptureMode) -> Unit,
    onChangeMicGainPercent: (Int) -> Unit,
    onRequestSystemAudioAuth: () -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onRequestMicPermission: () -> Unit,
    onTogglePlayback: (Boolean) -> Unit,
    onTogglePlaybackMuted: (Boolean) -> Unit,
    onChangePlaybackGain: (Float) -> Unit,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onSelectVideoSourceMode: (VideoSourceMode) -> Unit,
    onSelectVideoResolution: (VideoResolutionPreset) -> Unit,
    onSelectVideoFps: (VideoFpsPreset) -> Unit,
    onSelectVideoBitrate: (VideoBitratePreset) -> Unit,
    onToggleCameraMirrored: (Boolean) -> Unit,
    onToggleBroadcastSystemAudio: (Boolean) -> Unit,
    onToggleTorch: () -> Unit,
    onFlipCamera: () -> Unit,
    onCameraFrameAvailable: (ImageProxy) -> Unit,
    onRequestCameraPermission: () -> Unit,
    onRequestScreenBroadcast: () -> Unit,
    onStopVideo: () -> Unit,
    onBeginPairing: (String) -> Unit,
    onBeginQrPairing: (String) -> Unit,
    onBeginManualPairing: (String) -> Unit,
    onToggleRemoteServiceEnabled: (String, Boolean) -> Unit,
    onRenameRemoteDevice: (String, String, DeviceIconKind) -> Unit,
    onConfirmPairing: () -> Unit,
    onRejectPairing: () -> Unit,
    onRevokePairing: (String) -> Unit,
    onRefreshDiscovery: () -> Unit,
    onToggleAutoStart: (Boolean) -> Unit,
    onSelectAutoStartTarget: (String?) -> Unit,
    onToggleRestoreLastOnly: (Boolean) -> Unit,
    onToggleAutoResumeInterruption: (Boolean) -> Unit,
    onSelectBitrate: (AudioBitratePreset) -> Unit,
    onToggleHiRes24Bit: (Boolean) -> Unit,
    onToggleEncrypted: (Boolean) -> Unit,
    onSelectDenoise: (Int) -> Unit,
    onToggleTestTone: (Boolean) -> Unit,
    onSelectIdleAutoStop: (IdleAutoStopPreset) -> Unit,
    onSelectMaxReconnectAttempts: (MaxReconnectAttemptsPreset) -> Unit,
    onSelectAppearanceMode: (AppAppearanceMode) -> Unit,
    onToggleHaptics: (Boolean) -> Unit,
    onToggleDiagnosticLogging: (Boolean) -> Unit,
    onUpdateLocalDeviceName: (String) -> Unit,
    onOpenDiagnostics: (Boolean) -> Unit,
    onResetDiagnostics: () -> Unit,
    onBuildDiagnosticsReport: () -> String,
    onOpenSystemSettings: () -> Unit,
    onDismissError: () -> Unit,
    onDismissPowerSavingNotice: () -> Unit
) {
    val isLargeScreen = widthSizeClass != WindowWidthSizeClass.Compact
    val haptic = LocalHapticFeedback.current
    val performHaptic: () -> Unit = {
        if (state.hapticsEnabled) {
            haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        }
    }

    val selectTabWithHaptic: (AppTab) -> Unit = { tab ->
        performHaptic()
        onSelectTab(tab)
    }
    val toggleSessionWithHaptic: () -> Unit = {
        performHaptic()
        onToggleSession()
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(AirRelayTokens.SurfaceCanvas)
    ) {
        if (isLargeScreen) {
            Row(modifier = Modifier.fillMaxSize()) {
                PadNavigationRail(
                    currentTab = state.currentTab,
                    onSelectTab = selectTabWithHaptic
                )
                MainTabScaffold(
                    state = state,
                    isLargeScreen = true,
                    showBottomBar = false,
                    onSelectTab = selectTabWithHaptic,
                    onToggleSession = toggleSessionWithHaptic,
                    onToggleSendTarget = onToggleSendTarget,
                    onToggleReceiveSource = onToggleReceiveSource,
                    onToggleMic = onToggleMic,
                    onSelectAudioCaptureMode = onSelectAudioCaptureMode,
                    onChangeMicGainPercent = onChangeMicGainPercent,
                    onRequestSystemAudioAuth = onRequestSystemAudioAuth,
                    onSelectInputDevice = onSelectInputDevice,
                    onRequestMicPermission = onRequestMicPermission,
                    onTogglePlayback = onTogglePlayback,
                    onTogglePlaybackMuted = onTogglePlaybackMuted,
                    onChangePlaybackGain = onChangePlaybackGain,
                    onToggleVideoEnabled = onToggleVideoEnabled,
                    onSelectVideoSourceMode = onSelectVideoSourceMode,
                    onSelectVideoResolution = onSelectVideoResolution,
                    onSelectVideoFps = onSelectVideoFps,
                    onSelectVideoBitrate = onSelectVideoBitrate,
                    onToggleCameraMirrored = onToggleCameraMirrored,
                    onToggleBroadcastSystemAudio = onToggleBroadcastSystemAudio,
                    onToggleTorch = onToggleTorch,
                    onFlipCamera = onFlipCamera,
                    onCameraFrameAvailable = onCameraFrameAvailable,
                    onRequestCameraPermission = onRequestCameraPermission,
                    onRequestScreenBroadcast = onRequestScreenBroadcast,
                    onStopVideo = onStopVideo,
                    onBeginPairing = onBeginPairing,
                    onBeginQrPairing = onBeginQrPairing,
                    onBeginManualPairing = onBeginManualPairing,
                    onToggleRemoteServiceEnabled = onToggleRemoteServiceEnabled,
                    onRenameRemoteDevice = onRenameRemoteDevice,
                    onRevokePairing = onRevokePairing,
                    onRefreshDiscovery = onRefreshDiscovery,
                    onToggleAutoStart = onToggleAutoStart,
                    onSelectAutoStartTarget = onSelectAutoStartTarget,
                    onToggleRestoreLastOnly = onToggleRestoreLastOnly,
                    onToggleAutoResumeInterruption = onToggleAutoResumeInterruption,
                    onSelectBitrate = onSelectBitrate,
                    onToggleHiRes24Bit = onToggleHiRes24Bit,
                    onToggleEncrypted = onToggleEncrypted,
                    onSelectDenoise = onSelectDenoise,
                    onToggleTestTone = onToggleTestTone,
                    onSelectIdleAutoStop = onSelectIdleAutoStop,
                    onSelectMaxReconnectAttempts = onSelectMaxReconnectAttempts,
                    onSelectAppearanceMode = onSelectAppearanceMode,
                    onToggleHaptics = onToggleHaptics,
                    onToggleDiagnosticLogging = onToggleDiagnosticLogging,
                    onUpdateLocalDeviceName = onUpdateLocalDeviceName,
                    onOpenDiagnostics = { onOpenDiagnostics(true) },
                    onOpenSystemSettings = onOpenSystemSettings,
                    onDismissError = onDismissError,
                    onDismissPowerSavingNotice = onDismissPowerSavingNotice,
                    modifier = Modifier.weight(1f)
                )
            }
        } else {
            MainTabScaffold(
                state = state,
                isLargeScreen = false,
                showBottomBar = true,
                onSelectTab = selectTabWithHaptic,
                onToggleSession = toggleSessionWithHaptic,
                onToggleSendTarget = onToggleSendTarget,
                onToggleReceiveSource = onToggleReceiveSource,
                onToggleMic = onToggleMic,
                onSelectAudioCaptureMode = onSelectAudioCaptureMode,
                onChangeMicGainPercent = onChangeMicGainPercent,
                onRequestSystemAudioAuth = onRequestSystemAudioAuth,
                onSelectInputDevice = onSelectInputDevice,
                onRequestMicPermission = onRequestMicPermission,
                onTogglePlayback = onTogglePlayback,
                onTogglePlaybackMuted = onTogglePlaybackMuted,
                onChangePlaybackGain = onChangePlaybackGain,
                onToggleVideoEnabled = onToggleVideoEnabled,
                onSelectVideoSourceMode = onSelectVideoSourceMode,
                onSelectVideoResolution = onSelectVideoResolution,
                onSelectVideoFps = onSelectVideoFps,
                onSelectVideoBitrate = onSelectVideoBitrate,
                onToggleCameraMirrored = onToggleCameraMirrored,
                onToggleBroadcastSystemAudio = onToggleBroadcastSystemAudio,
                onToggleTorch = onToggleTorch,
                onFlipCamera = onFlipCamera,
                onCameraFrameAvailable = onCameraFrameAvailable,
                onRequestCameraPermission = onRequestCameraPermission,
                onRequestScreenBroadcast = onRequestScreenBroadcast,
                onStopVideo = onStopVideo,
                onBeginPairing = onBeginPairing,
                onBeginQrPairing = onBeginQrPairing,
                onBeginManualPairing = onBeginManualPairing,
                onToggleRemoteServiceEnabled = onToggleRemoteServiceEnabled,
                onRenameRemoteDevice = onRenameRemoteDevice,
                onRevokePairing = onRevokePairing,
                onRefreshDiscovery = onRefreshDiscovery,
                onToggleAutoStart = onToggleAutoStart,
                onSelectAutoStartTarget = onSelectAutoStartTarget,
                onToggleRestoreLastOnly = onToggleRestoreLastOnly,
                onToggleAutoResumeInterruption = onToggleAutoResumeInterruption,
                onSelectBitrate = onSelectBitrate,
                onToggleHiRes24Bit = onToggleHiRes24Bit,
                onToggleEncrypted = onToggleEncrypted,
                onSelectDenoise = onSelectDenoise,
                onToggleTestTone = onToggleTestTone,
                onSelectIdleAutoStop = onSelectIdleAutoStop,
                onSelectMaxReconnectAttempts = onSelectMaxReconnectAttempts,
                onSelectAppearanceMode = onSelectAppearanceMode,
                onToggleHaptics = onToggleHaptics,
                onToggleDiagnosticLogging = onToggleDiagnosticLogging,
                onUpdateLocalDeviceName = onUpdateLocalDeviceName,
                onOpenDiagnostics = { onOpenDiagnostics(true) },
                onOpenSystemSettings = onOpenSystemSettings,
                onDismissError = onDismissError,
                onDismissPowerSavingNotice = onDismissPowerSavingNotice,
                modifier = Modifier.fillMaxSize()
            )
        }

        state.snapshot?.activePairing?.let { activePairing ->
            PairingConfirmDialog(
                pairing = activePairing,
                onConfirm = onConfirmPairing,
                onReject = onRejectPairing
            )
        }

        if (state.showDiagnosticsSheet) {
            DiagnosticsDialog(
                state = state,
                isLargeScreen = isLargeScreen,
                onResetDiagnostics = onResetDiagnostics,
                onBuildReportText = onBuildDiagnosticsReport,
                onDismiss = { onOpenDiagnostics(false) }
            )
        }

        AnimatedVisibility(
            visible = state.toastNotice != null,
            enter = fadeIn() + slideInVertically { it / 2 },
            exit = fadeOut() + slideOutVertically { it / 2 },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .navigationBarsPadding()
                .padding(
                    bottom = if (isLargeScreen) 28.dp else 92.dp,
                    start = 20.dp,
                    end = 20.dp
                )
        ) {
            state.toastNotice?.let { notice ->
                ToastOverlayPill(notice = notice)
            }
        }
    }
}

@Composable
private fun ToastOverlayPill(notice: ToastNotice) {
    val icon = if (notice.isWarning) AirRelayIcon.Warning else AirRelayIcon.ShieldCheck
    val tint = if (notice.isWarning) AirRelayTokens.StatusAmber else AirRelayTokens.StatusGreen
    val shape = RoundedCornerShape(14.dp)
    Row(
        modifier = Modifier
            .shadow(
                elevation = 10.dp,
                shape = shape,
                ambientColor = Color.Black.copy(alpha = 0.28f),
                spotColor = Color.Black.copy(alpha = 0.28f)
            )
            .clip(shape)
            .background(AirRelayTokens.SurfaceElevated)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        PhosphorIcon(
            icon = icon,
            contentDescription = null,
            size = 16.dp,
            tint = tint
        )
        Text(
            text = notice.message,
            color = AirRelayTokens.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium
        )
    }
}

@Composable
private fun MainTabScaffold(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    showBottomBar: Boolean,
    onSelectTab: (AppTab) -> Unit,
    onToggleSession: () -> Unit,
    onToggleSendTarget: (String, Boolean) -> Unit,
    onToggleReceiveSource: (String, Boolean) -> Unit,
    onToggleMic: (Boolean) -> Unit,
    onSelectAudioCaptureMode: (AudioCaptureMode) -> Unit,
    onChangeMicGainPercent: (Int) -> Unit,
    onRequestSystemAudioAuth: () -> Unit,
    onSelectInputDevice: (String) -> Unit,
    onRequestMicPermission: () -> Unit,
    onTogglePlayback: (Boolean) -> Unit,
    onTogglePlaybackMuted: (Boolean) -> Unit,
    onChangePlaybackGain: (Float) -> Unit,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onSelectVideoSourceMode: (VideoSourceMode) -> Unit,
    onSelectVideoResolution: (VideoResolutionPreset) -> Unit,
    onSelectVideoFps: (VideoFpsPreset) -> Unit,
    onSelectVideoBitrate: (VideoBitratePreset) -> Unit,
    onToggleCameraMirrored: (Boolean) -> Unit,
    onToggleBroadcastSystemAudio: (Boolean) -> Unit,
    onToggleTorch: () -> Unit,
    onFlipCamera: () -> Unit,
    onCameraFrameAvailable: (ImageProxy) -> Unit,
    onRequestCameraPermission: () -> Unit,
    onRequestScreenBroadcast: () -> Unit,
    onStopVideo: () -> Unit,
    onBeginPairing: (String) -> Unit,
    onBeginQrPairing: (String) -> Unit,
    onBeginManualPairing: (String) -> Unit,
    onToggleRemoteServiceEnabled: (String, Boolean) -> Unit,
    onRenameRemoteDevice: (String, String, DeviceIconKind) -> Unit,
    onRevokePairing: (String) -> Unit,
    onRefreshDiscovery: () -> Unit,
    onToggleAutoStart: (Boolean) -> Unit,
    onSelectAutoStartTarget: (String?) -> Unit,
    onToggleRestoreLastOnly: (Boolean) -> Unit,
    onToggleAutoResumeInterruption: (Boolean) -> Unit,
    onSelectBitrate: (AudioBitratePreset) -> Unit,
    onToggleHiRes24Bit: (Boolean) -> Unit,
    onToggleEncrypted: (Boolean) -> Unit,
    onSelectDenoise: (Int) -> Unit,
    onToggleTestTone: (Boolean) -> Unit,
    onSelectIdleAutoStop: (IdleAutoStopPreset) -> Unit,
    onSelectMaxReconnectAttempts: (MaxReconnectAttemptsPreset) -> Unit,
    onSelectAppearanceMode: (AppAppearanceMode) -> Unit,
    onToggleHaptics: (Boolean) -> Unit,
    onToggleDiagnosticLogging: (Boolean) -> Unit,
    onUpdateLocalDeviceName: (String) -> Unit,
    onOpenDiagnostics: () -> Unit,
    onOpenSystemSettings: () -> Unit,
    onDismissError: () -> Unit,
    onDismissPowerSavingNotice: () -> Unit,
    modifier: Modifier = Modifier
) {
    val maxWidth = if (isLargeScreen) 1140.dp else 9999.dp

    Column(modifier = modifier.statusBarsPadding()) {
        TopStatusHeader(
            state = state,
            showStatusPill = state.currentTab != AppTab.STREAM,
            onOpenDiagnostics = onOpenDiagnostics
        )

        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            contentAlignment = Alignment.TopCenter
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = maxWidth)
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = if (isLargeScreen) 24.dp else 16.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                state.snapshot?.inboundTally?.takeIf { it.isActive }?.let { tally ->
                    TallyBanner(tally = tally)
                }

                state.bannerError?.let { errorMessage ->
                    ErrorBanner(message = errorMessage, onDismiss = onDismissError)
                }

                when (state.currentTab) {
                    AppTab.STREAM -> StreamTabScreen(
                        state = state,
                        isLargeScreen = isLargeScreen,
                        onToggleSession = onToggleSession,
                        onToggleSendTarget = onToggleSendTarget,
                        onToggleReceiveSource = onToggleReceiveSource,
                        onGoToDevices = { onSelectTab(AppTab.DEVICES) },
                        onOpenDiagnostics = onOpenDiagnostics,
                        onToggleMic = onToggleMic,
                        onSelectAudioCaptureMode = onSelectAudioCaptureMode,
                        onChangeMicGainPercent = onChangeMicGainPercent,
                        onRequestSystemAudioAuth = onRequestSystemAudioAuth,
                        onSelectInputDevice = onSelectInputDevice,
                        onSelectDenoise = onSelectDenoise,
                        onRequestMicPermission = onRequestMicPermission,
                        onToggleVideoEnabled = onToggleVideoEnabled,
                        onSelectVideoSourceMode = onSelectVideoSourceMode,
                        onGoToVideo = { onSelectTab(AppTab.VIDEO) },
                        onTogglePlayback = onTogglePlayback,
                        onTogglePlaybackMuted = onTogglePlaybackMuted,
                        onChangePlaybackGain = onChangePlaybackGain,
                        onDismissPowerSavingNotice = onDismissPowerSavingNotice
                    )

                    AppTab.VIDEO -> VideoTabScreen(
                        state = state,
                        isLargeScreen = isLargeScreen,
                        onSelectSourceMode = onSelectVideoSourceMode,
                        onSelectResolution = onSelectVideoResolution,
                        onSelectFps = onSelectVideoFps,
                        onSelectBitrate = onSelectVideoBitrate,
                        onToggleCameraMirrored = onToggleCameraMirrored,
                        onToggleBroadcastSystemAudio = onToggleBroadcastSystemAudio,
                        onToggleVideoEnabled = onToggleVideoEnabled,
                        onToggleSession = onToggleSession,
                        onToggleTorch = onToggleTorch,
                        onFlipCamera = onFlipCamera,
                        onCameraFrameAvailable = onCameraFrameAvailable,
                        onRequestCameraPermission = onRequestCameraPermission,
                        onRequestScreenBroadcast = onRequestScreenBroadcast,
                        onStopVideo = onStopVideo
                    )

                    AppTab.DEVICES -> DevicesTabScreen(
                        state = state,
                        isLargeScreen = isLargeScreen,
                        onToggleRemoteServiceEnabled = onToggleRemoteServiceEnabled,
                        onRenameRemoteDevice = onRenameRemoteDevice,
                        onBeginPairing = onBeginPairing,
                        onBeginQrPairing = onBeginQrPairing,
                        onBeginManualPairing = onBeginManualPairing,
                        onRevokePairing = onRevokePairing,
                        onRefreshDiscovery = onRefreshDiscovery,
                        onRequestCameraPermission = onRequestCameraPermission,
                        onOpenSystemSettings = onOpenSystemSettings
                    )

                    AppTab.SETTINGS -> SettingsTabScreen(
                        state = state,
                        isLargeScreen = isLargeScreen,
                        onToggleAutoStart = onToggleAutoStart,
                        onSelectAutoStartTarget = onSelectAutoStartTarget,
                        onToggleRestoreLastOnly = onToggleRestoreLastOnly,
                        onToggleAutoResumeInterruption = onToggleAutoResumeInterruption,
                        onSelectBitrate = onSelectBitrate,
                        onToggleHiRes24Bit = onToggleHiRes24Bit,
                        onToggleEncrypted = onToggleEncrypted,
                        onSelectDenoise = onSelectDenoise,
                        onToggleTestTone = onToggleTestTone,
                        onSelectIdleAutoStop = onSelectIdleAutoStop,
                        onSelectMaxReconnectAttempts = onSelectMaxReconnectAttempts,
                        onSelectAppearanceMode = onSelectAppearanceMode,
                        onToggleHaptics = onToggleHaptics,
                        onToggleDiagnosticLogging = onToggleDiagnosticLogging,
                        onUpdateLocalDeviceName = onUpdateLocalDeviceName,
                        onOpenDiagnostics = onOpenDiagnostics,
                        onOpenSystemSettings = onOpenSystemSettings
                    )
                }

                Spacer(modifier = Modifier.height(16.dp))
            }
        }

        if (showBottomBar) {
            PhoneBottomTabBar(
                currentTab = state.currentTab,
                onSelectTab = onSelectTab
            )
        } else {
            Spacer(modifier = Modifier.navigationBarsPadding())
        }
    }
}

@Composable
private fun TopStatusHeader(
    state: AirRelayUiState,
    showStatusPill: Boolean,
    onOpenDiagnostics: () -> Unit
) {
    val dotColor = when {
        !state.isSessionActive && !state.videoTelemetry.active -> AirRelayTokens.TextMuted
        state.isPausedByInterruption -> AirRelayTokens.StatusAmber
        state.isWaitingForPeerConnection -> AirRelayTokens.StatusAmber
        state.snapshot?.streaming?.status == "reconnecting" -> AirRelayTokens.StatusAmber
        state.snapshot?.streaming?.active == true -> AirRelayTokens.StatusGreen
        state.snapshot?.receiving?.active == true -> AirRelayTokens.AccentCyan
        else -> AirRelayTokens.StatusGreen
    }
    val pillText = when {
        !state.isSessionActive && !state.videoTelemetry.active -> "待机中"
        state.isPausedByInterruption -> "通话避让中"
        state.isWaitingForPeerConnection -> "等待连接"
        state.snapshot?.streaming?.active == true && state.snapshot.receiving.active ->
            state.effectiveLatencyMs?.let { "双向 · $it ms" } ?: "双向串流"
        state.snapshot?.streaming?.active == true ->
            when (state.snapshot.streaming.status) {
                "reconnecting" -> "重连中..."
                "connecting" -> "连接中..."
                else -> state.effectiveLatencyMs?.let { "串流 · $it ms" } ?: "串流中"
            }
        state.snapshot?.receiving?.active == true ->
            state.effectiveLatencyMs?.let { "接收 · $it ms" } ?: "接收音频"
        state.videoTelemetry.active -> "视频 · ${state.videoTelemetry.fps} fps"
        state.isSessionCurrentlyIdle ->
            state.formattedIdleCountdown?.let { "待命 · $it" } ?: "串流待命"
        else -> "串流就绪"
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 18.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = state.currentTab.title,
            color = AirRelayTokens.TextPrimary,
            fontSize = if (state.currentTab == AppTab.STREAM) 26.sp else 22.sp,
            fontWeight = FontWeight.Bold
        )
        if (showStatusPill) {
            Row(
                modifier = Modifier
                    .clip(CircleShape)
                    .background(AirRelayTokens.SurfaceCard)
                    .clickable(onClick = onOpenDiagnostics)
                    .padding(horizontal = 12.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp)
            ) {
                StatusDot(color = dotColor, size = 8.dp)
                Text(
                    text = pillText,
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    fontFamily = FontFamily.Monospace
                )
            }
        }
    }
}

@Composable
private fun PadNavigationRail(
    currentTab: AppTab,
    onSelectTab: (AppTab) -> Unit
) {
    Column(
        modifier = Modifier
            .fillMaxHeight()
            .width(92.dp)
            .background(AirRelayTokens.SurfaceRail)
            .statusBarsPadding()
            .navigationBarsPadding()
            .padding(vertical = 16.dp, horizontal = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        IconBadgeBox(
            icon = AirRelayIcon.Broadcast,
            tint = AirRelayTokens.ActionPrimary,
            background = AirRelayTokens.ActionPrimary.copy(alpha = 0.16f),
            boxSize = 44.dp,
            iconSize = 22.dp,
            cornerRadius = 14.dp
        )
        Spacer(modifier = Modifier.height(10.dp))

        AppTab.entries.forEach { tab ->
            val selected = tab == currentTab
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(14.dp))
                    .background(if (selected) AirRelayTokens.SurfaceElevated else Color.Transparent)
                    .clickable { onSelectTab(tab) }
                    .padding(vertical = 12.dp, horizontal = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(5.dp)
            ) {
                PhosphorIcon(
                    icon = AirRelayIcon.forTab(tab),
                    contentDescription = tab.title,
                    size = 20.dp,
                    tint = if (selected) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary
                )
                Text(
                    text = tab.title,
                    color = if (selected) AirRelayTokens.TextPrimary else AirRelayTokens.TextSecondary,
                    fontSize = 11.sp,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium
                )
            }
        }
    }
}

@Composable
private fun PhoneBottomTabBar(
    currentTab: AppTab,
    onSelectTab: (AppTab) -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(AirRelayTokens.SurfaceRail)
            .navigationBarsPadding()
            .padding(horizontal = 10.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.SpaceAround,
        verticalAlignment = Alignment.CenterVertically
    ) {
        AppTab.entries.forEach { tab ->
            val selected = tab == currentTab
            Column(
                modifier = Modifier
                    .weight(1f)
                    .clip(RoundedCornerShape(12.dp))
                    .background(if (selected) AirRelayTokens.SurfaceElevated else Color.Transparent)
                    .clickable { onSelectTab(tab) }
                    .padding(vertical = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(3.dp)
            ) {
                PhosphorIcon(
                    icon = AirRelayIcon.forTab(tab),
                    contentDescription = tab.title,
                    size = 20.dp,
                    tint = if (selected) AirRelayTokens.ActionPrimary else AirRelayTokens.TextSecondary
                )
                Text(
                    text = tab.title,
                    color = if (selected) AirRelayTokens.TextPrimary else AirRelayTokens.TextSecondary,
                    fontSize = 11.sp,
                    fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium
                )
            }
        }
    }
}

@Composable
private fun TallyBanner(tally: TallyState) {
    val isProgram = tally.onProgram
    val accent = if (isProgram) AirRelayTokens.StatusRed else AirRelayTokens.StatusGreen
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(accent.copy(alpha = 0.14f))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        StatusDot(color = accent, size = 8.dp)
        Text(
            text = if (isProgram) "ON AIR" else "PREVIEW",
            color = accent,
            fontSize = 11.sp,
            fontWeight = FontWeight.Bold,
            fontFamily = FontFamily.Monospace
        )
        Text(
            text = if (isProgram) "正在被远端混音或播出" else "正在被远端监听预览",
            color = AirRelayTokens.TextPrimary,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium
        )
    }
}

@Composable
private fun ErrorBanner(message: String, onDismiss: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(AirRelayTokens.StatusAmber.copy(alpha = 0.14f))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        PhosphorIcon(
            icon = AirRelayIcon.Warning,
            contentDescription = null,
            size = 16.dp,
            tint = AirRelayTokens.StatusAmber
        )
        Text(
            text = message,
            color = AirRelayTokens.TextPrimary,
            fontSize = 12.sp,
            modifier = Modifier.weight(1f)
        )
        Text(
            text = "忽略",
            color = AirRelayTokens.StatusAmber,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.clickable(onClick = onDismiss)
        )
    }
}
