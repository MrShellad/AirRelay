package com.airrelay.android

import android.Manifest
import android.content.Context
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.material3.windowsizeclass.ExperimentalMaterial3WindowSizeClassApi
import androidx.compose.material3.windowsizeclass.calculateWindowSizeClass
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import com.airrelay.android.ui.AirRelayAppRoot
import com.airrelay.android.ui.theme.AirRelayTheme

class MainActivity : ComponentActivity() {

    private val coordinator get() = (application as AirRelayApplication).coordinator
    private var pendingProjectionStartsVideo: Boolean = true
    private var pendingSystemAudioAuthAfterMicPerm: Boolean = false

    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) {
        coordinator.refreshPermissions()
        coordinator.refreshInputDevices()
        if (pendingSystemAudioAuthAfterMicPerm) {
            pendingSystemAudioAuthAfterMicPerm = false
            if (coordinator.uiState.value.hasMicPermission) {
                launchMediaProjectionConsent(startScreenVideo = false)
            }
        }
    }

    private val screenCaptureLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val data = result.data
        if (data != null) {
            coordinator.handleMediaProjectionResult(
                resultCode = result.resultCode,
                data = data,
                startScreenVideo = pendingProjectionStartsVideo
            )
        }
    }

    @OptIn(ExperimentalMaterial3WindowSizeClassApi::class)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            permissionLauncher.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS))
        }

        setContent {
            val windowSizeClass = calculateWindowSizeClass(this)
            val uiState by coordinator.uiState.collectAsState()

            AirRelayTheme(appearanceMode = uiState.appearanceMode) {
                AirRelayAppRoot(
                    state = uiState,
                    widthSizeClass = windowSizeClass.widthSizeClass,
                    onSelectTab = coordinator::selectTab,
                    onToggleSession = {
                        if (!uiState.isSessionActive && uiState.micEnabled && (uiState.audioCaptureMode.usesMicrophone || uiState.audioCaptureMode.usesSystemAudio) && !uiState.hasMicPermission) {
                            requestAudioPermissions()
                        } else {
                            coordinator.toggleSession()
                        }
                    },
                    onToggleSendTarget = coordinator::setSendTargetEnabled,
                    onToggleReceiveSource = coordinator::setReceiveSourceEnabled,
                    onToggleMic = coordinator::setMicEnabled,
                    onSelectAudioCaptureMode = coordinator::setAudioCaptureMode,
                    onChangeMicGainPercent = coordinator::setMicGainPercent,
                    onRequestSystemAudioAuth = {
                        if (!uiState.hasMicPermission) {
                            pendingSystemAudioAuthAfterMicPerm = true
                            requestAudioPermissions()
                        } else {
                            launchMediaProjectionConsent(startScreenVideo = false)
                        }
                    },
                    onSelectInputDevice = coordinator::selectInputDevice,
                    onRequestMicPermission = ::requestAudioPermissions,
                    onTogglePlayback = coordinator::setPlaybackEnabled,
                    onTogglePlaybackMuted = coordinator::setPlaybackMuted,
                    onChangePlaybackGain = coordinator::setPlaybackGain,
                    onToggleVideoEnabled = coordinator::setVideoEnabled,
                    onSelectVideoSourceMode = coordinator::setVideoSourceMode,
                    onSelectVideoResolution = coordinator::setVideoResolution,
                    onSelectVideoFps = coordinator::setVideoFps,
                    onSelectVideoBitrate = coordinator::setVideoBitrate,
                    onToggleCameraMirrored = coordinator::setCameraMirrored,
                    onToggleBroadcastSystemAudio = coordinator::setBroadcastSystemAudioEnabled,
                    onToggleTorch = coordinator::toggleTorch,
                    onFlipCamera = coordinator::flipCamera,
                    onCameraFrameAvailable = coordinator::onCameraFrameAvailable,
                    onRequestCameraPermission = {
                        permissionLauncher.launch(arrayOf(Manifest.permission.CAMERA))
                    },
                    onRequestScreenBroadcast = { launchMediaProjectionConsent(startScreenVideo = true) },
                    onStopVideo = { coordinator.stopVideoPipeline() },
                    onBeginPairing = coordinator::beginPairing,
                    onBeginQrPairing = coordinator::beginQrPairing,
                    onBeginManualPairing = coordinator::beginManualPairing,
                    onToggleRemoteServiceEnabled = coordinator::setRemoteServiceEnabled,
                    onRenameRemoteDevice = { id, name, icon ->
                        coordinator.renameRemoteDevice(id, name, icon)
                    },
                    onConfirmPairing = coordinator::confirmPairing,
                    onRejectPairing = coordinator::rejectPairing,
                    onRevokePairing = coordinator::revokePairing,
                    onRefreshDiscovery = coordinator::refreshDiscovery,
                    onToggleAutoStart = coordinator::setAutoStartStreamingOnLaunch,
                    onSelectAutoStartTarget = coordinator::setAutoStartTargetDevice,
                    onToggleRestoreLastOnly = coordinator::setRestoreLastSessionStateOnly,
                    onToggleAutoResumeInterruption = coordinator::setAutoResumeAfterInterruption,
                    onSelectBitrate = coordinator::setBitratePreset,
                    onToggleHiRes24Bit = coordinator::setHiRes24BitEnabled,
                    onToggleEncrypted = coordinator::setEncryptedTransport,
                    onSelectDenoise = coordinator::setDenoiseLevel,
                    onToggleTestTone = coordinator::setTestToneEnabled,
                    onSelectIdleAutoStop = coordinator::setIdleAutoStopPreset,
                    onSelectMaxReconnectAttempts = coordinator::setMaxReconnectAttempts,
                    onSelectAppearanceMode = coordinator::setAppearanceMode,
                    onToggleHaptics = coordinator::setHapticsEnabled,
                    onToggleDiagnosticLogging = coordinator::setDiagnosticLoggingEnabled,
                    onUpdateLocalDeviceName = coordinator::updateLocalDeviceName,
                    onOpenDiagnostics = coordinator::setShowDiagnostics,
                    onResetDiagnostics = coordinator::resetDiagnostics,
                    onBuildDiagnosticsReport = coordinator::buildDiagnosticsReportText,
                    onOpenSystemSettings = ::openAppSystemSettings,
                    onDismissError = coordinator::dismissBannerError,
                    onDismissPowerSavingNotice = coordinator::dismissPowerSavingNotice
                )
            }
        }
    }

    override fun onResume() {
        super.onResume()
        coordinator.refreshPermissions()
    }

    private fun requestAudioPermissions() {
        val perms = mutableListOf(Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            perms.add(Manifest.permission.BLUETOOTH_CONNECT)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            perms.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        permissionLauncher.launch(perms.toTypedArray())
    }

    private fun launchMediaProjectionConsent(startScreenVideo: Boolean) {
        pendingProjectionStartsVideo = startScreenVideo
        val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as? MediaProjectionManager ?: return
        screenCaptureLauncher.launch(manager.createScreenCaptureIntent())
    }

    private fun openAppSystemSettings() {
        val intent = Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", packageName, null)
        )
        runCatching { startActivity(intent) }
    }
}
