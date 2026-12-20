package com.airrelay.android.app

import android.content.Context
import android.content.SharedPreferences
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.DeviceIconKind
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.core.VideoBitratePreset
import com.airrelay.android.core.VideoFpsPreset
import com.airrelay.android.core.VideoResolutionPreset
import com.airrelay.android.core.VideoSourceMode

/**
 * Durable local settings store for Android client state (session toggles, audio/video presets,
 * routing selections, automation, power saving, reconnect limits, and appearance).
 * Uses synchronous `commit()` so swiping the app away immediately after toggling never loses state.
 */
class AirRelayPreferences(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    private inline fun write(block: SharedPreferences.Editor.() -> Unit) {
        prefs.edit().apply(block).commit()
    }

    // --- Session & Media Toggles ---
    var micEnabled: Boolean
        get() = prefs.getBoolean(KEY_MIC_ENABLED, true)
        set(value) = write { putBoolean(KEY_MIC_ENABLED, value) }

    var playbackEnabled: Boolean
        get() = prefs.getBoolean(KEY_PLAYBACK_ENABLED, false)
        set(value) = write { putBoolean(KEY_PLAYBACK_ENABLED, value) }

    var playbackMuted: Boolean
        get() = prefs.getBoolean(KEY_PLAYBACK_MUTED, false)
        set(value) = write { putBoolean(KEY_PLAYBACK_MUTED, value) }

    var playbackGain: Float
        get() = prefs.getFloat(KEY_PLAYBACK_GAIN, 1.0f).coerceIn(0f, 2f)
        set(value) = write { putFloat(KEY_PLAYBACK_GAIN, value.coerceIn(0f, 2f)) }

    var videoEnabled: Boolean
        get() = prefs.getBoolean(KEY_VIDEO_ENABLED, false)
        set(value) = write { putBoolean(KEY_VIDEO_ENABLED, value) }

    var videoSourceMode: VideoSourceMode
        get() = VideoSourceMode.entries.firstOrNull {
            it.name == prefs.getString(KEY_VIDEO_SOURCE_MODE, VideoSourceMode.CAMERA.name)
        } ?: VideoSourceMode.CAMERA
        set(value) = write { putString(KEY_VIDEO_SOURCE_MODE, value.name) }

    var useFrontCamera: Boolean
        get() = prefs.getBoolean(KEY_USE_FRONT_CAMERA, false)
        set(value) = write { putBoolean(KEY_USE_FRONT_CAMERA, value) }

    var selectedInputDeviceId: String?
        get() = prefs.getString(KEY_SELECTED_INPUT_DEVICE, null)?.takeIf { it.isNotBlank() }
        set(value) = write { putString(KEY_SELECTED_INPUT_DEVICE, value) }

    // --- Routing State ---
    var hasSavedRoutingState: Boolean
        get() = prefs.getBoolean(KEY_HAS_SAVED_ROUTING, false)
        set(value) = write { putBoolean(KEY_HAS_SAVED_ROUTING, value) }

    var sendTargetDeviceIds: Set<String>
        get() = prefs.getStringSet(KEY_SEND_TARGET_IDS, emptySet())?.toSet() ?: emptySet()
        set(value) = write {
            putBoolean(KEY_HAS_SAVED_ROUTING, true)
            putStringSet(KEY_SEND_TARGET_IDS, value.toSet())
        }

    var receiveSourceDeviceIds: Set<String>
        get() = prefs.getStringSet(KEY_RECEIVE_SOURCE_IDS, emptySet())?.toSet() ?: emptySet()
        set(value) = write {
            putBoolean(KEY_HAS_SAVED_ROUTING, true)
            putStringSet(KEY_RECEIVE_SOURCE_IDS, value.toSet())
        }

    // --- Launch & Automation ---
    var autoStartStreamingOnLaunch: Boolean
        get() = prefs.getBoolean(KEY_AUTO_START, false)
        set(value) = write { putBoolean(KEY_AUTO_START, value) }

    var autoStartTargetDeviceId: String?
        get() = prefs.getString(KEY_AUTO_START_TARGET, null)?.takeIf { it.isNotBlank() }
        set(value) = write { putString(KEY_AUTO_START_TARGET, value) }

    var restoreLastSessionStateOnly: Boolean
        get() = prefs.getBoolean(KEY_RESTORE_LAST_ONLY, false)
        set(value) = write { putBoolean(KEY_RESTORE_LAST_ONLY, value) }

    var lastSessionWasActive: Boolean
        get() = prefs.getBoolean(KEY_LAST_SESSION_ACTIVE, false)
        set(value) = write { putBoolean(KEY_LAST_SESSION_ACTIVE, value) }

    var lastUsedTargetDeviceId: String?
        get() = prefs.getString(KEY_LAST_USED_TARGET, null)?.takeIf { it.isNotBlank() }
        set(value) = write { putString(KEY_LAST_USED_TARGET, value) }

    var autoResumeAfterInterruption: Boolean
        get() = prefs.getBoolean(KEY_AUTO_RESUME_INTERRUPTION, true)
        set(value) = write { putBoolean(KEY_AUTO_RESUME_INTERRUPTION, value) }

    // --- Audio & Transport ---
    var bitratePreset: AudioBitratePreset
        get() = AudioBitratePreset.fromKbps(prefs.getInt(KEY_BITRATE_KBPS, AudioBitratePreset.OPUS_128.kbps))
        set(value) = write { putInt(KEY_BITRATE_KBPS, value.kbps) }

    var encryptedTransport: Boolean
        get() = prefs.getBoolean(KEY_ENCRYPTED_TRANSPORT, false)
        set(value) = write { putBoolean(KEY_ENCRYPTED_TRANSPORT, value) }

    var denoiseLevel: Int
        get() = prefs.getInt(KEY_DENOISE_LEVEL, 0).coerceIn(0, 2)
        set(value) = write { putInt(KEY_DENOISE_LEVEL, value.coerceIn(0, 2)) }

    var audioCaptureMode: AudioCaptureMode
        get() = AudioCaptureMode.fromKey(prefs.getString(KEY_AUDIO_CAPTURE_MODE, AudioCaptureMode.MICROPHONE.wireKey))
        set(value) = write { putString(KEY_AUDIO_CAPTURE_MODE, value.wireKey) }

    var micGainPercent: Int
        get() = prefs.getInt(KEY_MIC_GAIN_PERCENT, 100).coerceIn(0, 150)
        set(value) = write { putInt(KEY_MIC_GAIN_PERCENT, value.coerceIn(0, 150)) }

    // --- Video Presets ---
    var videoResolution: VideoResolutionPreset
        get() = VideoResolutionPreset.entries.firstOrNull {
            it.label == prefs.getString(KEY_VIDEO_RESOLUTION, VideoResolutionPreset.HD_720P.label)
        } ?: VideoResolutionPreset.HD_720P
        set(value) = write { putString(KEY_VIDEO_RESOLUTION, value.label) }

    var videoFps: VideoFpsPreset
        get() = VideoFpsPreset.fromFps(prefs.getInt(KEY_VIDEO_FPS, VideoFpsPreset.FPS_30.fps))
        set(value) = write { putInt(KEY_VIDEO_FPS, value.fps) }

    var videoBitrate: VideoBitratePreset
        get() = VideoBitratePreset.fromBps(prefs.getInt(KEY_VIDEO_BITRATE, VideoBitratePreset.MBPS_4.bps))
        set(value) = write { putInt(KEY_VIDEO_BITRATE, value.bps) }

    var cameraMirrored: Boolean
        get() = prefs.getBoolean(KEY_CAMERA_MIRRORED, false)
        set(value) = write { putBoolean(KEY_CAMERA_MIRRORED, value) }

    var broadcastSystemAudioEnabled: Boolean
        get() = prefs.getBoolean(KEY_BROADCAST_SYS_AUDIO, true)
        set(value) = write { putBoolean(KEY_BROADCAST_SYS_AUDIO, value) }

    var diagnosticLoggingEnabled: Boolean
        get() = prefs.getBoolean(KEY_DIAGNOSTIC_LOGGING, true)
        set(value) = write { putBoolean(KEY_DIAGNOSTIC_LOGGING, value) }

    // --- Power & Reconnect ---
    var idleAutoStopPreset: IdleAutoStopPreset
        get() = IdleAutoStopPreset.fromMinutes(prefs.getInt(KEY_IDLE_AUTO_STOP_MIN, IdleAutoStopPreset.MIN_15.minutes))
        set(value) = write { putInt(KEY_IDLE_AUTO_STOP_MIN, value.minutes) }

    var maxReconnectAttempts: MaxReconnectAttemptsPreset
        get() = MaxReconnectAttemptsPreset.fromAttempts(
            prefs.getInt(KEY_MAX_RECONNECT_ATTEMPTS, MaxReconnectAttemptsPreset.TIMES_5.attempts)
        )
        set(value) = write { putInt(KEY_MAX_RECONNECT_ATTEMPTS, value.attempts) }

    // --- Appearance & Feedback ---
    var appearanceMode: AppAppearanceMode
        get() = AppAppearanceMode.fromKey(prefs.getString(KEY_APPEARANCE_MODE, AppAppearanceMode.DARK.key))
        set(value) = write { putString(KEY_APPEARANCE_MODE, value.key) }

    var hapticsEnabled: Boolean
        get() = prefs.getBoolean(KEY_HAPTICS_ENABLED, true)
        set(value) = write { putBoolean(KEY_HAPTICS_ENABLED, value) }

    var customDeviceName: String?
        get() = prefs.getString(KEY_CUSTOM_DEVICE_NAME, null)?.trim()?.takeIf { it.isNotEmpty() }
        set(value) = write { putString(KEY_CUSTOM_DEVICE_NAME, value?.trim()) }

    fun getRemoteDeviceAlias(deviceId: String): String? =
        prefs.getString("$KEY_ALIAS_PREFIX$deviceId", null)?.trim()?.takeIf { it.isNotEmpty() }

    fun setRemoteDeviceAlias(deviceId: String, alias: String?) {
        val trimmed = alias?.trim().orEmpty()
        write {
            if (trimmed.isEmpty()) remove("$KEY_ALIAS_PREFIX$deviceId")
            else putString("$KEY_ALIAS_PREFIX$deviceId", trimmed)
        }
    }

    fun loadAllAliases(deviceIds: Collection<String>): Map<String, String> {
        val result = mutableMapOf<String, String>()
        for (id in deviceIds) {
            getRemoteDeviceAlias(id)?.let { result[id] = it }
        }
        return result
    }

    fun getRemoteDeviceIcon(deviceId: String): DeviceIconKind? =
        DeviceIconKind.fromKey(prefs.getString("$KEY_ICON_PREFIX$deviceId", null))

    fun setRemoteDeviceIcon(deviceId: String, iconKind: DeviceIconKind?) {
        write {
            if (iconKind == null) remove("$KEY_ICON_PREFIX$deviceId")
            else putString("$KEY_ICON_PREFIX$deviceId", iconKind.wireKey)
        }
    }

    fun loadAllDeviceIcons(deviceIds: Collection<String>): Map<String, DeviceIconKind> {
        val result = mutableMapOf<String, DeviceIconKind>()
        for (id in deviceIds) {
            getRemoteDeviceIcon(id)?.let { result[id] = it }
        }
        return result
    }

    companion object {
        private const val PREFS_NAME = "airrelay_android_prefs"
        private const val KEY_MIC_ENABLED = "mic_enabled"
        private const val KEY_PLAYBACK_ENABLED = "playback_enabled"
        private const val KEY_PLAYBACK_MUTED = "playback_muted"
        private const val KEY_PLAYBACK_GAIN = "playback_gain"
        private const val KEY_VIDEO_ENABLED = "video_enabled"
        private const val KEY_VIDEO_SOURCE_MODE = "video_source_mode"
        private const val KEY_USE_FRONT_CAMERA = "use_front_camera"
        private const val KEY_SELECTED_INPUT_DEVICE = "selected_input_device"
        private const val KEY_HAS_SAVED_ROUTING = "has_saved_routing"
        private const val KEY_SEND_TARGET_IDS = "send_target_ids"
        private const val KEY_RECEIVE_SOURCE_IDS = "receive_source_ids"
        private const val KEY_AUTO_START = "auto_start_on_launch"
        private const val KEY_AUTO_START_TARGET = "auto_start_target_id"
        private const val KEY_RESTORE_LAST_ONLY = "restore_last_session_only"
        private const val KEY_LAST_SESSION_ACTIVE = "last_session_was_active"
        private const val KEY_LAST_USED_TARGET = "last_used_target_id"
        private const val KEY_AUTO_RESUME_INTERRUPTION = "auto_resume_after_interruption"
        private const val KEY_BITRATE_KBPS = "bitrate_kbps"
        private const val KEY_ENCRYPTED_TRANSPORT = "encrypted_transport"
        private const val KEY_DENOISE_LEVEL = "denoise_level"
        private const val KEY_IDLE_AUTO_STOP_MIN = "idle_auto_stop_minutes"
        private const val KEY_MAX_RECONNECT_ATTEMPTS = "max_reconnect_attempts"
        private const val KEY_APPEARANCE_MODE = "appearance_mode"
        private const val KEY_HAPTICS_ENABLED = "haptics_enabled"
        private const val KEY_CUSTOM_DEVICE_NAME = "custom_device_name"
        private const val KEY_ALIAS_PREFIX = "remote_alias_"
        private const val KEY_ICON_PREFIX = "remote_icon_"
        private const val KEY_AUDIO_CAPTURE_MODE = "audio_capture_mode"
        private const val KEY_MIC_GAIN_PERCENT = "mic_gain_percent"
        private const val KEY_VIDEO_RESOLUTION = "video_resolution"
        private const val KEY_VIDEO_FPS = "video_fps"
        private const val KEY_VIDEO_BITRATE = "video_bitrate"
        private const val KEY_CAMERA_MIRRORED = "camera_mirrored"
        private const val KEY_BROADCAST_SYS_AUDIO = "broadcast_sys_audio"
        private const val KEY_DIAGNOSTIC_LOGGING = "diagnostic_logging"
    }
}
