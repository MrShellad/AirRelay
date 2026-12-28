package com.airrelay.android.ui.screens

import android.util.Size
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.VideoBitratePreset
import com.airrelay.android.core.VideoFpsPreset
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode
import com.airrelay.android.platform.VideoUdpSender
import com.airrelay.android.ui.components.AirRelayButton
import com.airrelay.android.ui.components.AirRelayButtonSize
import com.airrelay.android.ui.components.AirRelayButtonStyle
import com.airrelay.android.ui.components.IconBadgeBox
import com.airrelay.android.ui.components.SegmentedChoiceBar
import com.airrelay.android.ui.components.StatusBadgePill
import com.airrelay.android.ui.components.StatusDot
import com.airrelay.android.ui.components.SurfaceCard
import com.airrelay.android.ui.theme.AirRelayIcon
import com.airrelay.android.ui.theme.AirRelayTokens
import com.airrelay.android.ui.theme.PhosphorIcon
import java.util.concurrent.Executors

/**
 * Tab 2: Video ("视频") — aligned 1-to-1 with iOS `VideoTabView`:
 * - Live CameraX preview + ImageAnalysis feeding hardware MediaCodec H.264 encoder
 * - Resolution (720p / 1080p), FPS (30 / 60 fps), Bitrate (2 / 4 / 6 / 10 Mbps), Mirror, Torch, Flip
 * - Screen Broadcast (MediaProjection + optional system audio capture)
 * - Master Video Stream toggle + Start/Stop button
 * - Side-by-side studio layout on Android Pad (`isLargeScreen = true`)
 */
@Composable
fun VideoTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onSelectSourceMode: (VideoSourceMode) -> Unit,
    onSelectResolution: (VideoResolutionPreset) -> Unit,
    onSelectFps: (VideoFpsPreset) -> Unit,
    onSelectBitrate: (VideoBitratePreset) -> Unit,
    onToggleCameraMirrored: (Boolean) -> Unit,
    onToggleBroadcastSystemAudio: (Boolean) -> Unit,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onToggleSession: () -> Unit,
    onToggleTorch: () -> Unit,
    onFlipCamera: () -> Unit,
    onCameraFrameAvailable: (ImageProxy) -> Unit,
    onRequestCameraPermission: () -> Unit,
    onRequestScreenBroadcast: () -> Unit,
    onStopVideo: () -> Unit
) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        SourceModePickerCard(state = state, onSelectSourceMode = onSelectSourceMode)

        if (state.videoSourceMode == VideoSourceMode.CAMERA) {
            if (isLargeScreen) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                    verticalAlignment = Alignment.Top
                ) {
                    CameraPreviewCard(
                        state = state,
                        previewHeight = 440.dp,
                        onToggleTorch = onToggleTorch,
                        onFlipCamera = onFlipCamera,
                        onCameraFrameAvailable = onCameraFrameAvailable,
                        onRequestCameraPermission = onRequestCameraPermission,
                        modifier = Modifier.weight(1f)
                    )
                    Column(
                        modifier = Modifier.width(360.dp),
                        verticalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        CameraSettingsCard(
                            state = state,
                            onSelectResolution = onSelectResolution,
                            onSelectFps = onSelectFps,
                            onSelectBitrate = onSelectBitrate,
                            onToggleCameraMirrored = onToggleCameraMirrored
                        )
                        VideoMasterToggleCard(
                            state = state,
                            onToggleVideoEnabled = onToggleVideoEnabled,
                            onToggleSession = onToggleSession
                        )
                    }
                }
            } else {
                CameraPreviewCard(
                    state = state,
                    previewHeight = 290.dp,
                    onToggleTorch = onToggleTorch,
                    onFlipCamera = onFlipCamera,
                    onCameraFrameAvailable = onCameraFrameAvailable,
                    onRequestCameraPermission = onRequestCameraPermission
                )
                CameraSettingsCard(
                    state = state,
                    onSelectResolution = onSelectResolution,
                    onSelectFps = onSelectFps,
                    onSelectBitrate = onSelectBitrate,
                    onToggleCameraMirrored = onToggleCameraMirrored
                )
                VideoMasterToggleCard(
                    state = state,
                    onToggleVideoEnabled = onToggleVideoEnabled,
                    onToggleSession = onToggleSession
                )
            }
        } else {
            ScreenBroadcastCard(
                state = state,
                onSelectResolution = onSelectResolution,
                onSelectFps = onSelectFps,
                onToggleBroadcastSystemAudio = onToggleBroadcastSystemAudio,
                onRequestScreenBroadcast = onRequestScreenBroadcast,
                onStopVideo = onStopVideo
            )
            VideoMasterToggleCard(
                state = state,
                onToggleVideoEnabled = onToggleVideoEnabled,
                onToggleSession = onToggleSession
            )
        }
    }
}

