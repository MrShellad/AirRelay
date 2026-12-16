package com.airrelay.android.app

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.SystemClock
import androidx.core.content.ContextCompat
import com.airrelay.android.core.AirRelayCoreBridge
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AppTab
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.core.MobileCoreConfigPayload
import com.airrelay.android.core.MobileCoreSnapshot
import com.airrelay.android.core.PairedDevice
import com.airrelay.android.core.RemoteInputDevicePayload
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode
import com.airrelay.android.core.VideoStreamTelemetry
import com.airrelay.android.platform.AudioCaptureService
import com.airrelay.android.platform.AudioInterruptionMonitor
import com.airrelay.android.platform.AudioPlaybackService
import com.airrelay.android.platform.CameraVideoCapture
import com.airrelay.android.platform.NetworkRecoveryMonitor
import com.airrelay.android.platform.NsdDiscoveryService
import com.airrelay.android.platform.VideoHardwareEncoder
import com.airrelay.android.platform.VideoUdpSender
import com.airrelay.android.service.AirRelayForegroundService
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

data class AirRelayUiState(
    val currentTab: AppTab = AppTab.STREAM,
    val snapshot: MobileCoreSnapshot? = null,
    val localDeviceName: String = "Android",
    val selectedTargetDeviceId: String? = null,
    val enabledRemoteServiceIds: Set<String> = emptySet(),
    val sendTargetDeviceIds: Set<String> = emptySet(),
    val receiveSourceDeviceIds: Set<String> = emptySet(),
    val remoteDeviceAliases: Map<String, String> = emptyMap(),
    val remoteDeviceIcons: Map<String, com.airrelay.android.core.DeviceIconKind> = emptyMap(),
    val isRefreshingDiscovery: Boolean = false,
    val isSessionActive: Boolean = false,
    val isPausedByInterruption: Boolean = false,
    val isSessionCurrentlyIdle: Boolean = false,
    val idleRemainingSeconds: Long? = null,
    val powerSavingNotice: String? = null,
    val micEnabled: Boolean = true,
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
    // Hardware & video
    val inputDevices: List<RemoteInputDevicePayload> = emptyList(),
    val selectedInputDeviceId: String? = null,
    val videoSourceMode: VideoSourceMode = VideoSourceMode.CAMERA,
    val videoResolution: VideoResolutionPreset = VideoResolutionPreset.HD_720P,
    val videoFps: Int = 30,
    val videoBitrateMbps: Int = 10,
    val useFrontCamera: Boolean = false,
    val torchEnabled: Boolean = false,
    val videoEnabled: Boolean = false,
    val videoTelemetry: VideoStreamTelemetry = VideoStreamTelemetry(),
    // Permissions & overlays
    val hasMicPermission: Boolean = false,
    val hasCameraPermission: Boolean = false,
    val hasNotificationPermission: Boolean = true,
    val bannerError: String? = null,
    val showDiagnosticsSheet: Boolean = false
) {
    val selectedTargetDevice: PairedDevice?
        get() = snapshot?.pairedDevices?.firstOrNull { it.deviceId == selectedTargetDeviceId }
            ?: snapshot?.pairedDevices?.firstOrNull { it.online }
            ?: snapshot?.pairedDevices?.firstOrNull()

    fun displayNameFor(device: PairedDevice): String =
        remoteDeviceAliases[device.deviceId]?.takeIf { it.isNotBlank() } ?: device.displayName

    fun iconKindFor(device: PairedDevice): com.airrelay.android.core.DeviceIconKind =
        remoteDeviceIcons[device.deviceId]
            ?: com.airrelay.android.core.DeviceIconKind.infer(device.resolvedKind, displayNameFor(device))

    fun isRemoteServiceEnabled(deviceId: String): Boolean =
        enabledRemoteServiceIds.contains(deviceId)

    fun isSendTargetEnabled(deviceId: String): Boolean =
        sendTargetDeviceIds.contains(deviceId)

    fun isReceiveSourceEnabled(deviceId: String): Boolean =
        receiveSourceDeviceIds.contains(deviceId)

    val effectiveLatencyMs: Int?
        get() = snapshot?.streaming?.latencyMs ?: snapshot?.receiving?.latencyMs

    val formattedIdleCountdown: String?
        get() {
            val sec = idleRemainingSeconds ?: return null
            val clamped = sec.coerceAtLeast(0)
            val m = clamped / 60
            val s = clamped % 60
            return "%02d:%02d".format(m, s)
        }

    val autoStartTargetDisplayName: String
        get() {
            val targetId = autoStartTargetDeviceId ?: return "上次使用的设备"
            return snapshot?.pairedDevices?.firstOrNull { it.deviceId == targetId }?.displayName
                ?: "上次使用的设备"
        }
}

