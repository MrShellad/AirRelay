package com.airrelay.android.ui.screens

import androidx.camera.core.CameraSelector
import androidx.camera.core.Preview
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
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.airrelay.android.app.AirRelayUiState
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode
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

/**
 * Tab 2: Video ("视频") — mirrors iOS `VideoTabView`.
 * On Android Pad (`isLargeScreen = true`), renders a side-by-side landscape studio layout:
 * large camera/screen stage on the left, fixed-width controls column on the right.
 */
@Composable
fun VideoTabScreen(
    state: AirRelayUiState,
    isLargeScreen: Boolean,
    onSelectSourceMode: (VideoSourceMode) -> Unit,
    onSelectResolution: (VideoResolutionPreset) -> Unit,
    onFlipCamera: () -> Unit,
    onRequestCameraPermission: () -> Unit,
    onStartCameraStream: () -> Unit,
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
                        previewHeight = 420.dp,
                        onFlipCamera = onFlipCamera,
                        onRequestCameraPermission = onRequestCameraPermission,
                        modifier = Modifier.weight(1f)
                    )
                    Column(
                        modifier = Modifier.width(340.dp),
                        verticalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        VideoSettingsCard(state = state, onSelectResolution = onSelectResolution)
                        CameraStreamStatusCard(state = state, onStartCameraStream = onStartCameraStream, onStopVideo = onStopVideo)
                    }
                }
            } else {
                CameraPreviewCard(
                    state = state,
                    previewHeight = 290.dp,
                    onFlipCamera = onFlipCamera,
                    onRequestCameraPermission = onRequestCameraPermission
                )
                VideoSettingsCard(state = state, onSelectResolution = onSelectResolution)
                CameraStreamStatusCard(state = state, onStartCameraStream = onStartCameraStream, onStopVideo = onStopVideo)
            }
        } else {
            ScreenBroadcastCard(
                state = state,
                onSelectResolution = onSelectResolution,
                onRequestScreenBroadcast = onRequestScreenBroadcast,
                onStopVideo = onStopVideo
            )
        }
    }
}

@Composable
private fun SourceModePickerCard(
    state: AirRelayUiState,
    onSelectSourceMode: (VideoSourceMode) -> Unit
) {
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
                text = if (state.videoTelemetry.active) "H.264 推流中" else "硬件 H.264 编码",
                foreground = if (state.videoTelemetry.active) AirRelayTokens.StatusGreen else AirRelayTokens.AccentCyan,
                background = (if (state.videoTelemetry.active) AirRelayTokens.StatusGreen else AirRelayTokens.AccentCyan).copy(alpha = 0.16f)
            )
        }
        Spacer(modifier = Modifier.height(10.dp))
        SegmentedChoiceBar(
            options = VideoSourceMode.entries.map { it.shortTitle },
            selectedIndex = VideoSourceMode.entries.indexOf(state.videoSourceMode),
            onSelect = { idx -> onSelectSourceMode(VideoSourceMode.entries[idx]) }
        )
    }
}

@Composable
private fun CameraPreviewCard(
    state: AirRelayUiState,
    previewHeight: Dp,
    onFlipCamera: () -> Unit,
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
                        text = "授予相机权限以启用本地取景与硬件编码预览",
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
                if (!state.videoEnabled) {
                    CameraXPreviewSurface(
                        useFrontCamera = state.useFrontCamera,
                        modifier = Modifier.fillMaxSize()
                    )
                } else {
                    Text(
                        text = "正在向电脑推送摄像头画面",
                        color = AirRelayTokens.TextSecondary,
                        modifier = Modifier.align(Alignment.Center)
                    )
                }

                // Top-left status overlay
                Row(
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(10.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.58f))
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    StatusDot(color = if (state.videoTelemetry.active) AirRelayTokens.StatusRed else AirRelayTokens.StatusGreen, size = 7.dp)
                    Text(
                        text = "${if (state.useFrontCamera) "前置" else "后置"} · ${state.videoResolution.label} ${state.videoFps}fps",
                        color = Color.White,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }

                // Top-right camera flip button
                Box(
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(10.dp)
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.58f))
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