@Composable
private fun SourceModePickerCard(
    state: AirRelayUiState,
    onSelectSourceMode: (VideoSourceMode) -> Unit
) {
    val port = VideoUdpSender.videoPortFor(state.snapshot?.servicePort ?: 8899)
    val badgeText = when {
        state.videoTelemetry.active -> "推流中 · $port"
        state.videoSourceMode == VideoSourceMode.CAMERA -> "MediaCodec H.264"
        else -> "MediaProjection 录屏"
    }
    SurfaceCard(contentPadding = 14.dp) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text(
                text = "采集方式",
                color = AirRelayTokens.TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium
            )
            StatusBadgePill(
                text = badgeText,
                foreground = if (state.videoTelemetry.active) AirRelayTokens.StatusGreen else AirRelayTokens.AccentCyan,
                background = (if (state.videoTelemetry.active) AirRelayTokens.StatusGreen else AirRelayTokens.AccentCyan).copy(alpha = 0.16f)
            )
        }
        Spacer(modifier = Modifier.height(10.dp))
        SegmentedChoiceBar(
            options = VideoSourceMode.entries.map { it.shortTitle },
            selectedIndex = VideoSourceMode.entries.indexOf(state.videoSourceMode).coerceAtLeast(0),
            onSelect = { idx -> onSelectSourceMode(VideoSourceMode.entries[idx]) }
        )
    }
}