/**
 * Application orchestration layer for Android (mirrors `apps/ios/Sources/App/AirRelayCoordinator.swift`).
 * Owns Rust core bridge, NSD discovery, audio/video platform adapters, AudioFocus interruption
 * recovery, launch automation, idle power-saving, reconnect limits, and foreground service state.
 */
class AirRelayCoordinator(context: Context) {
    private val appContext = context.applicationContext
    private val prefs = AirRelayPreferences(appContext)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val _uiState = MutableStateFlow(
        AirRelayUiState(
            localDeviceName = prefs.customDeviceName ?: buildDefaultDeviceName(),
            selectedTargetDeviceId = prefs.lastUsedTargetDeviceId,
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
            hapticsEnabled = prefs.hapticsEnabled
        )
    )
    val uiState: StateFlow<AirRelayUiState> = _uiState.asStateFlow()

    private var bridge: AirRelayCoreBridge? = null
    private var pollJob: Job? = null
    private var nsdRegisteredPort: Int = -1
    private var lastRemoteMicSeq: ULong = 0uL
    private var lastRemotePlaybackSeq: ULong = 0uL
    private var hasEvaluatedLaunchAutoStart = false
    private var idleSinceElapsedMs: Long? = null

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
                refreshDiscovery()
                val state = _uiState.value
                val target = state.selectedTargetDevice
                if (state.isSessionActive && !state.isPausedByInterruption && state.micEnabled && target != null) {
                    bridge?.startMicStream(target.deviceId)
                }
            }
        },
        onNetworkLost = { /* Rust transport transitions to reconnecting and is watched by reconnect guard */ }
    )

    private val videoSender = VideoUdpSender()
    private val cameraCapture = CameraVideoCapture(appContext)
    private var cameraEncoder: VideoHardwareEncoder? = null
    private var screenEncoder: VideoHardwareEncoder? = null
    private var mediaProjection: MediaProjection? = null
    private var virtualDisplay: VirtualDisplay? = null

    init {
        refreshPermissions()
        networkMonitor.start()
        startCoreEngine()
        observeForegroundStopRequests()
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
                refreshInputDevices()
                startPolling()
            }
            .onFailure { err ->
                _uiState.update { it.copy(bannerError = err.message ?: "启动 Rust 核心失败") }
            }
    }

    private fun observeForegroundStopRequests() {
        scope.launch {
            AirRelayForegroundService.stopRequests.collect {
                stopAllStreaming(userInitiated = true)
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
                    }
                    applyRemoteControlSignals(snap)
                    val videoTel = videoSender.telemetry()

                    _uiState.update { state ->
                        val pairedIds = snap.pairedDevices.map { it.deviceId }.toSet()
                        val resolvedTargetId = state.selectedTargetDeviceId
                            ?.takeIf { id -> pairedIds.contains(id) }
                            ?: snap.pairedDevices.firstOrNull { it.online }?.deviceId
                            ?: snap.pairedDevices.firstOrNull()?.deviceId
                        val nextEnabled = if (state.enabledRemoteServiceIds.isEmpty() && resolvedTargetId != null) {
                            setOf(resolvedTargetId)
                        } else {
                            state.enabledRemoteServiceIds.intersect(pairedIds)
                        }
                        val nextSend = if (state.sendTargetDeviceIds.isEmpty() && resolvedTargetId != null && nextEnabled.contains(resolvedTargetId)) {
                            setOf(resolvedTargetId)
                        } else {
                            state.sendTargetDeviceIds.intersect(pairedIds)
                        }
                        val nextRecv = if (state.receiveSourceDeviceIds.isEmpty() && resolvedTargetId != null && nextEnabled.contains(resolvedTargetId)) {
                            setOf(resolvedTargetId)
                        } else {
                            state.receiveSourceDeviceIds.intersect(pairedIds)
                        }
                        val aliases = prefs.loadAllAliases(pairedIds)
                        val icons = prefs.loadAllDeviceIcons(pairedIds)
                        state.copy(
                            snapshot = snap,
                            selectedTargetDeviceId = resolvedTargetId,
                            enabledRemoteServiceIds = nextEnabled,
                            sendTargetDeviceIds = nextSend,
                            receiveSourceDeviceIds = nextRecv,
                            remoteDeviceAliases = aliases,
                            remoteDeviceIcons = icons,
                            videoTelemetry = videoTel,
                            bannerError = state.bannerError ?: snap.lastError
                        )
                    }

                    maybeEvaluateLaunchAutoStart(snap)
                    evaluateReconnectGuard(snap)
                    evaluateIdlePowerSaving(snap, videoTel)
                }
                delay(100)
            }
        }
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
            stopAllStreaming(userInitiated = false, powerNotice = "通话 / 语音结束后已保持暂停。")
            return
        }

        val target = state.selectedTargetDevice
        if (state.micEnabled && target != null) {
            startMicPipeline(target.deviceId)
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
    }

    fun selectTab(tab: AppTab) {
        _uiState.update { it.copy(currentTab = tab) }
    }

    fun setShowDiagnostics(show: Boolean) {
        _uiState.update { it.copy(showDiagnosticsSheet = show) }
    }

    fun dismissBannerError() {
        _uiState.update { it.copy(bannerError = null) }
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
            if (nextSelected != null) {
                prefs.lastUsedTargetDeviceId = nextSelected
            }
            state.copy(
                selectedTargetDeviceId = nextSelected,
                enabledRemoteServiceIds = nextEnabled,
                sendTargetDeviceIds = nextSend,
                receiveSourceDeviceIds = nextRecv
            )
        }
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

    fun renameRemoteDevice(
        deviceId: String,
        newName: String,
        iconKind: com.airrelay.android.core.DeviceIconKind? = null
    ) {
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
        beginManualPairing(address)
    }

    private fun parsePairingAddressFromQr(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null

        // 1. JSON payload: {"address":"192.168.1.10:8899"} or {"host"/"ip":"...","port":8899}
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

        // 2. URI format: airrelay://pair?host=192.168.1.10&port=8899 or airrelay://192.168.1.10:8899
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

        // 3. Direct ip:port or ip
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
        _uiState.update { it.copy(selectedInputDeviceId = deviceId) }
        audioCapture.selectPreferredDevice(deviceId)
        bridge?.setInputDevices(_uiState.value.inputDevices, deviceId)
    }

    fun selectTargetDevice(deviceId: String) {
        prefs.lastUsedTargetDeviceId = deviceId
        _uiState.update { it.copy(selectedTargetDeviceId = deviceId) }
        if (_uiState.value.isSessionActive && !_uiState.value.isPausedByInterruption && _uiState.value.micEnabled) {
            bridge?.startMicStream(deviceId)
        }
    }

    fun beginPairing(deviceId: String) {
        if (bridge?.beginPairing(deviceId) != true) {
            _uiState.update { it.copy(bannerError = "发起配对失败，请确认设备在线") }
        }
    }

    fun beginManualPairing(address: String) {
        if (bridge?.beginManualPairing(address.trim()) != true) {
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

        if (state.micEnabled) {
            startMicPipeline(target.deviceId)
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
        stopVideoPipeline()
        _uiState.update {
            it.copy(
                isSessionActive = false,
                isPausedByInterruption = false,
                isSessionCurrentlyIdle = false,
                idleRemainingSeconds = null,
                powerSavingNotice = powerNotice ?: it.powerSavingNotice.takeIf { !userInitiated },
                videoEnabled = false,
                videoTelemetry = VideoStreamTelemetry()
            )
        }
        AirRelayForegroundService.stop(appContext)
    }

    fun setMicEnabled(enabled: Boolean) {
        _uiState.update { it.copy(micEnabled = enabled) }
        if (!_uiState.value.isSessionActive || _uiState.value.isPausedByInterruption) return
        val target = _uiState.value.selectedTargetDevice
        if (enabled && target != null) {
            startMicPipeline(target.deviceId)
        } else {
            audioCapture.stop()
            bridge?.stopMicStream()
        }
        syncForegroundService()
    }

    private fun startMicPipeline(targetDeviceId: String) {
        if (!_uiState.value.hasMicPermission) {
            _uiState.update { it.copy(bannerError = "需要麦克风权限才能发送声音") }
            return
        }
        audioCapture.start().onFailure { err ->
            _uiState.update { it.copy(bannerError = err.message ?: "启动麦克风失败") }
            return
        }
        bridge?.startMicStream(targetDeviceId)
    }

    fun setPlaybackEnabled(enabled: Boolean) {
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
        bridge?.setPlaybackEnabled(true)
        audioPlayback.start().onFailure { err ->
            _uiState.update { it.copy(bannerError = err.message ?: "启动音频播放失败") }
        }
    }

    fun setPlaybackMuted(muted: Boolean) {
        _uiState.update { it.copy(playbackMuted = muted) }
        bridge?.setPlaybackMuted(muted)
    }

    fun setPlaybackGain(gain: Float) {
        val clamped = gain.coerceIn(0f, 2f)
        _uiState.update { it.copy(playbackGain = clamped) }
        bridge?.setPlaybackGain(clamped)
    }

    fun setBitratePreset(preset: AudioBitratePreset) {
        prefs.bitratePreset = preset
        _uiState.update { it.copy(bitratePreset = preset) }
        bridge?.setBitrateKbps(preset.kbps)
    }

    fun setHiRes24BitEnabled(enabled: Boolean) {
        val next = if (enabled) AudioBitratePreset.HIRES_PCM_24 else AudioBitratePreset.LOSSLESS_PCM
        setBitratePreset(next)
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

    fun updateLocalDeviceName(rawName: String) {
        val trimmed = rawName.trim()
        prefs.customDeviceName = trimmed.takeIf { it.isNotEmpty() }
        val resolved = trimmed.ifEmpty { buildDefaultDeviceName() }
        _uiState.update { it.copy(localDeviceName = resolved) }
        // Restart core cleanly so mDNS & pairing identity advertise the updated display name.
        stopAllStreaming(userInitiated = true)
        nsdDiscovery.stop()
        nsdRegisteredPort = -1
        pollJob?.cancel()
        bridge?.close()
        bridge = null
        startCoreEngine()
    }

    fun setVideoSourceMode(mode: VideoSourceMode) {
        if (_uiState.value.videoEnabled) {
            stopVideoPipeline()
        }
        _uiState.update { it.copy(videoSourceMode = mode, videoEnabled = false) }
    }

    fun setVideoResolution(preset: VideoResolutionPreset) {
        if (_uiState.value.videoEnabled) stopVideoPipeline()
        _uiState.update { it.copy(videoResolution = preset) }
    }

    fun flipCamera() {
        if (_uiState.value.videoEnabled) stopVideoPipeline()
        _uiState.update { it.copy(useFrontCamera = !it.useFrontCamera, torchEnabled = false) }
    }

    fun startCameraStream() {
        val state = _uiState.value
        if (state.videoEnabled) return
        if (!state.hasCameraPermission) {
            _uiState.update { it.copy(bannerError = "请先授予相机权限") }
            return
        }
        val target = state.selectedTargetDevice ?: run {
            _uiState.update { it.copy(bannerError = "请先配对并选择目标电脑") }
            return
        }
        val (host, servicePort) = parseHostPort(target.address) ?: run {
            _uiState.update { it.copy(bannerError = "目标电脑地址无效：${target.address}") }
            return
        }
        val localId = state.snapshot?.localDeviceId.orEmpty().ifBlank { "android-local" }
        val res = state.videoResolution

        videoSender.start(host, servicePort, localId, "摄像头")
        val encoder = VideoHardwareEncoder(
            width = res.width,
            height = res.height,
            fps = state.videoFps,
            bitrateBps = state.videoBitrateMbps * 1_000_000,
            isScreenBroadcast = false,
            onEncodedAccessUnit = { annexB, w, h, ts, isKey, isScreen ->
                videoSender.enqueueFrame(annexB, w, h, ts, isKey, isScreen)
            }
        )
        encoder.start().onSuccess { surface ->
            cameraEncoder = encoder
            _uiState.update { it.copy(videoEnabled = true, bannerError = null) }
            syncForegroundService()
            // Releasing CameraX's local preview before opening Camera2 avoids camera-in-use failures.
            scope.launch {
                delay(200)
                if (!_uiState.value.videoEnabled || _uiState.value.videoSourceMode != VideoSourceMode.CAMERA) return@launch
                cameraCapture.start(
                    frontCamera = state.useFrontCamera,
                    encoderSurface = surface,
                    fps = state.videoFps,
                    onStarted = {},
                    onError = { message ->
                        scope.launch {
                            stopVideoPipeline()
                            _uiState.update { it.copy(bannerError = message) }
                        }
                    }
                )
            }
        }.onFailure { error ->
            videoSender.stop()
            _uiState.update { it.copy(bannerError = error.message ?: "启动硬件 H.264 编码器失败") }
        }
    }

    fun toggleTorch() {
        _uiState.update { it.copy(torchEnabled = !it.torchEnabled) }
    }

    fun startScreenBroadcast(resultCode: Int, data: Intent) {
        if (resultCode != Activity.RESULT_OK) return
        val target = _uiState.value.selectedTargetDevice ?: run {
            _uiState.update { it.copy(bannerError = "请先配对并选择目标电脑") }
            return
        }
        val localId = _uiState.value.snapshot?.localDeviceId.orEmpty().ifBlank { "android-local" }
        val (host, servicePort) = parseHostPort(target.address) ?: run {
            _uiState.update { it.copy(bannerError = "目标电脑地址无效：${target.address}") }
            return
        }

        AirRelayForegroundService.startOrUpdate(
            context = appContext,
            statusText = "正在向 ${target.displayName} 投屏",
            usePlayback = _uiState.value.playbackEnabled,
            useMicrophone = _uiState.value.isSessionActive && _uiState.value.micEnabled && _uiState.value.hasMicPermission,
            useCamera = false,
            useMediaProjection = true
        )

        val projectionManager = appContext.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as? MediaProjectionManager
        val projection = runCatching { projectionManager?.getMediaProjection(resultCode, data) }.getOrNull()
        if (projection == null) {
            _uiState.update { it.copy(bannerError = "未能获取系统录屏授权") }
            return
        }

        val res = _uiState.value.videoResolution
        val fps = _uiState.value.videoFps
        val bitrate = _uiState.value.videoBitrateMbps * 1_000_000

        videoSender.start(host, servicePort, localId, "屏幕共享")
        val encoder = VideoHardwareEncoder(
            width = res.width,
            height = res.height,
            fps = fps,
            bitrateBps = bitrate,
            isScreenBroadcast = true,
            onEncodedAccessUnit = { annexB, w, h, ts, isKey, isScreen ->
                videoSender.enqueueFrame(annexB, w, h, ts, isKey, isScreen)
            }
        )
        encoder.start()
            .onSuccess { surface ->
                mediaProjection = projection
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
                _uiState.update { it.copy(videoEnabled = true, bannerError = null) }
            }
            .onFailure { err ->
                videoSender.stop()
                projection.stop()
                _uiState.update { it.copy(bannerError = err.message ?: "启动硬件 H.264 编码器失败") }
            }
    }

    fun stopVideoPipeline() {
        cameraCapture.stop()
        cameraEncoder?.stop()
        cameraEncoder = null
        runCatching { virtualDisplay?.release() }
        virtualDisplay = null
        runCatching { mediaProjection?.stop() }
        mediaProjection = null
        screenEncoder?.stop()
        screenEncoder = null
        videoSender.stop()
        _uiState.update { it.copy(videoEnabled = false, videoTelemetry = VideoStreamTelemetry()) }
        syncForegroundService()
    }

    private fun syncForegroundService() {
        val state = _uiState.value
        val activeAudio = state.isSessionActive && (state.micEnabled || state.playbackEnabled)
        val activeVideo = state.videoEnabled
        if (!activeAudio && !activeVideo) {
            AirRelayForegroundService.stop(appContext)
            return
        }
        val targetName = state.selectedTargetDevice?.displayName ?: "电脑"
        val status = when {
            state.isPausedByInterruption -> "通话 / 语音避让中"
            else -> buildString {
                append("已连接 ")
                append(targetName)
                if (state.micEnabled && state.playbackEnabled) append(" · 双向音频")
                else if (state.micEnabled) append(" · 麦克风推流")
                else if (state.playbackEnabled) append(" · 接收电脑声音")
                if (activeVideo) append(" · 视频")
            }
        }
        AirRelayForegroundService.startOrUpdate(
            context = appContext,
            statusText = status,
            usePlayback = state.playbackEnabled || !state.micEnabled || state.isPausedByInterruption,
            useMicrophone = state.isSessionActive && !state.isPausedByInterruption && state.micEnabled && state.hasMicPermission,
            useCamera = activeVideo && state.videoSourceMode == VideoSourceMode.CAMERA && state.hasCameraPermission,
            useMediaProjection = activeVideo && state.videoSourceMode == VideoSourceMode.SCREEN_BROADCAST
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
