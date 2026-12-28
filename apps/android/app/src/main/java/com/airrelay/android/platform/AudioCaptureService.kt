package com.airrelay.android.platform

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.MediaRecorder
import android.media.projection.MediaProjection
import android.os.Process
import com.airrelay.android.core.AudioCaptureMode
import com.airrelay.android.core.RemoteInputDevicePayload
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.max
import kotlin.math.min

/**
 * Dedicated real-time audio capture adapter supporting:
 * - Microphone (`AudioRecord`, 48 kHz interleaved stereo Float32) with live input gain (`0..150%`).
 * - System Audio (`AudioPlaybackCaptureConfiguration` via `MediaProjection`, Android 10+).
 * - Mixed mode (Microphone + System Audio summed with soft clamping).
 */
class AudioCaptureService(
    context: Context,
    private val onAudioSamples: (FloatArray, Int) -> Unit
) {
    private val audioManager = context.applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private val running = AtomicBoolean(false)
    private val micGainPercent = AtomicInteger(100)
    private var captureThread: Thread? = null
    private var preferredDeviceId: String? = null
    private var activeMode: AudioCaptureMode = AudioCaptureMode.MICROPHONE

    val isRunning: Boolean get() = running.get()

    fun setMicGainPercent(percent: Int) {
        micGainPercent.set(percent.coerceIn(0, 150))
    }

    fun listInputDevices(): List<RemoteInputDevicePayload> {
        val inputs = audioManager.getDevices(AudioManager.GET_DEVICES_INPUTS)
        val filtered = inputs.filter { isUserSelectableMic(it.type) }
        if (filtered.isEmpty()) {
            return listOf(RemoteInputDevicePayload(id = "builtin", name = "本机麦克风", isDefault = true))
        }
        return filtered.mapIndexed { index, info ->
            val label = buildDeviceLabel(info)
            RemoteInputDevicePayload(
                id = info.id.toString(),
                name = label,
                isDefault = index == 0
            )
        }
    }

    fun selectPreferredDevice(deviceId: String?) {
        preferredDeviceId = deviceId
        if (running.get() && activeMode.usesMicrophone) {
            stop()
            start(activeMode, null)
        }
    }

    @SuppressLint("MissingPermission")
    @Synchronized
    fun start(
        mode: AudioCaptureMode = AudioCaptureMode.MICROPHONE,
        mediaProjection: MediaProjection? = null
    ): Result<Unit> {
        if (running.get()) stop()
        activeMode = mode

        val micPair = if (mode.usesMicrophone) {
            createMicAudioRecord()
                ?: return Result.failure(IllegalStateException("无法初始化 48 kHz 麦克风采集设备"))
        } else {
            null
        }

        var systemAudioError: String? = null
        val sysRecord = if (mode.usesSystemAudio && mediaProjection != null) {
            createSystemAudioRecord(mediaProjection).getOrElse { err ->
                systemAudioError = err.message ?: err.javaClass.simpleName
                null
            }
        } else {
            null
        }

        if (micPair == null && sysRecord == null) {
            val message = systemAudioError?.let { "启动系统内录失败：$it" }
                ?: "系统内录需要先完成屏幕/音频采集授权"
            return Result.failure(IllegalStateException(message))
        }

        micPair?.first?.let { record ->
            preferredDeviceId?.toIntOrNull()?.let { targetId ->
                val device = audioManager.getDevices(AudioManager.GET_DEVICES_INPUTS)
                    .firstOrNull { it.id == targetId }
                if (device != null) {
                    record.preferredDevice = device
                }
            }
        }

        running.set(true)
        val worker = Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val framesPerChunk = 240 // 5 ms @ 48 kHz
            val stereoLen = framesPerChunk * 2
            val micReadBuf = FloatArray(framesPerChunk * if (micPair?.second == true) 2 else 1)
            val micStereoBuf = FloatArray(stereoLen)
            val sysStereoBuf = FloatArray(stereoLen)
            val mixBuf = FloatArray(stereoLen)

            try {
                micPair?.first?.startRecording()
                sysRecord?.startRecording()

                while (running.get()) {
                    val gain = micGainPercent.get() / 100f
                    var micSamples = 0
                    if (micPair != null) {
                        val read = micPair.first.read(micReadBuf, 0, micReadBuf.size, AudioRecord.READ_BLOCKING)
                        if (read > 0) {
                            if (micPair.second) {
                                for (i in 0 until read) {
                                    micStereoBuf[i] = clampSample(micReadBuf[i] * gain)
                                }
                                micSamples = read
                            } else {
                                for (i in 0 until read) {
                                    val s = clampSample(micReadBuf[i] * gain)
                                    micStereoBuf[i * 2] = s
                                    micStereoBuf[i * 2 + 1] = s
                                }
                                micSamples = read * 2
                            }
                        }
                    }

                    var sysSamples = 0
                    if (sysRecord != null) {
                        val readMode = if (micPair != null) AudioRecord.READ_NON_BLOCKING else AudioRecord.READ_BLOCKING
                        val read = sysRecord.read(sysStereoBuf, 0, stereoLen, readMode)
                        if (read > 0) {
                            sysSamples = read
                        }
                    }

                    when {
                        micSamples > 0 && sysSamples > 0 -> {
                            val count = max(micSamples, sysSamples)
                            for (i in 0 until count) {
                                val m = if (i < micSamples) micStereoBuf[i] else 0f
                                val s = if (i < sysSamples) sysStereoBuf[i] else 0f
                                mixBuf[i] = clampSample(m + s)
                            }
                            onAudioSamples(mixBuf, count)
                        }
                        micSamples > 0 -> onAudioSamples(micStereoBuf, micSamples)
                        sysSamples > 0 -> onAudioSamples(sysStereoBuf, sysSamples)
                    }
                }
            } finally {
                runCatching { micPair?.first?.stop() }
                runCatching { micPair?.first?.release() }
                runCatching { sysRecord?.stop() }
                runCatching { sysRecord?.release() }
            }
        }, "airrelay-android-audio-capture")
        captureThread = worker
        worker.start()
        return Result.success(Unit)
    }

    @Synchronized
    fun stop() {
        if (!running.getAndSet(false)) return
        captureThread?.let { thread ->
            runCatching { thread.join(600) }
        }
        captureThread = null
    }

    private fun clampSample(v: Float): Float = min(1.0f, max(-1.0f, v))

    @SuppressLint("MissingPermission")
    private fun createSystemAudioRecord(projection: MediaProjection): Result<AudioRecord> {
        val minBytes = AudioRecord.getMinBufferSize(
            SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_IN_STEREO,
            AudioFormat.ENCODING_PCM_FLOAT
        )
        if (minBytes <= 0) {
            return Result.failure(IllegalStateException("设备不支持 48 kHz 立体声内录格式"))
        }
        val config = AudioPlaybackCaptureConfiguration.Builder(projection)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
            .build()
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
            .setSampleRate(SAMPLE_RATE_HZ)
            .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
            .build()
        val recorder = runCatching {
            AudioRecord.Builder()
                .setAudioFormat(format)
                .setBufferSizeInBytes(maxOf(minBytes * 2, 4096))
                .setAudioPlaybackCaptureConfig(config)
                .build()
        }.getOrElse { err ->
            return Result.failure(err)
        }
        return if (recorder.state == AudioRecord.STATE_INITIALIZED) {
            Result.success(recorder)
        } else {
            recorder.release()
            Result.failure(IllegalStateException("AudioRecord 内录初始化未就绪（请确认已授予录音权限）"))
        }
    }

    @SuppressLint("MissingPermission")
    private fun createMicAudioRecord(): Pair<AudioRecord, Boolean>? {
        val configs = listOf(
            AudioFormat.CHANNEL_IN_STEREO to true,
            AudioFormat.CHANNEL_IN_MONO to false
        )
        for ((channelMask, isStereo) in configs) {
            val minBytes = AudioRecord.getMinBufferSize(
                SAMPLE_RATE_HZ,
                channelMask,
                AudioFormat.ENCODING_PCM_FLOAT
            )
            if (minBytes <= 0) continue
            val bufferBytes = maxOf(minBytes * 2, 4096)
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
                .setSampleRate(SAMPLE_RATE_HZ)
                .setChannelMask(channelMask)
                .build()
            val recorder = runCatching {
                AudioRecord.Builder()
                    .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
                    .setAudioFormat(format)
                    .setBufferSizeInBytes(bufferBytes)
                    .build()
            }.getOrNull() ?: continue

            if (recorder.state == AudioRecord.STATE_INITIALIZED) {
                return recorder to isStereo
            }
            recorder.release()
        }
        return null
    }

    private fun isUserSelectableMic(type: Int): Boolean = when (type) {
        AudioDeviceInfo.TYPE_BUILTIN_MIC,
        AudioDeviceInfo.TYPE_WIRED_HEADSET,
        AudioDeviceInfo.TYPE_USB_DEVICE,
        AudioDeviceInfo.TYPE_USB_HEADSET,
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
        AudioDeviceInfo.TYPE_BLE_HEADSET -> true
        else -> false
    }

    private fun buildDeviceLabel(info: AudioDeviceInfo): String {
        val product = info.productName?.toString()?.trim().orEmpty()
        val kind = when (info.type) {
            AudioDeviceInfo.TYPE_BUILTIN_MIC -> "本机麦克风"
            AudioDeviceInfo.TYPE_WIRED_HEADSET -> "有线耳机麦"
            AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET -> "USB-C 麦克风"
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET -> "蓝牙麦克风"
            else -> "音频输入"
        }
        return if (product.isNotEmpty() && !product.equals(kind, ignoreCase = true)) {
            "$kind · $product"
        } else {
            kind
        }
    }

    companion object {
        const val SAMPLE_RATE_HZ = 48_000
    }
}
