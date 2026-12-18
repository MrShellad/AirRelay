package com.airrelay.android.core

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.util.concurrent.atomic.AtomicLong

/**
 * Safe Kotlin wrapper owning the opaque Rust `AirRelayAndroidHandle`.
 * Enforces lifecycle bounds and translates JSON payloads between Kotlin and `relay-android-ffi`.
 */
class AirRelayCoreBridge private constructor(
    initialHandle: Long
) {
    private val handleRef = AtomicLong(initialHandle)

    val isOpen: Boolean get() = handleRef.get() != 0L

    fun pollSnapshot(): MobileCoreSnapshot? {
        val h = handleRef.get()
        if (h == 0L) return null
        val json = AirRelayNative.nativePollSnapshotJson(h) ?: return null
        return runCatching { wireJson.decodeFromString<MobileCoreSnapshot>(json) }
            .onFailure { err ->
                android.util.Log.e("AirRelayCoreBridge", "Failed to decode MobileCoreSnapshot", err)
            }
            .getOrNull()
    }

    fun upsertDiscoveredPeer(hostIp: String, port: Int, txtRecords: Map<String, String>): Boolean {
        val h = handleRef.get()
        if (h == 0L) return false
        val txtJson = wireJson.encodeToString(txtRecords)
        return AirRelayNative.nativeUpsertDiscoveredPeer(h, hostIp, port, txtJson) == AirRelayNative.STATUS_OK
    }

    fun removeDiscoveredPeer(deviceId: String) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeRemoveDiscoveredPeer(h, deviceId)
    }

    fun beginPairing(deviceId: String): Boolean {
        val h = handleRef.get()
        return h != 0L && AirRelayNative.nativeBeginPairing(h, deviceId) == AirRelayNative.STATUS_OK
    }

    fun beginManualPairing(address: String): Boolean {
        val h = handleRef.get()
        return h != 0L && AirRelayNative.nativeBeginManualPairing(h, address) == AirRelayNative.STATUS_OK
    }

    fun confirmPairing(): Boolean {
        val h = handleRef.get()
        return h != 0L && AirRelayNative.nativeConfirmPairing(h) == AirRelayNative.STATUS_OK
    }

    fun rejectPairing() {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeRejectPairing(h)
    }

    fun revokePairing(deviceId: String): Boolean {
        val h = handleRef.get()
        return h != 0L && AirRelayNative.nativeRevokePairing(h, deviceId) == AirRelayNative.STATUS_OK
    }

    fun startMicStream(deviceId: String): Boolean {
        val h = handleRef.get()
        return h != 0L && AirRelayNative.nativeStartMicStream(h, deviceId) == AirRelayNative.STATUS_OK
    }

    fun stopMicStream() {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeStopMicStream(h)
    }

    fun setBitrateKbps(kbps: Int) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetBitrateKbps(h, kbps)
    }

    fun setEncryptedTransport(enabled: Boolean) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetEncryptedTransport(h, enabled)
    }

    fun setTestToneEnabled(enabled: Boolean) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetTestToneEnabled(h, enabled)
    }

    fun setPlaybackEnabled(enabled: Boolean) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetPlaybackEnabled(h, enabled)
    }

    fun setPlaybackMuted(muted: Boolean) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetPlaybackMuted(h, muted)
    }

    fun setPlaybackGain(gain: Float) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetPlaybackGain(h, gain.coerceIn(0f, 2f))
    }

    fun setDenoiseLevel(level: Int) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeSetDenoiseLevel(h, level.coerceIn(0, 2))
    }

    fun setInputDevices(devices: List<RemoteInputDevicePayload>, selectedId: String?) {
        val h = handleRef.get()
        if (h == 0L) return
        val json = wireJson.encodeToString(devices)
        AirRelayNative.nativeSetInputDevices(h, json, selectedId)
    }

    fun pushMetadataJson(payloadJson: String) {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativePushMetadataJson(h, payloadJson)
    }

    fun resetDiagnostics() {
        val h = handleRef.get()
        if (h != 0L) AirRelayNative.nativeResetDiagnostics(h)
    }

    /** Hot-path non-blocking microphone ingest (48 kHz interleaved stereo float32). */
    fun pushAudioF32(samples: FloatArray, sampleCount: Int): Int {
        val h = handleRef.get()
        if (h == 0L) return AirRelayNative.STATUS_ERR_STATE
        return AirRelayNative.nativePushAudioF32(h, samples, sampleCount)
    }

    /** Hot-path non-blocking PC audio playback pull (48 kHz interleaved stereo float32). */
    fun pullAudioF32(outSamples: FloatArray, maxSamples: Int): Int {
        val h = handleRef.get()
        if (h == 0L) return 0
        return AirRelayNative.nativePullAudioF32(h, outSamples, maxSamples)
    }

    fun close() {
        val h = handleRef.getAndSet(0L)
        if (h != 0L) {
            AirRelayNative.nativeDestroy(h)
        }
    }

    companion object {
        private val wireJson = Json {
            ignoreUnknownKeys = true
            isLenient = true
            coerceInputValues = true
        }

        fun create(config: MobileCoreConfigPayload): Result<AirRelayCoreBridge> {
            return runCatching {
                AirRelayNative.ensureLoaded()
                val errOut = arrayOfNulls<String>(1)
                val configJson = wireJson.encodeToString(config)
                val handle = AirRelayNative.nativeCreate(configJson, errOut)
                if (handle == 0L) {
                    throw IllegalStateException(errOut[0] ?: "初始化 AirRelay Rust 核心失败")
                }
                AirRelayCoreBridge(handle)
            }
        }
    }
}
