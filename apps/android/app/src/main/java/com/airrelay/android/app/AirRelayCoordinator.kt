package com.airrelay.android.app

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.camera.core.ImageProxy
import androidx.core.content.ContextCompat
import com.airrelay.android.core.AirRelayCoreBridge
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AppTab
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.DeviceIconKind
import com.airrelay.android.core.DiagnosticLogEntry
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.core.MobileCoreConfigPayload
import com.airrelay.android.core.MobileCoreSnapshot
import com.airrelay.android.core.PairedDevice
import com.airrelay.android.core.RemoteInputDevicePayload
import com.airrelay.android.core.VideoBitratePreset
import com.airrelay.android.core.VideoFpsPreset
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode
import com.airrelay.android.core.VideoStreamTelemetry
import com.airrelay.android.platform.AudioCaptureService
import com.airrelay.android.platform.AudioInterruptionMonitor
import com.airrelay.android.platform.AudioPlaybackService
import com.airrelay.android.platform.NetworkRecoveryMonitor
import com.airrelay.android.platform.NsdDiscoveryService
import com.airrelay.android.platform.VideoHardwareEncoder
import com.airrelay.android.platform.VideoUdpSender
import com.airrelay.android.service.AirRelayForegroundService
import com.airrelay.android.service.MediaProjectionAcquireResult
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.log10

data class ToastNotice(
    val id: Long,
    val message: String,
    val isWarning: Boolean = false
)

data class AirRelayUiState(
    val currentTab: AppTab = AppTab.STREAM,
    val snapshot: MobileCoreSnapshot? = null,
    val localDeviceName: String = "Android",
    val selectedTargetDeviceId: String? = null,
    val enabledRemoteServiceIds: Set<String> = emptySet(),
    val sendTargetDeviceIds: Set<String> = emptySet(),
    val receiveSourceDeviceIds: Set<String> = emptySet(),
    val remoteDeviceAliases: Map<String, String> = emptyMap(),
    val remoteDeviceIcons: Map<String, DeviceIconKind> = emptyMap(),
    val isRefreshingDiscovery: Boolean = false,
    val isSessionActive: Boolean = false,
    val isPausedByInterruption: Boolean = false,
    val isSessionCurrentlyIdle: Boolean = false,
    val idleRemainingSeconds: Long? = null,
    val powerSavingNotice: String? = null,
    // Audio capture & playback
    val micEnabled: Boolean = true,
    val audioCaptureMode: AudioCaptureMode = AudioCaptureMode.MICROPHONE,
    val micGainPercent: Int = 100,
    val hasSystemAudioAuth: Boolean = false,
    val isSystemAudioActive: Boolean = false,
    val playbackEnabled: Boolean = false,
    val playbackMuted: Boolean = false,
    val playbackGain: Float = 1.0f,
    val bitratePreset: AudioBitratePreset = AudioBitratePreset.OPUS_128,
    val encryptedTransport: Boolean = false,
    val denoiseLevel: Int = 0,
    val testToneEnabled: Boolean = false,
    // Launch & automation
    val autoStartStreamingOnLaunch: Boolean = false,
    val autoStartTargetDeviceId: String? = null,
    val restoreLastSessionStateOnly: Boolean = false,
    val autoResumeAfterInterruption: Boolean = true,
    // Power & reconnect protection
    val idleAutoStopPreset: IdleAutoStopPreset = IdleAutoStopPreset.MIN_15,
    val maxReconnectAttempts: MaxReconnectAttemptsPreset = MaxReconnectAttemptsPreset.TIMES_5,
    // Appearance & feedback
    val appearanceMode: AppAppearanceMode = AppAppearanceMode.DARK,
    val hapticsEnabled: Boolean = true,
    val diagnosticLoggingEnabled: Boolean = true,
    // Hardware & video
    val inputDevices: List<RemoteInputDevicePayload> = emptyList(),
    val selectedInputDeviceId: String? = null,
    val videoSourceMode: VideoSourceMode = VideoSourceMode.CAMERA,
    val videoResolution: VideoResolutionPreset = VideoResolutionPreset.HD_720P,
    val videoFps: VideoFpsPreset = VideoFpsPreset.FPS_30,
    val videoBitrate: VideoBitratePreset = VideoBitratePreset.MBPS_4,
    val cameraMirrored: Boolean = false,
    val broadcastSystemAudioEnabled: Boolean = true,
    val useFrontCamera: Boolean = false,
    val torchEnabled: Boolean = false,
    val videoEnabled: Boolean = false,
    val isVideoStreaming: Boolean = false,
    val isRemoteVideoSubscribed: Boolean = true,
    val videoTelemetry: VideoStreamTelemetry = VideoStreamTelemetry(),
    // Permissions & overlays
    val hasMicPermission: Boolean = false,
    val hasCameraPermission: Boolean = false,
    val hasNotificationPermission: Boolean = true,
    val bannerError: String? = null,
    val toastNotice: ToastNotice? = null,
    val showDiagnosticsSheet: Boolean = false,
    val diagnosticLogs: List<DiagnosticLogEntry> = emptyList()
) {
    val selectedTargetDevice: PairedDevice?
        get() = snapshot?.pairedDevices?.firstOrNull { it.deviceId == selectedTargetDeviceId }
            ?: snapshot?.pairedDevices?.firstOrNull { it.online }
            ?: snapshot?.pairedDevices?.firstOrNull()

    val sendTargetDevices: List<PairedDevice>
        get() = snapshot?.pairedDevices?.filter { sendTargetDeviceIds.contains(it.deviceId) }.orEmpty()

    val receiveSourceDevices: List<PairedDevice>
        get() = snapshot?.pairedDevices?.filter { receiveSourceDeviceIds.contains(it.deviceId) }.orEmpty()

    val enabledRemoteServices: List<PairedDevice>
        get() = snapshot?.pairedDevices?.filter { enabledRemoteServiceIds.contains(it.deviceId) }.orEmpty()

    val primaryOnlineSendTarget: PairedDevice?
        get() {
            val sendTargets = sendTargetDevices
            return sendTargets.firstOrNull { it.deviceId == selectedTargetDeviceId && it.online }
                ?: sendTargets.firstOrNull { it.online }
        }

    val hasOnlineReceiveSource: Boolean
        get() = receiveSourceDevices.any { it.online } || (snapshot?.receiving?.active == true)

    val isWaitingForPeerConnection: Boolean
        get() = isSessionActive && !isPausedByInterruption && primaryOnlineSendTarget == null && !hasOnlineReceiveSource

    fun displayNameFor(device: PairedDevice): String =
        remoteDeviceAliases[device.deviceId]?.takeIf { it.isNotBlank() } ?: device.displayName

    fun iconKindFor(device: PairedDevice): DeviceIconKind =
        remoteDeviceIcons[device.deviceId]
            ?: DeviceIconKind.infer(device.resolvedKind, displayNameFor(device))

    fun isRemoteServiceEnabled(deviceId: String): Boolean = enabledRemoteServiceIds.contains(deviceId)
    fun isSendTargetEnabled(deviceId: String): Boolean = sendTargetDeviceIds.contains(deviceId)
    fun isReceiveSourceEnabled(deviceId: String): Boolean = receiveSourceDeviceIds.contains(deviceId)

    val effectiveLatencyMs: Int?
        get() = snapshot?.streaming?.latencyMs ?: snapshot?.receiving?.latencyMs

    val micGainDbText: String
        get() {
            if (micGainPercent <= 0) return "-∞ dB"
            val db = 20.0 * log10(micGainPercent / 100.0)
            return if (db >= 0) "+%.1f dB".format(db) else "%.1f dB".format(db)
        }

    val formattedIdleCountdown: String?
        get() {
            val sec = idleRemainingSeconds ?: return null
            val clamped = sec.coerceAtLeast(0)
            return "%02d:%02d".format(clamped / 60, clamped % 60)
        }

    val autoStartTargetDisplayName: String
        get() {
            val targetId = autoStartTargetDeviceId ?: return "上次使用的设备"
            return snapshot?.pairedDevices?.firstOrNull { it.deviceId == targetId }?.let(::displayNameFor)
                ?: "上次使用的设备"
        }
}

/**
 * Application orchestration layer for Android (aligned with `apps/ios/Sources/App/AirRelayCoordinator.swift`).
 * Owns Rust core bridge, NSD discovery, audio/video platform adapters, MediaProjection system audio,
 * CameraX H.264 streaming, AudioFocus interruption recovery, launch automation, idle power-saving,
 * reconnect limits, diagnostics logging, and foreground service state.
 */
