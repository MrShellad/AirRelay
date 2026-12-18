package com.airrelay.android.core

/**
 * Sole JNI entrypoint class bridging Kotlin and `crates/relay-android-ffi` (`librelay_android_ffi.so`).
 * UI composables must never call this object directly; use [AirRelayCoreBridge] via [com.airrelay.android.app.AirRelayCoordinator].
 */
internal object AirRelayNative {
    const val STATUS_OK = 0
    const val STATUS_DROPPED_BACKPRESSURE = 1
    const val STATUS_ERR_INVALID_ARG = -1
    const val STATUS_ERR_STATE = -2
    const val STATUS_ERR_LOCK_POISONED = -3

    @Volatile
    private var loaded = false

    fun ensureLoaded() {
        if (!loaded) {
            synchronized(this) {
                if (!loaded) {
                    System.loadLibrary("relay_android_ffi")
                    loaded = true
                }
            }
        }
    }

    external fun nativeCreate(configJson: String, errOut: Array<String?>): Long
    external fun nativeDestroy(handle: Long)
    external fun nativePollSnapshotJson(handle: Long): String?

    external fun nativeUpsertDiscoveredPeer(
        handle: Long,
        hostIp: String,
        port: Int,
        txtRecordsJson: String
    ): Int

    external fun nativeRemoveDiscoveredPeer(handle: Long, deviceId: String): Int

    external fun nativeBeginPairing(handle: Long, deviceId: String): Int
    external fun nativeBeginManualPairing(handle: Long, address: String): Int
    external fun nativeConfirmPairing(handle: Long): Int
    external fun nativeRejectPairing(handle: Long): Int
    external fun nativeRevokePairing(handle: Long, deviceId: String): Int

    external fun nativeStartMicStream(handle: Long, deviceId: String): Int
    external fun nativeStopMicStream(handle: Long): Int

    external fun nativeSetBitrateKbps(handle: Long, bitrateKbps: Int): Int
    external fun nativeSetEncryptedTransport(handle: Long, enabled: Boolean): Int
    external fun nativeSetTestToneEnabled(handle: Long, enabled: Boolean): Int
    external fun nativeSetPlaybackEnabled(handle: Long, enabled: Boolean): Int
    external fun nativeSetPlaybackMuted(handle: Long, muted: Boolean): Int
    external fun nativeSetPlaybackGain(handle: Long, gain: Float): Int
    external fun nativeSetDenoiseLevel(handle: Long, level: Int): Int

    external fun nativeSetInputDevices(
        handle: Long,
        devicesJson: String,
        selectedInputId: String?
    ): Int

    external fun nativePushMetadataJson(handle: Long, payloadJson: String): Int
    external fun nativeResetDiagnostics(handle: Long): Int

    external fun nativePushAudioF32(handle: Long, samples: FloatArray, sampleCount: Int): Int
    external fun nativePullAudioF32(handle: Long, outSamples: FloatArray, maxSamples: Int): Int
}