@Composable
private fun CameraXPreviewSurface(
    useFrontCamera: Boolean,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }

    DisposableEffect(useFrontCamera, lifecycleOwner) {
        val future = ProcessCameraProvider.getInstance(context)
        val executor = ContextCompat.getMainExecutor(context)
        var disposed = false
        val listener = Runnable {
            if (disposed) return@Runnable
            runCatching {
                val provider = future.get()
                val preview = Preview.Builder().build().also {
                    it.surfaceProvider = previewView.surfaceProvider
                }
                val selector = if (useFrontCamera) {
                    CameraSelector.DEFAULT_FRONT_CAMERA
                } else {
                    CameraSelector.DEFAULT_BACK_CAMERA
                }
                provider.unbindAll()
                provider.bindToLifecycle(lifecycleOwner, selector, preview)
            }
        }
        future.addListener(listener, executor)
        onDispose {
            disposed = true
            if (future.isDone) runCatching { future.get().unbindAll() }
        }
    }

    AndroidView(factory = { previewView }, modifier = modifier)
}

@Composable
private fun VideoSettingsCard(
    state: AirRelayUiState,
    onSelectResolution: (VideoResolutionPreset) -> Unit
) {
    SurfaceCard {
        Text(
            text = "编码档位",
            color = AirRelayTokens.TextPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold
        )
        Spacer(modifier = Modifier.height(10.dp))
        SegmentedChoiceBar(
            options = VideoResolutionPreset.entries.map { "${it.label} · ${state.videoFps}fps" },
            selectedIndex = VideoResolutionPreset.entries.indexOf(state.videoResolution),
            onSelect = { idx -> onSelectResolution(VideoResolutionPreset.entries[idx]) }
        )
        Spacer(modifier = Modifier.height(10.dp))
        Text(
            text = "目标码率 ${state.videoBitrateMbps} Mbps · H.264 Annex-B · UDP 端口 ${(state.snapshot?.servicePort ?: 8899) + 2000}",
            color = AirRelayTokens.TextSecondary,
            fontSize = 12.sp
        )
    }
}

@Composable
private fun CameraStreamStatusCard(
    state: AirRelayUiState,
    onStartCameraStream: () -> Unit,
    onStopVideo: () -> Unit
) {
    SurfaceCard {
        Text(
            text = "摄像头推流说明",
            color = AirRelayTokens.TextPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold
        )
        Spacer(modifier = Modifier.height(6.dp))
        Text(
            text = if (state.videoTelemetry.active) {
                "推送中 · ${state.videoTelemetry.resolutionLabel} · ${state.videoTelemetry.fps} fps"
            } else {
                "${state.videoResolution.label} · ${state.videoFps} fps · ${state.videoBitrateMbps} Mbps，硬件 H.264 编码后推送至电脑预览。"
            },
            color = AirRelayTokens.TextSecondary,
            fontSize = 12.sp,
            lineHeight = 18.sp
        )
        Spacer(modifier = Modifier.height(14.dp))
        AirRelayButton(
            text = if (state.videoEnabled) "停止摄像头推流" else "开始摄像头推流",
            onClick = if (state.videoEnabled) onStopVideo else onStartCameraStream,
            style = if (state.videoEnabled) AirRelayButtonStyle.Destructive else AirRelayButtonStyle.Primary,
            size = AirRelayButtonSize.Standard,
            modifier = Modifier.fillMaxWidth()
        )
    }
}

@Composable
private fun ScreenBroadcastCard(
    state: AirRelayUiState,
    onSelectResolution: (VideoResolutionPreset) -> Unit,
    onRequestScreenBroadcast: () -> Unit,
    onStopVideo: () -> Unit
) {
    val active = state.videoTelemetry.active
    SurfaceCard {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            IconBadgeBox(
                icon = AirRelayIcon.Broadcast,
                tint = if (active) AirRelayTokens.StatusRed else AirRelayTokens.AccentCyan,
                background = (if (active) AirRelayTokens.StatusRed else AirRelayTokens.AccentCyan).copy(alpha = 0.16f)
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "Android 系统屏幕共享",
                    color = AirRelayTokens.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
                Text(
                    text = if (active) {
                        "推送中 · ${state.videoTelemetry.resolutionLabel} · ${state.videoTelemetry.fps} fps"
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
            options = VideoResolutionPreset.entries.map { "${it.label} · ${state.videoFps}fps" },
            selectedIndex = VideoResolutionPreset.entries.indexOf(state.videoResolution),
            onSelect = { idx -> onSelectResolution(VideoResolutionPreset.entries[idx]) }
        )

        Spacer(modifier = Modifier.height(14.dp))
        AirRelayButton(
            text = if (active) "停止屏幕共享" else "开始屏幕共享",
            onClick = { if (active) onStopVideo() else onRequestScreenBroadcast() },
            style = if (active) AirRelayButtonStyle.Destructive else AirRelayButtonStyle.Primary,
            size = AirRelayButtonSize.Standard,
            modifier = Modifier.fillMaxWidth()
        )
    }
}