@Composable
private fun CameraPreviewCard(
    state: AirRelayUiState,
    previewHeight: Dp,
    onToggleTorch: () -> Unit,
    onFlipCamera: () -> Unit,
    onCameraFrameAvailable: (ImageProxy) -> Unit,
    onRequestCameraPermission: () -> Unit,
    modifier: Modifier = Modifier
) {
    SurfaceCard(modifier = modifier, contentPadding = 12.dp) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(previewHeight)
                .clip(RoundedCornerShape(14.dp))
                .background(AirRelayTokens.SurfaceElevated)
        ) {
            if (!state.hasCameraPermission) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(24.dp),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally
                ) {
                    IconBadgeBox(
                        icon = AirRelayIcon.VideoCamera,
                        tint = AirRelayTokens.TextSecondary,
                        background = AirRelayTokens.SurfacePill,
                        boxSize = 48.dp,
                        iconSize = 24.dp,
                        cornerRadius = 14.dp
                    )
                    Spacer(modifier = Modifier.height(12.dp))
                    Text(
                        text = "未获得相机访问权限",
                        color = AirRelayTokens.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Spacer(modifier = Modifier.height(6.dp))
                    Text(
                        text = "授予相机权限以启用摄像头预览与硬件 H.264 推流",
                        color = AirRelayTokens.TextSecondary,
                        fontSize = 12.sp,
                        textAlign = TextAlign.Center
                    )
                    Spacer(modifier = Modifier.height(14.dp))
                    AirRelayButton(
                        text = "授予相机权限",
                        onClick = onRequestCameraPermission,
                        style = AirRelayButtonStyle.Primary,
                        size = AirRelayButtonSize.Compact
                    )
                }
            } else {
                CameraXPreviewAndEncoderSurface(
                    useFrontCamera = state.useFrontCamera,
                    torchEnabled = state.torchEnabled,
                    resolution = state.videoResolution,
                    onFrameAvailable = onCameraFrameAvailable,
                    modifier = Modifier.fillMaxSize()
                )

                val overlayText = if (state.videoTelemetry.active && state.videoTelemetry.fps > 0) {
                    "LIVE · ${state.videoTelemetry.fps}/${state.videoFps.fps} fps"
                } else {
                    "${if (state.useFrontCamera) "前置" else "后置"} · ${state.videoResolution.label} ${state.videoFps.label}"
                }

                Row(
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(10.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.60f))
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    StatusDot(
                        color = if (state.videoTelemetry.active) AirRelayTokens.StatusRed else AirRelayTokens.StatusGreen,
                        size = 7.dp
                    )
                    Text(
                        text = overlayText,
                        color = Color.White,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace
                    )
                }

                Row(
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(10.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    if (!state.useFrontCamera) {
                        Box(
                            modifier = Modifier
                                .clip(CircleShape)
                                .background(if (state.torchEnabled) AirRelayTokens.StatusAmber else Color.Black.copy(alpha = 0.60f))
                                .clickable(onClick = onToggleTorch)
                                .padding(horizontal = 11.dp, vertical = 7.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                text = if (state.torchEnabled) "关灯" else "补光",
                                color = if (state.torchEnabled) Color.Black else Color.White,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }

                    Box(
                        modifier = Modifier
                            .size(34.dp)
                            .clip(CircleShape)
                            .background(Color.Black.copy(alpha = 0.60f))
                            .clickable(onClick = onFlipCamera),
                        contentAlignment = Alignment.Center
                    ) {
                        PhosphorIcon(
                            icon = AirRelayIcon.Refresh,
                            contentDescription = "切换前后摄像头",
                            size = 16.dp,
                            tint = Color.White
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun CameraXPreviewAndEncoderSurface(
    useFrontCamera: Boolean,
    torchEnabled: Boolean,
    resolution: VideoResolutionPreset,
    onFrameAvailable: (ImageProxy) -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }
    var boundCamera by remember { mutableStateOf<Camera?>(null) }

    DisposableEffect(torchEnabled, boundCamera) {
        runCatching { boundCamera?.cameraControl?.enableTorch(torchEnabled) }
        onDispose {}
    }

    DisposableEffect(useFrontCamera, resolution, lifecycleOwner) {
        val analysisExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "airrelay-cam-encode").apply { isDaemon = true }
        }
        val future = ProcessCameraProvider.getInstance(context)
        val mainExecutor = ContextCompat.getMainExecutor(context)
        val listener = Runnable {
            runCatching {
                val provider = future.get()
                val preview = Preview.Builder().build().also {
                    it.surfaceProvider = previewView.surfaceProvider
                }
                val resSelector = ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(
                            Size(resolution.width, resolution.height),
                            ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER
                        )
                    )
                    .build()
                val analysis = ImageAnalysis.Builder()
                    .setResolutionSelector(resSelector)
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                    .also { useCase ->
                        useCase.setAnalyzer(analysisExecutor) { image ->
                            try {
                                onFrameAvailable(image)
                            } finally {
                                image.close()
                            }
                        }
                    }

                val selector = if (useFrontCamera) {
                    CameraSelector.DEFAULT_FRONT_CAMERA
                } else {
                    CameraSelector.DEFAULT_BACK_CAMERA
                }
                provider.unbindAll()
                boundCamera = provider.bindToLifecycle(lifecycleOwner, selector, preview, analysis)
            }
        }
        future.addListener(listener, mainExecutor)
        onDispose {
            runCatching { boundCamera?.cameraControl?.enableTorch(false) }
            runCatching { future.get().unbindAll() }
            analysisExecutor.shutdown()
        }
    }

    AndroidView(factory = { previewView }, modifier = modifier)
}

@Composable
private fun CameraSettingsCard(
    state: AirRelayUiState,
    onSelectResolution: (VideoResolutionPreset) -> Unit,
    onSelectFps: (VideoFpsPreset) -> Unit,
    onSelectBitrate: (VideoBitratePreset) -> Unit,
    onToggleCameraMirrored: (Boolean) -> Unit
) {
    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(text = "分辨率", color = AirRelayTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Text(text = state.videoResolution.label, color = AirRelayTokens.TextSecondary, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
        }
        Spacer(modifier = Modifier.height(8.dp))
        SegmentedChoiceBar(
            options = VideoResolutionPreset.entries.map { it.label },
            selectedIndex = VideoResolutionPreset.entries.indexOf(state.videoResolution).coerceAtLeast(0),
            onSelect = { idx -> onSelectResolution(VideoResolutionPreset.entries[idx]) }
        )

        Spacer(modifier = Modifier.height(14.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(text = "帧率", color = AirRelayTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Text(text = state.videoFps.label, color = AirRelayTokens.TextSecondary, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
        }
        Spacer(modifier = Modifier.height(8.dp))
        SegmentedChoiceBar(
            options = VideoFpsPreset.entries.map { it.label },
            selectedIndex = VideoFpsPreset.entries.indexOf(state.videoFps).coerceAtLeast(0),
            onSelect = { idx -> onSelectFps(VideoFpsPreset.entries[idx]) }
        )

        Spacer(modifier = Modifier.height(14.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(text = "目标码率 (MediaCodec H.264)", color = AirRelayTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            Text(text = state.videoBitrate.label, color = AirRelayTokens.ActionPrimary, fontSize = 12.sp, fontWeight = FontWeight.SemiBold, fontFamily = FontFamily.Monospace)
        }
        Spacer(modifier = Modifier.height(8.dp))
        SegmentedChoiceBar(
            options = VideoBitratePreset.entries.map { it.shortLabel },
            selectedIndex = VideoBitratePreset.entries.indexOf(state.videoBitrate).coerceAtLeast(0),
            onSelect = { idx -> onSelectBitrate(VideoBitratePreset.entries[idx]) }
        )

        Spacer(modifier = Modifier.height(14.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(text = "前置摄像头镜像", color = AirRelayTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                Text(text = "仅在使用前置镜头推流时生效", color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
            }
            Switch(
                checked = state.cameraMirrored,
                onCheckedChange = onToggleCameraMirrored,
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = AirRelayTokens.StatusGreen,
                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
        }
    }
}

@Composable
private fun ScreenBroadcastCard(
    state: AirRelayUiState,
    onSelectResolution: (VideoResolutionPreset) -> Unit,
    onSelectFps: (VideoFpsPreset) -> Unit,
    onToggleBroadcastSystemAudio: (Boolean) -> Unit,
    onRequestScreenBroadcast: () -> Unit,
    onStopVideo: () -> Unit
) {
    val active = state.videoTelemetry.active
    SurfaceCard {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            IconBadgeBox(
                icon = AirRelayIcon.Broadcast,
                tint = if (active) AirRelayTokens.StatusRed else AirRelayTokens.ActionPrimary,
                background = (if (active) AirRelayTokens.StatusRed else AirRelayTokens.ActionPrimary).copy(alpha = 0.16f)
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = if (active) "屏幕录制广播运行中" else "Android 系统屏幕共享",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    text = if (active) {
                        "${state.videoTelemetry.resolutionLabel} · ${state.videoTelemetry.fps} fps · TCP AVS1"
                    } else {
                        "基于 MediaProjection + MediaCodec 硬件 H.264 直出"
                    },
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp
                )
            }
        }

        Spacer(modifier = Modifier.height(14.dp))
        SegmentedChoiceBar(
            options = VideoResolutionPreset.entries.map { it.label },
            selectedIndex = VideoResolutionPreset.entries.indexOf(state.videoResolution).coerceAtLeast(0),
            onSelect = { idx -> onSelectResolution(VideoResolutionPreset.entries[idx]) }
        )
        Spacer(modifier = Modifier.height(10.dp))
        SegmentedChoiceBar(
            options = VideoFpsPreset.entries.map { it.label },
            selectedIndex = VideoFpsPreset.entries.indexOf(state.videoFps).coerceAtLeast(0),
            onSelect = { idx -> onSelectFps(VideoFpsPreset.entries[idx]) }
        )

        Spacer(modifier = Modifier.height(14.dp))
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
                Text(text = "录屏时同时采集手机系统声音", color = AirRelayTokens.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                Text(text = "通过 AudioPlaybackCapture 将整机音频送入主通道发往电脑", color = AirRelayTokens.TextSecondary, fontSize = 12.sp)
            }
            Switch(
                checked = state.broadcastSystemAudioEnabled,
                onCheckedChange = onToggleBroadcastSystemAudio,
                colors = SwitchDefaults.colors(
                    checkedThumbColor = Color.White,
                    checkedTrackColor = AirRelayTokens.StatusGreen,
                    uncheckedThumbColor = AirRelayTokens.TextSecondary,
                    uncheckedTrackColor = AirRelayTokens.SurfaceElevated
                )
            )
        }

        Spacer(modifier = Modifier.height(14.dp))
        AirRelayButton(
            text = if (active) "停止录屏" else "开始录屏",
            onClick = { if (active) onStopVideo() else onRequestScreenBroadcast() },
            style = if (active) AirRelayButtonStyle.Destructive else AirRelayButtonStyle.Primary,
            size = AirRelayButtonSize.Standard,
            modifier = Modifier.fillMaxWidth()
        )
    }
}

@Composable
private fun VideoMasterToggleCard(
    state: AirRelayUiState,
    onToggleVideoEnabled: (Boolean) -> Unit,
    onToggleSession: () -> Unit
) {
    SurfaceCard {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
                Text(text = "启用视频采集推流", color = AirRelayTokens.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Bold)
                Text(
                    text = if (state.videoEnabled) {
                        if (state.isSessionActive) "已随主串流同步运行，关闭即自动停止" else "已启用，点击下方开始串流后生效"
                    } else {
                        "开启后将随主串流开关同步采集推流"
                    },
                    color = AirRelayTokens.TextSecondary,
                    fontSize = 12.sp
                )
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
        Spacer(modifier = Modifier.height(14.dp))
        AirRelayButton(
            text = if (state.isSessionActive) "停止串流" else "开始串流",
            onClick = {
                if (!state.isSessionActive && !state.videoEnabled) {
                    onToggleVideoEnabled(true)
                }
                onToggleSession()
            },
            style = if (state.isSessionActive) AirRelayButtonStyle.Destructive else AirRelayButtonStyle.Primary,
            size = AirRelayButtonSize.Large,
            leadingIcon = if (state.isSessionActive) AirRelayIcon.Stop else AirRelayIcon.Play,
            modifier = Modifier.fillMaxWidth()
        )
    }
}
