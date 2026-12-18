package com.airrelay.android.app

import android.content.Context
import com.airrelay.android.core.AppAppearanceMode
import com.airrelay.android.core.AudioBitratePreset
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.IdleAutoStopPreset
import com.airrelay.android.core.MaxReconnectAttemptsPreset
import com.airrelay.android.core.VideoBitratePreset
import com.airrelay.android.core.VideoFpsPreset
import com.airrelay.android.core.VideoResolutionPreset

/**
 * Lightweight local settings store for Android client automation, audio quality,
 * power saving, reconnect limits, and appearance preferences.
 */
class AirRelayPreferences(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    var autoStartStreamingOnLaunch: Boolean
        get() = prefs.getBoolean(KEY_AUTO_START, false)
        set(value) = prefs.edit().putBoolean(KEY_AUTO_START, value).apply()

    var autoStartTargetDeviceId: String?
        get() = prefs.getString(KEY_AUTO_START_TARGET, null)?.takeIf { it.isNotBlank() }
        set(value) = prefs.edit().putString(KEY_AUTO_START_TARGET, value).apply()

    var restoreLastSessionStateOnly: Boolean
        get() = prefs.getBoolean(KEY_RESTORE_LAST_ONLY, false)
        set(value) = prefs.edit().putBoolean(KEY_RESTORE_LAST_ONLY, value).apply()

    var lastSessionWasActive: Boolean
        get() = prefs.getBoolean(KEY_LAST_SESSION_ACTIVE, false)
        set(value) = prefs.edit().putBoolean(KEY_LAST_SESSION_ACTIVE, value).apply()

    var lastUsedTargetDeviceId: String?
        get() = prefs.getString(KEY_LAST_USED_TARGET, null)?.takeIf { it.isNotBlank() }
        set(value) = prefs.edit().putString(KEY_LAST_USED_TARGET, value).apply()

    var autoResumeAfterInterruption: Boolean
        get() = prefs.getBoolean(KEY_AUTO_RESUME_INTERRUPTION, true)
        set(value) = prefs.edit().putBoolean(KEY_AUTO_RESUME_INTERRUPTION, value).apply()

    var bitratePreset: AudioBitratePreset
        get() = AudioBitratePreset.fromKbps(prefs.getInt(KEY_BITRATE_KBPS, AudioBitratePreset.OPUS_128.kbps))
        set(value) = prefs.edit().putInt(KEY_BITRATE_KBPS, value.kbps).apply()

    var encryptedTransport: Boolean
        get() = prefs.getBoolean(KEY_ENCRYPTED_TRANSPORT, false)
        set(value) = prefs.edit().putBoolean(KEY_ENCRYPTED_TRANSPORT, value).apply()

    var denoiseLevel: Int
        get() = prefs.getInt(KEY_DENOISE_LEVEL, 0).coerceIn(0, 2)
        set(value) = prefs.edit().putInt(KEY_DENOISE_LEVEL, value.coerceIn(0, 2)).apply()

    var audioCaptureMode: AudioCaptureMode
        get() = AudioCaptureMode.fromKey(prefs.getString(KEY_AUDIO_CAPTURE_MODE, AudioCaptureMode.MICROPHONE.wireKey))
        set(value) = prefs.edit().putString(KEY_AUDIO_CAPTURE_MODE, value.wireKey).apply()

    var micGainPercent: Int
        get() = prefs.getInt(KEY_MIC_GAIN_PERCENT, 100).coerceIn(0, 150)
        set(value) = prefs.edit().putInt(KEY_MIC_GAIN_PERCENT, value.coerceIn(0, 150)).apply()

    var videoResolution: VideoResolutionPreset
        get() = VideoResolutionPreset.entries.firstOrNull {
            it.label == prefs.getString(KEY_VIDEO_RESOLUTION, VideoResolutionPreset.HD_720P.label)
        } ?: VideoResolutionPreset.HD_720P
        set(value) = prefs.edit().putString(KEY_VIDEO_RESOLUTION, value.label).apply()

    var videoFps: VideoFpsPreset
        get() = VideoFpsPreset.fromFps(prefs.getInt(KEY_VIDEO_FPS, VideoFpsPreset.FPS_30.fps))
        set(value) = prefs.edit().putInt(KEY_VIDEO_FPS, value.fps).apply()

    var videoBitrate: VideoBitratePreset
        get() = VideoBitratePreset.fromBps(prefs.getInt(KEY_VIDEO_BITRATE, VideoBitratePreset.MBPS_4.bps))
        set(value) = prefs.edit().putInt(KEY_VIDEO_BITRATE, value.bps).apply()

    var cameraMirrored: Boolean
        get() = prefs.getBoolean(KEY_CAMERA_MIRRORED, false)
        set(value) = prefs.edit().putBoolean(KEY_CAMERA_MIRRORED, value).apply()

    var broadcastSystemAudioEnabled: Boolean
        get() = prefs.getBoolean(KEY_BROADCAST_SYS_AUDIO, true)
        set(value) = prefs.edit().putBoolean(KEY_BROADCAST_SYS_AUDIO, value).apply()

    var diagnosticLoggingEnabled: Boolean
        get() = prefs.getBoolean(KEY_DIAGNOSTIC_LOGGING, true)
        set(value) = prefs.edit().putBoolean(KEY_DIAGNOSTIC_LOGGING, value).apply()

    var idleAutoStopPreset: IdleAutoStopPreset
        get() = IdleAutoStopPreset.fromMinutes(prefs.getInt(KEY_IDLE_AUTO_STOP_MIN, IdleAutoStopPreset.MIN_15.minutes))
        set(value) = prefs.edit().putInt(KEY_IDLE_AUTO_STOP_MIN, value.minutes).apply()

    var maxReconnectAttempts: MaxReconnectAttemptsPreset
        get() = MaxReconnectAttemptsPreset.fromAttempts(
            prefs.getInt(KEY_MAX_RECONNECT_ATTEMPTS, MaxReconnectAttemptsPreset.TIMES_5.attempts)
        )
        set(value) = prefs.edit().putInt(KEY_MAX_RECONNECT_ATTEMPTS, value.attempts).apply()

    var appearanceMode: AppAppearanceMode
        get() = AppAppearanceMode.fromKey(prefs.getString(KEY_APPEARANCE_MODE, AppAppearanceMode.DARK.key))
        set(value) = prefs.edit().putString(KEY_APPEARANCE_MODE, value.key).apply()

    var hapticsEnabled: Boolean
        get() = prefs.getBoolean(KEY_HAPTICS_ENABLED, true)
        set(value) = prefs.edit().putBoolean(KEY_HAPTICS_ENABLED, value).apply()

    var customDeviceName: String?
        get() = prefs.getString(KEY_CUSTOM_DEVICE_NAME, null)?.trim()?.takeIf { it.isNotEmpty() }
        set(value) = prefs.edit().putString(KEY_CUSTOM_DEVICE_NAME, value?.trim()).apply()

    fun getRemoteDeviceAlias(deviceId: String): String? =
        prefs.getString("$KEY_ALIAS_PREFIX$deviceId", null)?.trim()?.takeIf { it.isNotEmpty() }

    fun setRemoteDeviceAlias(deviceId: String, alias: String?) {
        val trimmed = alias?.trim().orEmpty()
        if (trimmed.isEmpty()) {
            prefs.edit().remove("$KEY_ALIAS_PREFIX$deviceId").apply()
        } else {
            prefs.edit().putString("$KEY_ALIAS_PREFIX$deviceId", trimmed).apply()
        }
    }

    fun loadAllAliases(deviceIds: Collection<String>): Map<String, String> {
        val result = mutableMapOf<String, String>()
        for (id in deviceIds) {
            getRemoteDeviceAlias(id)?.let { result[id] = it }
        }
        return result
    }

    fun getRemoteDeviceIcon(deviceId: String): com.airrelay.android.core.DeviceIconKind? =
        com.airrelay.android.core.DeviceIconKind.fromKey(prefs.getString("$KEY_ICON_PREFIX$deviceId", null))

    fun setRemoteDeviceIcon(deviceId: String, iconKind: com.airrelay.android.core.DeviceIconKind?) {
        if (iconKind == null) {
            prefs.edit().remove("$KEY_ICON_PREFIX$deviceId").apply()
        } else {
            prefs.edit().putString("$KEY_ICON_PREFIX$deviceId", iconKind.wireKey).apply()
        }
    }

    fun loadAllDeviceIcons(deviceIds: Collection<String>): Map<String, com.airrelay.android.core.DeviceIconKind> {
        val result = mutableMapOf<String, com.airrelay.android.core.DeviceIconKind>()
        for (id in deviceIds) {
            getRemoteDeviceIcon(id)?.let { result[id] = it }
        }
        return result
    }

    companion object {
        private const val PREFS_NAME = "airrelay_android_prefs"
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