class AirRelayCoordinator(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = AirRelayPreferences(appContext)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val _uiState = MutableStateFlow(
        AirRelayUiState(
            localDeviceName = prefs.customDeviceName ?: buildDefaultDeviceName(),
            selectedTargetDeviceId = prefs.lastUsedTargetDeviceId,
            enabledRemoteServiceIds = prefs.sendTargetDeviceIds + prefs.receiveSourceDeviceIds,
            sendTargetDeviceIds = prefs.sendTargetDeviceIds,
            receiveSourceDeviceIds = prefs.receiveSourceDeviceIds,
            micEnabled = prefs.micEnabled,
            audioCaptureMode = prefs.audioCaptureMode,
            micGainPercent = prefs.micGainPercent,
            playbackEnabled = prefs.playbackEnabled,
            playbackMuted = prefs.playbackMuted,
            playbackGain = prefs.playbackGain,
            bitratePreset = prefs.bitratePreset,
            encryptedTransport = prefs.encryptedTransport,
            denoiseLevel = prefs.denoiseLevel,
            autoStartStreamingOnLaunch = prefs.autoStartStreamingOnLaunch,
            autoStartTargetDeviceId = prefs.autoStartTargetDeviceId,
            restoreLastSessionStateOnly = prefs.restoreLastSessionStateOnly,
            autoResumeAfterInterruption = prefs.autoResumeAfterInterruption,
            idleAutoStopPreset = prefs.idleAutoStopPreset,
            maxReconnectAttempts = prefs.maxReconnectAttempts,
            appearanceMode = prefs.appearanceMode,
            hapticsEnabled = prefs.hapticsEnabled,
            diagnosticLoggingEnabled = prefs.diagnosticLoggingEnabled,
            selectedInputDeviceId = prefs.selectedInputDeviceId,
            videoSourceMode = prefs.videoSourceMode,
            videoResolution = prefs.videoResolution,
            videoFps = prefs.videoFps,
            videoBitrate = prefs.videoBitrate,
            cameraMirrored = prefs.cameraMirrored,
            broadcastSystemAudioEnabled = prefs.broadcastSystemAudioEnabled,
            useFrontCamera = prefs.useFrontCamera,
            videoEnabled = prefs.videoEnabled
        )
    )
    val uiState: StateFlow<AirRelayUiState> = _uiState.asStateFlow()

    private var bridge: AirRelayCoreBridge? = null
    private var pollJob: Job? = null
    private var nsdRegisteredPort: Int = -1
    private var lastRemoteMicSeq: ULong = 0uL
    private var lastRemotePlaybackSeq: ULong = 0uL
    private var lastRemoteVideoSeq: ULong = 0uL
    private var lastRemoteVideoSubSeq: ULong = 0uL
    private var lastRemoteKeyframeSeq: ULong = 0uL
    private var lastHealthPushMs: Long = 0L
    private var lastSeenRustError: String? = null
    private var lastSeenPairingOutcome: String? = null
    private var hadActivePairing: Boolean = false
    private var hasEvaluatedLaunchAutoStart = false
    private var idleSinceElapsedMs: Long? = null
    private var lastReceivingActiveElapsedMs: Long = 0L

    private val nsdDiscovery = NsdDiscoveryService(
        context = appContext,
        onPeerResolved = { hostIp, port, txt ->
            bridge?.upsertDiscoveredPeer(hostIp, port, txt)
        },
        onPeerLost = { deviceId ->
            bridge?.removeDiscoveredPeer(deviceId)
        }
    )

    private val audioCapture = AudioCaptureService(appContext) { samples, count ->
        bridge?.pushAudioF32(samples, count)
    }

    private val audioPlayback = AudioPlaybackService { outSamples, maxSamples ->
        bridge?.pullAudioF32(outSamples, maxSamples) ?: 0
    }

    private val interruptionMonitor = AudioInterruptionMonitor(
        context = appContext,
        onInterruptionBegan = { handleAudioInterruptionBegan() },
        onInterruptionEnded = { handleAudioInterruptionEnded() }
    )

    private val networkMonitor = NetworkRecoveryMonitor(
        context = appContext,
        onNetworkAvailable = {
            scope.launch {
                appendLog("局域网连接已恢复，正在刷新发现与串流")
                refreshDiscovery()
                val state = _uiState.value
                val target = state.selectedTargetDevice
                if (state.isSessionActive && !state.isPausedByInterruption && state.micEnabled && target != null) {
                    bridge?.startMicStream(target.deviceId)
                }
            }
        },
        onNetworkLost = {
            appendLog("检测到局域网断开", isWarning = true)
        }
    )

    private val videoSender = VideoUdpSender()

    @Volatile
    private var cameraEncoder: VideoHardwareEncoder? = null
    private var screenEncoder: VideoHardwareEncoder? = null
    private var mediaProjection: MediaProjection? = null
    private var mediaProjectionCallback: MediaProjection.Callback? = null
    private var virtualDisplay: VirtualDisplay? = null

    private val logTimeFormatter = SimpleDateFormat("HH:mm:ss", Locale.getDefault())

    init {
        audioCapture.setMicGainPercent(prefs.micGainPercent)
        refreshPermissions()
        networkMonitor.start()
        startCoreEngine()
        observeForegroundStopRequests()
        observeMediaProjectionResults()
    }

    private fun appendLog(message: String, isWarning: Boolean = false) {
        if (!_uiState.value.diagnosticLoggingEnabled) return
        val entry = DiagnosticLogEntry(
            timestamp = logTimeFormatter.format(Date()),
            message = message,
            isWarning = isWarning
        )
        _uiState.update { state ->
            val updated = (listOf(entry) + state.diagnosticLogs).take(80)
            state.copy(diagnosticLogs = updated)
        }
    }

    private fun startCoreEngine() {
        val storageFile = File(appContext.filesDir, "airrelay_paired_devices.json")
        val state = _uiState.value
        val config = MobileCoreConfigPayload(
            deviceName = state.localDeviceName,
            storagePath = storageFile.absolutePath,
            preferredPort = 8899,
            transportHint = "wifi",
            encryptedTransport = state.encryptedTransport
        )
        AirRelayCoreBridge.create(config)
            .onSuccess { created ->
                bridge = created
                created.setBitrateKbps(state.bitratePreset.kbps)
                created.setEncryptedTransport(state.encryptedTransport)
                created.setDenoiseLevel(state.denoiseLevel)
                created.setPlaybackMuted(state.playbackMuted)
                created.setPlaybackGain(state.playbackGain)
                state.selectedInputDeviceId?.let { audioCapture.selectPreferredDevice(it) }
                refreshInputDevices()
                appendLog("Rust 核心已启动（${state.localDeviceName}）")
                startPolling()
            }
            .onFailure { err ->
                val msg = err.message ?: "启动 Rust 核心失败"
                appendLog(msg, isWarning = true)
                _uiState.update { it.copy(bannerError = msg) }
            }
    }

    private fun observeForegroundStopRequests() {
        scope.launch {
            AirRelayForegroundService.stopRequests.collect {
                appendLog("从系统通知栏停止串流")
                stopAllStreaming(userInitiated = true)
            }
        }
    }

    private fun observeMediaProjectionResults() {
        scope.launch {
            AirRelayForegroundService.mediaProjectionResults.collect { result ->
                when (result) {
                    is MediaProjectionAcquireResult.Success -> {
                        onMediaProjectionAcquired(result.projection, result.startScreenVideo)
                    }
                    is MediaProjectionAcquireResult.Failure -> {
                        appendLog(result.reason, isWarning = true)
                        _uiState.update {
                            it.copy(
                                hasSystemAudioAuth = false,
                                isSystemAudioActive = false,
                                bannerError = result.reason
                            )
                        }
                        syncForegroundService()
                    }
                }
            }
        }
    }

    private fun startPolling() {
        pollJob?.cancel()
        pollJob = scope.launch {
            while (isActive) {
                val snap = bridge?.pollSnapshot()
                if (snap != null) {
                    if (snap.servicePort != nsdRegisteredPort && snap.servicePort > 0) {
                        nsdRegisteredPort = snap.servicePort
                        nsdDiscovery.start(
                            serviceType = snap.bonjourServiceType,
                            serviceName = snap.localDeviceName,
                            port = snap.servicePort,
                            txtRecords = snap.bonjourTxtRecords
                        )
                        appendLog("mDNS/NSD 已广播端口 ${snap.servicePort}")
                    }
                    applyRemoteControlSignals(snap)
                    val videoTel = videoSender.telemetry()

                    val newRustError = snap.lastError?.takeIf { it.isNotBlank() && it != lastSeenRustError }
                    if (newRustError != null) {
                        lastSeenRustError = newRustError
                        appendLog("核心错误：$newRustError", isWarning = true)
                    }
                    val hasActivePairing = snap.activePairing != null
                    val pairingJustEnded = hadActivePairing && !hasActivePairing
                    hadActivePairing = hasActivePairing
                    val currentOutcome = snap.lastPairingOutcome?.takeIf { it.isNotBlank() }
                    val newOutcome = currentOutcome?.takeIf { it != lastSeenPairingOutcome || pairingJustEnded }
                    if (newOutcome != null) {
                        lastSeenPairingOutcome = newOutcome
                        val isWarning = newOutcome.contains("取消") || newOutcome.contains("失败") || newOutcome.contains("拒绝")
                        appendLog("配对状态：$newOutcome", isWarning = isWarning)
                        showToast(newOutcome, isWarning = isWarning)
                    }

                    _uiState.update { state ->
                        val pairedIds = snap.pairedDevices.map { it.deviceId }.toSet()
                        val resolvedTargetId = state.selectedTargetDeviceId
                            ?.takeIf { id -> pairedIds.contains(id) }
                            ?: snap.pairedDevices.firstOrNull { it.online }?.deviceId
                            ?: snap.pairedDevices.firstOrNull()?.deviceId
                        val nextSend = if (!prefs.hasSavedRoutingState && state.sendTargetDeviceIds.isEmpty() && resolvedTargetId != null) {
                            setOf(resolvedTargetId)
                        } else {
                            state.sendTargetDeviceIds.intersect(pairedIds)
                        }
                        val nextRecv = if (!prefs.hasSavedRoutingState && state.receiveSourceDeviceIds.isEmpty() && resolvedTargetId != null) {
                            setOf(resolvedTargetId)
                        } else {
                            state.receiveSourceDeviceIds.intersect(pairedIds)
                        }
                        val nextEnabled = nextSend + nextRecv
                        val aliases = prefs.loadAllAliases(pairedIds)
                        val icons = prefs.loadAllDeviceIcons(pairedIds)
                        val syncedMuted = snap.receiving.muted
                        if (syncedMuted != state.playbackMuted) {
                            prefs.playbackMuted = syncedMuted
                        }
                        val syncedBitrate = AudioBitratePreset.entries
                            .firstOrNull { it.kbps == snap.streaming.bitrateKbps }
                            ?: state.bitratePreset
                        if (syncedBitrate != state.bitratePreset) {
                            prefs.bitratePreset = syncedBitrate
                        }
                        state.copy(
                            playbackMuted = syncedMuted,
                            bitratePreset = syncedBitrate,
                            snapshot = snap,
                            selectedTargetDeviceId = resolvedTargetId,
                            enabledRemoteServiceIds = nextEnabled,
                            sendTargetDeviceIds = nextSend,
                            receiveSourceDeviceIds = nextRecv,
                            remoteDeviceAliases = aliases,
                            remoteDeviceIcons = icons,
                            videoTelemetry = videoTel,
                            bannerError = newRustError ?: state.bannerError
                        )
                    }

                    maybeEvaluateLaunchAutoStart(snap)
                    reconcileActiveHardwareWithPeers(snap)
                    evaluateReconnectGuard(snap)
                    evaluateIdlePowerSaving(snap, videoTel)
                    maybePushDeviceHealthMetadata(snap)
                }
                val current = _uiState.value
                val hasLiveHardware = audioCapture.isRunning ||
                    audioPlayback.isRunning ||
                    current.isVideoStreaming ||
                    current.snapshot?.receiving?.active == true ||
                    current.snapshot?.activePairing != null
                delay(if (hasLiveHardware) 100L else 500L)
            }
        }
    }

    /// Power & thermal guard: never keep AudioRecord, AudioTrack, or Camera/MediaCodec running
    /// when no remote device is online/connected. Engage on-demand when a peer comes online
    /// or starts sending audio, and suspend cleanly when offline.
    private fun reconcileActiveHardwareWithPeers(snap: MobileCoreSnapshot) {
        val state = _uiState.value
        if (!state.isSessionActive || state.isPausedByInterruption) return

        val nowMs = SystemClock.elapsedRealtime()
        if (snap.receiving.active) {
            lastReceivingActiveElapsedMs = nowMs
        }

        val onlineSendTarget = state.primaryOnlineSendTarget
        var serviceChanged = false
        if (onlineSendTarget != null) {
            if (state.micEnabled && !audioCapture.isRunning && snap.streaming.status != "reconnecting") {
                val canAutoStart = state.audioCaptureMode.usesMicrophone || mediaProjection != null
                if (canAutoStart) {
                    startAudioCapturePipeline(onlineSendTarget.deviceId)
                    serviceChanged = true
                }
            }
            if (state.videoEnabled && state.videoSourceMode == VideoSourceMode.CAMERA && !state.isVideoStreaming) {
                startCameraStreamingPipeline(onlineSendTarget)
                serviceChanged = true
            }
        } else {
            if (audioCapture.isRunning || snap.streaming.active) {
                audioCapture.stop()
                bridge?.stopMicStream()
                _uiState.update { it.copy(isSystemAudioActive = false) }
                appendLog("目标设备离线，已挂起音频采集进入零占用等待态")
                serviceChanged = true
            }
            if (state.isVideoStreaming) {
                stopVideoPipeline(keepProjectionForSystemAudio = false)
                appendLog("目标设备离线，已挂起视频采集与硬件编码")
                serviceChanged = true
            }
        }

        val wantPlaybackAudio = state.playbackEnabled &&
            state.receiveSourceDeviceIds.isNotEmpty() &&
            snap.receiving.active
        if (wantPlaybackAudio && !audioPlayback.isRunning) {
            audioPlayback.start().onFailure { err ->
                _uiState.update { it.copy(bannerError = err.message ?: "启动音频播放失败") }
            }
            serviceChanged = true
        } else if (!wantPlaybackAudio && audioPlayback.isRunning && (nowMs - lastReceivingActiveElapsedMs) >= 2_500L) {
            audioPlayback.stop()
            serviceChanged = true
        }

        if (serviceChanged) {
            syncForegroundService()
        }
    }

    private fun maybePushDeviceHealthMetadata(snap: MobileCoreSnapshot) {
        if (snap.pairedDevices.isEmpty()) return
        val nowMs = SystemClock.elapsedRealtime()
        if (nowMs - lastHealthPushMs < 10_000L) return
        lastHealthPushMs = nowMs

        val batteryStatus = appContext.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val level = batteryStatus?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
        val scale = batteryStatus?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
        val batteryPct = if (level >= 0 && scale > 0) ((level * 100) / scale).coerceIn(0, 100) else null
        val status = batteryStatus?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
        val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL

        val json = buildString {
            append("""{"kind":"device_health"""")
            if (batteryPct != null) append(""","battery_percent":$batteryPct""")
            append(""","is_charging":$charging""")
            append(""","thermal_state":"nominal"}""")
        }
        bridge?.pushMetadataJson(json)
    }

    private fun maybeEvaluateLaunchAutoStart(snap: MobileCoreSnapshot) {
        if (hasEvaluatedLaunchAutoStart) return
        if (snap.pairedDevices.isEmpty()) return
        hasEvaluatedLaunchAutoStart = true

        val state = _uiState.value
        if (!state.autoStartStreamingOnLaunch) return
        if (state.restoreLastSessionStateOnly && !prefs.lastSessionWasActive) return

        val desiredId = state.autoStartTargetDeviceId ?: prefs.lastUsedTargetDeviceId
        val target = snap.pairedDevices.firstOrNull { it.deviceId == desiredId }
            ?: snap.pairedDevices.firstOrNull { it.online }
            ?: snap.pairedDevices.firstOrNull()
            ?: return

        _uiState.update { it.copy(selectedTargetDeviceId = target.deviceId) }
        if (state.hasMicPermission || state.playbackEnabled) {
            appendLog("启动自动化：自动开始串流 → ${state.displayNameFor(target)}")
            startSession()
        }
    }

    private fun evaluateReconnectGuard(snap: MobileCoreSnapshot) {
        val state = _uiState.value
        if (!state.isSessionActive || state.isPausedByInterruption) return
        val maxLimit = state.maxReconnectAttempts.attempts
        if (maxLimit <= 0) return

        val attempt = snap.streaming.reconnectAttempt ?: return
        if (attempt >= maxLimit) {
            appendLog("断线重连达到上限（$maxLimit 次），自动停止串流", isWarning = true)
            stopAllStreaming(
                userInitiated = false,
                powerNotice = "与远端电脑断线重连已达上限（$maxLimit 次），已自动停止串流以节省电量。"
            )
        }
    }

    private fun evaluateIdlePowerSaving(snap: MobileCoreSnapshot, videoTel: VideoStreamTelemetry) {
        val state = _uiState.value
        if (!state.isSessionActive || state.isPausedByInterruption) {
            idleSinceElapsedMs = null
            if (state.isSessionCurrentlyIdle || state.idleRemainingSeconds != null) {
                _uiState.update { it.copy(isSessionCurrentlyIdle = false, idleRemainingSeconds = null) }
            }
            return
        }

        val activelyFlowing =
            (snap.streaming.active && snap.streaming.status == "connected") ||
                snap.receiving.active ||
                videoTel.active

        if (activelyFlowing) {
            idleSinceElapsedMs = null
            if (state.isSessionCurrentlyIdle || state.idleRemainingSeconds != null) {
                _uiState.update { it.copy(isSessionCurrentlyIdle = false, idleRemainingSeconds = null) }
            }
            return
        }

        val nowMs = SystemClock.elapsedRealtime()
        val startedIdleAt = idleSinceElapsedMs ?: nowMs.also { idleSinceElapsedMs = it }
        val timeoutSec = state.idleAutoStopPreset.timeoutSeconds
        if (timeoutSec == null) {
            if (!state.isSessionCurrentlyIdle || state.idleRemainingSeconds != null) {
                _uiState.update { it.copy(isSessionCurrentlyIdle = true, idleRemainingSeconds = null) }
            }
            return
        }

        val elapsedSec = (nowMs - startedIdleAt) / 1000L
        val remainingSec = (timeoutSec - elapsedSec).coerceAtLeast(0L)
        if (remainingSec == 0L) {
            idleSinceElapsedMs = null
            appendLog("串流闲置超时（${state.idleAutoStopPreset.label}），自动省电关闭")
            stopAllStreaming(
                userInitiated = false,
                powerNotice = "串流已闲置超过 ${state.idleAutoStopPreset.label}，已自动关闭以节省电量。"
            )
        } else {
            _uiState.update {
                it.copy(
                    isSessionCurrentlyIdle = true,
                    idleRemainingSeconds = remainingSec
                )
            }
        }
    }

    private fun handleAudioInterruptionBegan() {
        val state = _uiState.value
        if (!state.isSessionActive || state.isPausedByInterruption) return

        appendLog("检测到通话或语音占用，自动避让暂停")
        audioCapture.stop()
        audioPlayback.stop()
        bridge?.stopMicStream()
        bridge?.setPlaybackEnabled(false)
        _uiState.update { it.copy(isPausedByInterruption = true) }
        syncForegroundService()
    }

    private fun handleAudioInterruptionEnded() {
        val state = _uiState.value
        if (!state.isSessionActive || !state.isPausedByInterruption) return

        _uiState.update { it.copy(isPausedByInterruption = false) }
        if (!state.autoResumeAfterInterruption) {
            appendLog("通话结束，按设置保持暂停")
            stopAllStreaming(userInitiated = false, powerNotice = "通话 / 语音结束后已保持暂停。")
            return
        }

        appendLog("通话结束，自动恢复串流")
        val onlineTarget = state.primaryOnlineSendTarget
        if (state.micEnabled && onlineTarget != null) {
            startAudioCapturePipeline(onlineTarget.deviceId)
        }
        if (state.playbackEnabled) {
            startPlaybackPipeline()
        }
        syncForegroundService()
    }

    private fun applyRemoteControlSignals(snap: MobileCoreSnapshot) {
        val micCtrl = snap.remoteMicControl
        if (micCtrl.micRequestSeq > lastRemoteMicSeq) {
            lastRemoteMicSeq = micCtrl.micRequestSeq
            micCtrl.requestedTargetDeviceId?.let { targetId ->
                _uiState.update { it.copy(selectedTargetDeviceId = targetId) }
            }
            micCtrl.requestedMicEnabled?.let { wantMic ->
                if (wantMic && _uiState.value.hasMicPermission) {
                    setMicEnabled(true)
                } else if (!wantMic) {
                    setMicEnabled(false)
                }
            }
        }

        val playCtrl = snap.remotePlaybackControl
        if (playCtrl.playbackRequestSeq > lastRemotePlaybackSeq) {
            lastRemotePlaybackSeq = playCtrl.playbackRequestSeq
            playCtrl.requestedPlaybackEnabled?.let { wantPlay ->
                setPlaybackEnabled(wantPlay)
            }
        }

        val videoCtrl = snap.remoteVideoControl
        if (videoCtrl.keyframeRequestSeq > lastRemoteKeyframeSeq) {
            lastRemoteKeyframeSeq = videoCtrl.keyframeRequestSeq
            cameraEncoder?.requestKeyframe()
            screenEncoder?.requestKeyframe()
        }
        if (videoCtrl.subscriptionSeq > lastRemoteVideoSubSeq) {
            lastRemoteVideoSubSeq = videoCtrl.subscriptionSeq
            _uiState.update { it.copy(isRemoteVideoSubscribed = videoCtrl.videoSubscribed) }
            if (videoCtrl.videoSubscribed) {
                cameraEncoder?.requestKeyframe()
                screenEncoder?.requestKeyframe()
            }
        }
        if (videoCtrl.videoRequestSeq > lastRemoteVideoSeq) {
            lastRemoteVideoSeq = videoCtrl.videoRequestSeq
            if (videoCtrl.height >= 1000) {
                setVideoResolution(VideoResolutionPreset.FHD_1080P)
            } else if (videoCtrl.height > 0) {
                setVideoResolution(VideoResolutionPreset.HD_720P)
            }
            if (videoCtrl.fps > 0) {
                setVideoFps(VideoFpsPreset.fromFps(videoCtrl.fps))
            }
            if (videoCtrl.bitrateKbps > 0) {
                setVideoBitrate(VideoBitratePreset.fromBps(videoCtrl.bitrateKbps * 1000))
            }
            videoCtrl.mirrored?.let { setCameraMirrored(it) }
        }
    }

    fun selectTab(tab: AppTab) {
        _uiState.update { it.copy(currentTab = tab) }
    }

    fun setShowDiagnostics(show: Boolean) {
        _uiState.update { it.copy(showDiagnosticsSheet = show) }
    }

    fun resetDiagnostics() {
        bridge?.resetDiagnostics()
        appendLog("已重置诊断丢帧计数器")
    }

    fun buildDiagnosticsReportText(): String {
        val state = _uiState.value
        val snap = state.snapshot
        val st = snap?.streaming
        val rx = snap?.receiving
        return buildString {
            appendLine("=== AirRelay Android Diagnostics ===")
            appendLine("Device: ${state.localDeviceName} (${snap?.localDeviceId ?: "—"})")
            appendLine("Port: ${snap?.servicePort ?: 8899} | Video Port: ${VideoUdpSender.videoPortFor(snap?.servicePort ?: 8899)}")
            appendLine("Audio Mode: ${state.audioCaptureMode.title} | Quality: ${state.bitratePreset.label} | Encrypted: ${state.encryptedTransport}")
            appendLine("TX: status=${st?.status ?: "idle"} latency=${st?.latencyMs ?: -1}ms packets=${st?.packetsSent ?: 0} dropped=${st?.droppedTxFrames ?: 0}")
            appendLine("RX: active=${rx?.active ?: false} latency=${rx?.latencyMs ?: -1}ms buffer=${rx?.bufferDepthMs ?: 0}ms packets=${rx?.packetsReceived ?: 0} overflow=${rx?.overflowDrops ?: 0}")
            appendLine("Video: active=${state.videoTelemetry.active} ${state.videoTelemetry.resolutionLabel} @ ${state.videoTelemetry.fps}fps frames=${state.videoTelemetry.framesSent} dropped=${state.videoTelemetry.droppedFrames}")
            if (state.diagnosticLogs.isNotEmpty()) {
                appendLine("--- Recent Events ---")
                state.diagnosticLogs.take(15).forEach { log ->
                    appendLine("[${log.timestamp}] ${log.message}")
                }
            }
        }
    }

    fun dismissBannerError() {
        _uiState.update { it.copy(bannerError = null) }
    }

    private fun showToast(message: String, isWarning: Boolean = false) {
        val id = SystemClock.elapsedRealtimeNanos()
        _uiState.update { it.copy(toastNotice = ToastNotice(id = id, message = message, isWarning = isWarning)) }
        scope.launch {
            delay(3_000L)
            _uiState.update { state ->
                if (state.toastNotice?.id == id) state.copy(toastNotice = null) else state
            }
        }
    }

    fun dismissPowerSavingNotice() {
        _uiState.update { it.copy(powerSavingNotice = null) }
    }

    fun refreshPermissions() {
        val micGranted = ContextCompat.checkSelfPermission(
            appContext,
            Manifest.permission.RECORD_AUDIO
        ) == PackageManager.PERMISSION_GRANTED
        val cameraGranted = ContextCompat.checkSelfPermission(
            appContext,
            Manifest.permission.CAMERA
        ) == PackageManager.PERMISSION_GRANTED
        val notifGranted = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                appContext,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
        _uiState.update {
            it.copy(
                hasMicPermission = micGranted,
                hasCameraPermission = cameraGranted,
                hasNotificationPermission = notifGranted
            )
        }
        if (!micGranted && audioCapture.isRunning) {
            audioCapture.stop()
            bridge?.stopMicStream()
            syncForegroundService()
        }
    }

    fun refreshDiscovery() {
        val snap = _uiState.value.snapshot ?: return
        _uiState.update { it.copy(isRefreshingDiscovery = true) }
        if (snap.servicePort > 0) {
            nsdDiscovery.start(
                serviceType = snap.bonjourServiceType,
                serviceName = snap.localDeviceName,
                port = snap.servicePort,
                txtRecords = snap.bonjourTxtRecords
            )
        }
        refreshInputDevices()
        scope.launch {
            delay(700)
            _uiState.update { it.copy(isRefreshingDiscovery = false) }
        }
    }

    fun setRemoteServiceEnabled(deviceId: String, enabled: Boolean) {
        _uiState.update { state ->
            val nextSend = if (enabled) state.sendTargetDeviceIds + deviceId else state.sendTargetDeviceIds - deviceId
            val nextRecv = if (enabled) state.receiveSourceDeviceIds + deviceId else state.receiveSourceDeviceIds - deviceId
            val nextEnabled = nextSend + nextRecv
            val nextSelected = when {
                enabled -> deviceId
                state.selectedTargetDeviceId == deviceId -> nextEnabled.firstOrNull()
                else -> state.selectedTargetDeviceId
            }
            prefs.sendTargetDeviceIds = nextSend
            prefs.receiveSourceDeviceIds = nextRecv
            if (nextSelected != null) prefs.lastUsedTargetDeviceId = nextSelected
            state.copy(
                selectedTargetDeviceId = nextSelected,
                enabledRemoteServiceIds = nextEnabled,
                sendTargetDeviceIds = nextSend,
                receiveSourceDeviceIds = nextRecv
            )
        }
        reconcileActiveAudioTarget()
    }

    fun setSendTargetEnabled(deviceId: String, enabled: Boolean) {
        _uiState.update { state ->
            val nextSend = if (enabled) state.sendTargetDeviceIds + deviceId else state.sendTargetDeviceIds - deviceId
            val nextEnabled = nextSend + state.receiveSourceDeviceIds
            val nextSelected = when {
                enabled -> deviceId
                state.selectedTargetDeviceId == deviceId -> nextSend.firstOrNull() ?: nextEnabled.firstOrNull()
                else -> state.selectedTargetDeviceId
            }
            prefs.sendTargetDeviceIds = nextSend
            if (nextSelected != null) prefs.lastUsedTargetDeviceId = nextSelected
            state.copy(
                selectedTargetDeviceId = nextSelected,
                enabledRemoteServiceIds = nextEnabled,
                sendTargetDeviceIds = nextSend
            )
        }
        reconcileActiveAudioTarget()
    }

    fun setReceiveSourceEnabled(deviceId: String, enabled: Boolean) {
        _uiState.update { state ->
            val nextRecv = if (enabled) state.receiveSourceDeviceIds + deviceId else state.receiveSourceDeviceIds - deviceId
            val nextEnabled = state.sendTargetDeviceIds + nextRecv
            prefs.receiveSourceDeviceIds = nextRecv
            state.copy(
                enabledRemoteServiceIds = nextEnabled,
                receiveSourceDeviceIds = nextRecv
            )
        }
    }

    private fun reconcileActiveAudioTarget() {
        val state = _uiState.value
        if (state.isSessionActive && !state.isPausedByInterruption && state.micEnabled) {
            val targetId = state.selectedTargetDeviceId
            if (targetId != null && state.isSendTargetEnabled(targetId)) {
                bridge?.startMicStream(targetId)
            } else {
                bridge?.stopMicStream()
            }
        }
    }

    fun renameRemoteDevice(deviceId: String, newName: String, iconKind: DeviceIconKind? = null) {
        prefs.setRemoteDeviceAlias(deviceId, newName)
        if (iconKind != null) {
            prefs.setRemoteDeviceIcon(deviceId, iconKind)
        }
        _uiState.update { state ->
            val nextAliases = state.remoteDeviceAliases.toMutableMap()
            val trimmed = newName.trim()
            if (trimmed.isEmpty()) nextAliases.remove(deviceId) else nextAliases[deviceId] = trimmed
            val nextIcons = state.remoteDeviceIcons.toMutableMap()
            if (iconKind != null) nextIcons[deviceId] = iconKind
            state.copy(remoteDeviceAliases = nextAliases, remoteDeviceIcons = nextIcons)
        }
    }

    fun beginQrPairing(rawPayload: String) {
        val address = parsePairingAddressFromQr(rawPayload)
        if (address == null) {
            _uiState.update { it.copy(bannerError = "无法识别该二维码中的 AirRelay 设备地址") }
            return
        }
        appendLog("扫码识别地址：$address")
        beginManualPairing(address)
    }

    private fun parsePairingAddressFromQr(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        if (trimmed.startsWith("{")) {
            val addrMatch = Regex("\"address\"\\s*:\\s*\"([^\"]+)\"").find(trimmed)
            if (addrMatch != null) return normalizeHostPort(addrMatch.groupValues[1])
            val hostMatch = Regex("\"(?:host|ip)\"\\s*:\\s*\"([^\"]+)\"").find(trimmed)
            if (hostMatch != null) {
                val portMatch = Regex("\"port\"\\s*:\\s*(\\d+)").find(trimmed)
                val port = portMatch?.groupValues?.get(1) ?: "8899"
                return normalizeHostPort("${hostMatch.groupValues[1]}:$port")
            }
        }
        if (trimmed.contains("://")) {
            val uri = runCatching { android.net.Uri.parse(trimmed) }.getOrNull()
            if (uri != null) {
                val qAddr = uri.getQueryParameter("address")
                if (!qAddr.isNullOrBlank()) return normalizeHostPort(qAddr)
                val qHost = uri.getQueryParameter("host") ?: uri.getQueryParameter("ip")
                if (!qHost.isNullOrBlank()) {
                    val qPort = uri.getQueryParameter("port") ?: "8899"
                    return normalizeHostPort("$qHost:$qPort")
                }
                val uriHost = uri.host
                if (!uriHost.isNullOrBlank() && uriHost != "pair") {
                    val uriPort = if (uri.port > 0) uri.port else 8899
                    return "$uriHost:$uriPort"
                }
            }
        }
        return normalizeHostPort(trimmed)
    }

    private fun normalizeHostPort(raw: String): String? {
        val s = raw.trim()
        if (s.isEmpty()) return null
        val hostPort = Regex("^(\\d{1,3}(?:\\.\\d{1,3}){3})(?::(\\d{1,5}))?$").matchEntire(s) ?: return null
        val host = hostPort.groupValues[1]
        val port = hostPort.groupValues[2].ifEmpty { "8899" }
        return "$host:$port"
    }

    fun refreshInputDevices() {
        val devices = audioCapture.listInputDevices()
        val selected = _uiState.value.selectedInputDeviceId
            ?.takeIf { id -> devices.any { it.id == id } }
            ?: devices.firstOrNull { it.isDefault }?.id
        _uiState.update { it.copy(inputDevices = devices, selectedInputDeviceId = selected) }
        bridge?.setInputDevices(devices, selected)
    }

    fun selectInputDevice(deviceId: String) {
        prefs.selectedInputDeviceId = deviceId
        _uiState.update { it.copy(selectedInputDeviceId = deviceId) }
        audioCapture.selectPreferredDevice(deviceId)
        bridge?.setInputDevices(_uiState.value.inputDevices, deviceId)
    }

    fun selectTargetDevice(deviceId: String) {
        prefs.lastUsedTargetDeviceId = deviceId
        _uiState.update { it.copy(selectedTargetDeviceId = deviceId) }
        reconcileActiveAudioTarget()
    }

    fun beginPairing(deviceId: String) {
        val peer = _uiState.value.snapshot?.discoveredPeers?.firstOrNull { it.deviceId == deviceId }
        appendLog("发起配对 → ${peer?.deviceName ?: deviceId} (${peer?.address ?: "未知地址"})")
        if (bridge?.beginPairing(deviceId) != true) {
            _uiState.update { it.copy(bannerError = "发起配对失败，请确认设备在线") }
        }
    }

    fun beginManualPairing(address: String) {
        val trimmed = address.trim()
        appendLog("手动发起配对 → $trimmed")
        if (bridge?.beginManualPairing(trimmed) != true) {
            _uiState.update { it.copy(bannerError = "地址格式无效，请使用 IP:端口（如 192.168.1.10:8899）") }
        }
    }

    fun confirmPairing() {
        bridge?.confirmPairing()
    }

    fun rejectPairing() {
        bridge?.rejectPairing()
    }

    fun revokePairing(deviceId: String) {
        if (_uiState.value.selectedTargetDeviceId == deviceId) {
            stopAllStreaming(userInitiated = true)
        }
        if (prefs.autoStartTargetDeviceId == deviceId) {
            setAutoStartTargetDevice(null)
        }
        bridge?.revokePairing(deviceId)
    }

    fun toggleSession() {
        if (_uiState.value.isSessionActive) {
            stopAllStreaming(userInitiated = true)
        } else {
            startSession()
        }
    }

    private fun startSession() {
        val state = _uiState.value
        val target = state.selectedTargetDevice
        if (target == null) {
            _uiState.update { it.copy(bannerError = "请先在「设备」页配对一台电脑", currentTab = AppTab.DEVICES) }
            return
        }
        prefs.lastUsedTargetDeviceId = target.deviceId
        prefs.lastSessionWasActive = true
        idleSinceElapsedMs = null

        interruptionMonitor.acquire()
        _uiState.update {
            it.copy(
                isSessionActive = true,
                isPausedByInterruption = false,
                isSessionCurrentlyIdle = false,
                idleRemainingSeconds = null,
                powerSavingNotice = null,
                bannerError = null
            )
        }
        val onlineSendTarget = state.primaryOnlineSendTarget
        if (onlineSendTarget != null) {
            appendLog("开始串流 → ${state.displayNameFor(onlineSendTarget)}")
            if (state.micEnabled) {
                startAudioCapturePipeline(onlineSendTarget.deviceId)
            }
            if (state.videoEnabled && state.videoSourceMode == VideoSourceMode.CAMERA) {
                startCameraStreamingPipeline(onlineSendTarget)
            }
        } else {
            appendLog("目标设备 ${state.displayNameFor(target)} 当前离线，已进入零占用等待态，上线后自动连接")
        }
        if (state.playbackEnabled) {
            startPlaybackPipeline()
        }
        syncForegroundService()
    }

    fun stopAllStreaming(userInitiated: Boolean = true, powerNotice: String? = null) {
        if (userInitiated) {
            prefs.lastSessionWasActive = false
        }
        idleSinceElapsedMs = null
        interruptionMonitor.release()
        audioCapture.stop()
        audioPlayback.stop()
        bridge?.stopMicStream()
        bridge?.setPlaybackEnabled(false)
        stopVideoPipeline(keepProjectionForSystemAudio = false)
        _uiState.update {
            it.copy(
                isSessionActive = false,
                isPausedByInterruption = false,
                isSessionCurrentlyIdle = false,
                idleRemainingSeconds = null,
                hasSystemAudioAuth = false,
                isSystemAudioActive = false,
                powerSavingNotice = powerNotice ?: it.powerSavingNotice.takeIf { !userInitiated },
                isVideoStreaming = false,
                videoTelemetry = VideoStreamTelemetry()
            )
        }
        AirRelayForegroundService.stop(appContext)
    }

    fun setMicEnabled(enabled: Boolean) {
        prefs.micEnabled = enabled
        _uiState.update { it.copy(micEnabled = enabled) }
        if (!_uiState.value.isSessionActive || _uiState.value.isPausedByInterruption) return
        val onlineTarget = _uiState.value.primaryOnlineSendTarget
        if (enabled && onlineTarget != null) {
            startAudioCapturePipeline(onlineTarget.deviceId)
        } else if (enabled) {
            appendLog("音频采集已就绪，将在目标设备上线后自动启动")
        } else {
            audioCapture.stop()
            bridge?.stopMicStream()
            _uiState.update { it.copy(isSystemAudioActive = false) }
        }
        syncForegroundService()
    }

    fun setAudioCaptureMode(mode: AudioCaptureMode) {
        prefs.audioCaptureMode = mode
        _uiState.update { it.copy(audioCaptureMode = mode) }
        val state = _uiState.value
        if (state.isSessionActive && !state.isPausedByInterruption && state.micEnabled) {
            val onlineTarget = state.primaryOnlineSendTarget ?: return
            startAudioCapturePipeline(onlineTarget.deviceId)
            syncForegroundService()
        }
    }

    fun setMicGainPercent(percent: Int) {
        val clamped = percent.coerceIn(0, 150)
        prefs.micGainPercent = clamped
        audioCapture.setMicGainPercent(clamped)
        _uiState.update { it.copy(micGainPercent = clamped) }
    }

    private fun startAudioCapturePipeline(targetDeviceId: String) {
        val state = _uiState.value
        val mode = state.audioCaptureMode
        if ((mode.usesMicrophone || mode.usesSystemAudio) && !state.hasMicPermission) {
            _uiState.update {
                it.copy(
                    bannerError = if (mode.usesSystemAudio && !mode.usesMicrophone) {
                        "系统内录需要录音权限（RECORD_AUDIO），请先授予权限"
                    } else {
                        "需要麦克风权限才能发送声音"
                    }
                )
            }
            return
        }
        val projection = mediaProjection
        if (mode == AudioCaptureMode.SYSTEM_AUDIO && projection == null) {
            _uiState.update {
                it.copy(
                    hasSystemAudioAuth = false,
                    isSystemAudioActive = false,
                    bannerError = "请点击「授权内录」授予系统音频采集权限"
                )
            }
            return
        }
        audioCapture.start(mode = mode, mediaProjection = projection)
            .onSuccess {
                _uiState.update { it.copy(isSystemAudioActive = mode.usesSystemAudio && projection != null, bannerError = null) }
                bridge?.startMicStream(targetDeviceId)
            }
            .onFailure { err ->
                _uiState.update { it.copy(isSystemAudioActive = false, bannerError = err.message ?: "启动音频采集失败") }
            }
    }

    fun setPlaybackEnabled(enabled: Boolean) {
        prefs.playbackEnabled = enabled
        _uiState.update { it.copy(playbackEnabled = enabled) }
        if (!_uiState.value.isSessionActive || _uiState.value.isPausedByInterruption) return
        if (enabled) {
            startPlaybackPipeline()
        } else {
            bridge?.setPlaybackEnabled(false)
            audioPlayback.stop()
        }
        syncForegroundService()
    }

    private fun startPlaybackPipeline() {
        val state = _uiState.value
        val hasRecvRoutes = state.receiveSourceDeviceIds.isNotEmpty()
        bridge?.setPlaybackEnabled(hasRecvRoutes)
        if (hasRecvRoutes && state.snapshot?.receiving?.active == true) {
            audioPlayback.start().onFailure { err ->
                _uiState.update { it.copy(bannerError = err.message ?: "启动音频播放失败") }
            }
        } else if (!hasRecvRoutes && audioPlayback.isRunning) {
            audioPlayback.stop()
        }
    }

    fun setPlaybackMuted(muted: Boolean) {
        prefs.playbackMuted = muted
        _uiState.update { it.copy(playbackMuted = muted) }
        bridge?.setPlaybackMuted(muted)
    }

    fun setPlaybackGain(gain: Float) {
        val clamped = gain.coerceIn(0f, 2f)
        prefs.playbackGain = clamped
        _uiState.update { it.copy(playbackGain = clamped) }
        bridge?.setPlaybackGain(clamped)
    }

    fun setBitratePreset(preset: AudioBitratePreset) {
        prefs.bitratePreset = preset
        _uiState.update { it.copy(bitratePreset = preset) }
        bridge?.setBitrateKbps(preset.kbps)
    }

    fun setHiRes24BitEnabled(enabled: Boolean) {
        setBitratePreset(if (enabled) AudioBitratePreset.HIRES_PCM_24 else AudioBitratePreset.LOSSLESS_PCM)
    }

    fun setEncryptedTransport(enabled: Boolean) {
        prefs.encryptedTransport = enabled
        _uiState.update { it.copy(encryptedTransport = enabled) }
        bridge?.setEncryptedTransport(enabled)
    }

    fun setDenoiseLevel(level: Int) {
        val clamped = level.coerceIn(0, 2)
        prefs.denoiseLevel = clamped
        _uiState.update { it.copy(denoiseLevel = clamped) }
        bridge?.setDenoiseLevel(clamped)
    }

    fun setTestToneEnabled(enabled: Boolean) {
        _uiState.update { it.copy(testToneEnabled = enabled) }
        bridge?.setTestToneEnabled(enabled)
    }

    fun setAutoStartStreamingOnLaunch(enabled: Boolean) {
        prefs.autoStartStreamingOnLaunch = enabled
        _uiState.update { it.copy(autoStartStreamingOnLaunch = enabled) }
    }

    fun setAutoStartTargetDevice(deviceId: String?) {
        prefs.autoStartTargetDeviceId = deviceId
        _uiState.update { it.copy(autoStartTargetDeviceId = deviceId) }
    }

    fun setRestoreLastSessionStateOnly(enabled: Boolean) {
        prefs.restoreLastSessionStateOnly = enabled
        _uiState.update { it.copy(restoreLastSessionStateOnly = enabled) }
    }

    fun setAutoResumeAfterInterruption(enabled: Boolean) {
        prefs.autoResumeAfterInterruption = enabled
        _uiState.update { it.copy(autoResumeAfterInterruption = enabled) }
    }

    fun setIdleAutoStopPreset(preset: IdleAutoStopPreset) {
        prefs.idleAutoStopPreset = preset
        _uiState.update { it.copy(idleAutoStopPreset = preset) }
    }

    fun setMaxReconnectAttempts(preset: MaxReconnectAttemptsPreset) {
        prefs.maxReconnectAttempts = preset
        _uiState.update { it.copy(maxReconnectAttempts = preset) }
    }

    fun setAppearanceMode(mode: AppAppearanceMode) {
        prefs.appearanceMode = mode
        _uiState.update { it.copy(appearanceMode = mode) }
    }

    fun setHapticsEnabled(enabled: Boolean) {
        prefs.hapticsEnabled = enabled
        _uiState.update { it.copy(hapticsEnabled = enabled) }
    }

    fun setDiagnosticLoggingEnabled(enabled: Boolean) {
        prefs.diagnosticLoggingEnabled = enabled
        _uiState.update { it.copy(diagnosticLoggingEnabled = enabled) }
    }

    fun updateLocalDeviceName(rawName: String) {
        val trimmed = rawName.trim()
        prefs.customDeviceName = trimmed.takeIf { it.isNotEmpty() }
        val resolved = trimmed.ifEmpty { buildDefaultDeviceName() }
        _uiState.update { it.copy(localDeviceName = resolved) }
        stopAllStreaming(userInitiated = true)
        nsdDiscovery.stop()
        nsdRegisteredPort = -1
        pollJob?.cancel()
        bridge?.close()
        bridge = null
        startCoreEngine()
    }

    fun setVideoEnabled(enabled: Boolean) {
        prefs.videoEnabled = enabled
        _uiState.update { it.copy(videoEnabled = enabled) }
        val state = _uiState.value
        if (!state.isSessionActive) return
        if (enabled && state.videoSourceMode == VideoSourceMode.CAMERA) {
            val onlineTarget = state.primaryOnlineSendTarget
            if (onlineTarget != null) {
                startCameraStreamingPipeline(onlineTarget)
            } else {
                appendLog("视频采集已就绪，将在目标设备上线后自动启动")
            }
        } else if (!enabled) {
            stopVideoPipeline(keepProjectionForSystemAudio = state.audioCaptureMode.usesSystemAudio)
        }
        syncForegroundService()
    }

    fun setVideoSourceMode(mode: VideoSourceMode) {
        prefs.videoSourceMode = mode
        if (_uiState.value.isVideoStreaming) {
            stopVideoPipeline(keepProjectionForSystemAudio = _uiState.value.audioCaptureMode.usesSystemAudio)
        }
        _uiState.update { it.copy(videoSourceMode = mode) }
        val state = _uiState.value
        if (state.isSessionActive && state.videoEnabled && mode == VideoSourceMode.CAMERA) {
            state.primaryOnlineSendTarget?.let(::startCameraStreamingPipeline)
        }
    }

    fun setVideoResolution(preset: VideoResolutionPreset) {
        prefs.videoResolution = preset
        _uiState.update { it.copy(videoResolution = preset) }
        restartCameraEncoderIfActive()
    }

    fun setVideoFps(preset: VideoFpsPreset) {
        prefs.videoFps = preset
        _uiState.update { it.copy(videoFps = preset) }
        restartCameraEncoderIfActive()
    }

    fun setVideoBitrate(preset: VideoBitratePreset) {
        prefs.videoBitrate = preset
        _uiState.update { it.copy(videoBitrate = preset) }
        restartCameraEncoderIfActive()
    }

    fun setCameraMirrored(mirrored: Boolean) {
        prefs.cameraMirrored = mirrored
        _uiState.update { it.copy(cameraMirrored = mirrored) }
    }

    fun setBroadcastSystemAudioEnabled(enabled: Boolean) {
        prefs.broadcastSystemAudioEnabled = enabled
        _uiState.update { it.copy(broadcastSystemAudioEnabled = enabled) }
    }

    fun flipCamera() {
        val next = !_uiState.value.useFrontCamera
        prefs.useFrontCamera = next
        _uiState.update { it.copy(useFrontCamera = next, torchEnabled = false) }
    }

    fun toggleTorch() {
        _uiState.update { it.copy(torchEnabled = !it.torchEnabled) }
    }

    private fun restartCameraEncoderIfActive() {
        val state = _uiState.value
        if (state.isSessionActive && state.videoEnabled && state.videoSourceMode == VideoSourceMode.CAMERA) {
            state.selectedTargetDevice?.let(::startCameraStreamingPipeline)
        }
    }

    private fun startCameraStreamingPipeline(target: PairedDevice) {
        if (!_uiState.value.hasCameraPermission) {
            _uiState.update { it.copy(bannerError = "需要相机权限才能推送摄像头画面") }
            return
        }
        val (host, servicePort) = parseHostPort(target.address) ?: return
        val localId = _uiState.value.snapshot?.localDeviceId.orEmpty().ifBlank { "android-local" }

        stopCameraEncoderOnly()
        videoSender.start(host, servicePort, localId, "摄像头")
        _uiState.update { it.copy(isVideoStreaming = true, bannerError = null) }
        appendLog("已开启摄像头 H.264 推流 → $host:${VideoUdpSender.videoPortFor(servicePort)}")
    }

    /**
     * Called from CameraX `ImageAnalysis` background thread. Lazily matches the actual camera
     * buffer dimensions to a hardware H.264 encoder and drops frames cleanly when unsubscribed.
     */
    fun onCameraFrameAvailable(image: ImageProxy) {
        val state = _uiState.value
        if (!state.isSessionActive || !state.videoEnabled || state.videoSourceMode != VideoSourceMode.CAMERA || !state.isRemoteVideoSubscribed) {
            return
        }
        val w = image.width
        val h = image.height
        var enc = cameraEncoder
        if (enc == null || enc.width != w || enc.height != h) {
            enc?.stop()
            val newEnc = VideoHardwareEncoder(
                width = w,
                height = h,
                fps = state.videoFps.fps,
                bitrateBps = state.videoBitrate.bps,
                isScreenBroadcast = false,
                onEncodedAccessUnit = { annexB, fw, fh, ts, isKey, isScreen ->
                    videoSender.enqueueFrame(annexB, fw, fh, ts, isKey, isScreen)
                }
            )
            if (newEnc.startBufferInput().isSuccess) {
                cameraEncoder = newEnc
                enc = newEnc
            } else {
                return
            }
        }
        enc.encodeYuvImageProxy(image)
    }

    /**
     * Handles `MediaProjection` authorization result for either Screen Broadcast or System Audio Capture.
     * Delegates `getMediaProjection()` to `AirRelayForegroundService` so `startForeground(..., MEDIA_PROJECTION)`
     * is guaranteed to complete synchronously before obtaining the projection token (Android 14+ requirement).
     */
    fun handleMediaProjectionResult(resultCode: Int, data: Intent, startScreenVideo: Boolean) {
        if (resultCode != Activity.RESULT_OK) return
        val state = _uiState.value
        val target = state.selectedTargetDevice
        if (startScreenVideo && target == null) {
            _uiState.update { it.copy(bannerError = "请先配对并选择目标电脑") }
            return
        }

        AirRelayForegroundService.acquireMediaProjection(
            context = appContext,
            statusText = if (startScreenVideo && target != null) {
                "正在向 ${state.displayNameFor(target)} 投屏"
            } else {
                "系统内录已就绪"
            },
            usePlayback = state.playbackEnabled,
            useMicrophone = state.isSessionActive && state.micEnabled && state.audioCaptureMode.usesMicrophone && state.hasMicPermission,
            useCamera = false,
            resultCode = resultCode,
            data = data,
            startScreenVideo = startScreenVideo
        )
    }

    private fun releaseMediaProjection() {
        val current = mediaProjection
        val callback = mediaProjectionCallback
        mediaProjection = null
        mediaProjectionCallback = null
        if (current != null && callback != null) {
            runCatching { current.unregisterCallback(callback) }
        }
        runCatching { current?.stop() }
    }

    private fun onMediaProjectionAcquired(projection: MediaProjection, startScreenVideo: Boolean) {
        releaseMediaProjection()
        val callback = object : MediaProjection.Callback() {
            override fun onStop() {
                scope.launch {
                    if (mediaProjection !== projection) return@launch
                    mediaProjection = null
                    mediaProjectionCallback = null
                    if (_uiState.value.isSystemAudioActive) {
                        audioCapture.stop()
                        if (_uiState.value.audioCaptureMode == AudioCaptureMode.SYSTEM_AUDIO) {
                            bridge?.stopMicStream()
                        }
                    }
                    runCatching { virtualDisplay?.release() }
                    virtualDisplay = null
                    screenEncoder?.stop()
                    screenEncoder = null
                    if (_uiState.value.videoSourceMode == VideoSourceMode.SCREEN_BROADCAST) {
                        videoSender.stop()
                    }
                    _uiState.update {
                        it.copy(
                            hasSystemAudioAuth = false,
                            isSystemAudioActive = false,
                            isVideoStreaming = if (it.videoSourceMode == VideoSourceMode.SCREEN_BROADCAST) false else it.isVideoStreaming
                        )
                    }
                    appendLog("系统录屏/内录会话已结束")
                    syncForegroundService()
                }
            }
        }
        projection.registerCallback(callback, Handler(Looper.getMainLooper()))
        mediaProjection = projection
        mediaProjectionCallback = callback

        val state = _uiState.value
        val target = state.selectedTargetDevice
        _uiState.update { it.copy(hasSystemAudioAuth = true, bannerError = null) }
        appendLog("已获得 Android 系统内录授权（MediaProjection）")

        val wantSystemAudio = state.audioCaptureMode.usesSystemAudio || (startScreenVideo && state.broadcastSystemAudioEnabled)
        if (wantSystemAudio && state.isSessionActive && state.micEnabled && target != null) {
            if (!state.hasMicPermission) {
                _uiState.update { it.copy(bannerError = "系统内录需要录音权限（RECORD_AUDIO），请先授予权限") }
            } else {
                val modeToUse = if (state.audioCaptureMode.usesSystemAudio) state.audioCaptureMode else AudioCaptureMode.MIXED
                audioCapture.start(mode = modeToUse, mediaProjection = projection)
                    .onSuccess {
                        _uiState.update { it.copy(isSystemAudioActive = true, bannerError = null) }
                        bridge?.startMicStream(target.deviceId)
                        appendLog("已启动 Android 系统内录（AudioPlaybackCapture 48 kHz）")
                    }
                    .onFailure { err ->
                        val msg = err.message ?: "启动系统内录采集失败"
                        appendLog(msg, isWarning = true)
                        _uiState.update { it.copy(isSystemAudioActive = false, bannerError = msg) }
                    }
            }
        }

        if (!startScreenVideo) {
            syncForegroundService()
            return
        }

        if (target == null) {
            _uiState.update { it.copy(bannerError = "请先配对并选择目标电脑") }
            return
        }

        val localId = state.snapshot?.localDeviceId.orEmpty().ifBlank { "android-local" }
        val (host, servicePort) = parseHostPort(target.address) ?: run {
            _uiState.update { it.copy(bannerError = "目标电脑地址无效：${target.address}") }
            return
        }

        val res = state.videoResolution
        videoSender.start(host, servicePort, localId, "屏幕共享")
        val encoder = VideoHardwareEncoder(
            width = res.width,
            height = res.height,
            fps = state.videoFps.fps,
            bitrateBps = state.videoBitrate.bps,
            isScreenBroadcast = true,
            onEncodedAccessUnit = { annexB, w, h, ts, isKey, isScreen ->
                videoSender.enqueueFrame(annexB, w, h, ts, isKey, isScreen)
            }
        )
        encoder.startSurfaceInput()
            .onSuccess { surface ->
                screenEncoder = encoder
                virtualDisplay = projection.createVirtualDisplay(
                    "AirRelayScreen",
                    res.width,
                    res.height,
                    appContext.resources.displayMetrics.densityDpi,
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                    surface,
                    null,
                    null
                )
                _uiState.update { it.copy(videoEnabled = true, isVideoStreaming = true, bannerError = null) }
                appendLog("已开启屏幕共享（${res.label} ${state.videoFps.label}）")
                syncForegroundService()
            }
            .onFailure { err ->
                videoSender.stop()
                _uiState.update { it.copy(bannerError = err.message ?: "启动硬件 H.264 编码器失败") }
            }
    }

    private fun stopCameraEncoderOnly() {
        cameraEncoder?.stop()
        cameraEncoder = null
    }

    fun stopVideoPipeline(keepProjectionForSystemAudio: Boolean = false) {
        stopCameraEncoderOnly()
        runCatching { virtualDisplay?.release() }
        virtualDisplay = null
        screenEncoder?.stop()
        screenEncoder = null
        videoSender.stop()
        if (!keepProjectionForSystemAudio) {
            releaseMediaProjection()
        }
        _uiState.update {
            it.copy(
                hasSystemAudioAuth = if (keepProjectionForSystemAudio) it.hasSystemAudioAuth else false,
                isVideoStreaming = false,
                videoTelemetry = VideoStreamTelemetry()
            )
        }
        syncForegroundService()
    }

    private fun syncForegroundService() {
        val state = _uiState.value
        val activeAudio = state.isSessionActive && (state.micEnabled || state.playbackEnabled)
        val activeVideo = state.isVideoStreaming
        val usesProjection = mediaProjection != null && (
            (activeVideo && state.videoSourceMode == VideoSourceMode.SCREEN_BROADCAST) ||
                state.isSystemAudioActive ||
                state.hasSystemAudioAuth
            )
        if (!activeAudio && !activeVideo && !usesProjection) {
            AirRelayForegroundService.stop(appContext)
            return
        }
        val targetName = state.selectedTargetDevice?.let { state.displayNameFor(it) } ?: "电脑"
        val status = when {
            state.isPausedByInterruption -> "通话 / 语音避让中"
            !activeAudio && !activeVideo && usesProjection -> "系统内录已授权 · 待开始串流"
            else -> buildString {
                append("已连接 ")
                append(targetName)
                if (state.micEnabled && state.playbackEnabled) append(" · 双向音频")
                else if (state.micEnabled) append(" · ${state.audioCaptureMode.shortTitle}")
                else if (state.playbackEnabled) append(" · 接收电脑声音")
                if (activeVideo) append(" · 视频")
            }
        }
        AirRelayForegroundService.startOrUpdate(
            context = appContext,
            statusText = status,
            usePlayback = state.playbackEnabled || !state.micEnabled || state.isPausedByInterruption || (!activeAudio && !activeVideo),
            useMicrophone = state.isSessionActive && !state.isPausedByInterruption && state.micEnabled && state.audioCaptureMode.usesMicrophone && state.hasMicPermission,
            useCamera = activeVideo && state.videoSourceMode == VideoSourceMode.CAMERA && state.hasCameraPermission,
            useMediaProjection = usesProjection
        )
    }

    private fun parseHostPort(address: String): Pair<String, Int>? {
        val idx = address.lastIndexOf(':')
        if (idx <= 0 || idx >= address.length - 1) return null
        val host = address.substring(0, idx).trim('[', ']')
        val port = address.substring(idx + 1).toIntOrNull() ?: return null
        return host to port
    }

    private fun buildDefaultDeviceName(): String {
        val model = Build.MODEL?.trim().orEmpty()
        val manufacturer = Build.MANUFACTURER?.trim().orEmpty()
        return when {
            model.isEmpty() -> "Android"
            manufacturer.isNotEmpty() && !model.startsWith(manufacturer, ignoreCase = true) ->
                "${manufacturer.replaceFirstChar { it.uppercase() }} $model"
            else -> model
        }
    }

    fun shutdown() {
        networkMonitor.stop()
        interruptionMonitor.release()
        stopAllStreaming(userInitiated = false)
        nsdDiscovery.stop()
        pollJob?.cancel()
        bridge?.close()
        bridge = null
        scope.cancel()
    }
}
