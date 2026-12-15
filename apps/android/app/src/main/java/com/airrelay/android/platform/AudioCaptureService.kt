package com.airrelay.android.platform

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Process
import com.airrelay.android.core.RemoteInputDevicePayload
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Dedicated real-time microphone capture adapter normalizing Android `AudioRecord` input into
 * 48 kHz interleaved stereo Float32 frames pushed into the lock-avoiding Rust `AudioIngestSlot`.
 */
class AudioCaptureService(
    context: Context,
    private val onAudioSamples: (FloatArray, Int) -> Unit
) {
    private val audioManager = context.applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private val running = AtomicBoolean(false)
    private var captureThread: Thread? = null
    private var preferredDeviceId: String? = null

    val isRunning: Boolean get() = running.get()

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
        if (running.get()) {
            stop()
            start()
        }
    }

    @SuppressLint("MissingPermission")
    @Synchronized
    fun start(): Result<Unit> {
        if (running.get()) return Result.success(Unit)

        val (record, isStereo) = createAudioRecord()
            ?: return Result.failure(IllegalStateException("无法初始化 48 kHz 麦克风采集设备"))

        preferredDeviceId?.toIntOrNull()?.let { targetId ->
            val device = audioManager.getDevices(AudioManager.GET_DEVICES_INPUTS)
                .firstOrNull { it.id == targetId }
            if (device != null) {
                record.preferredDevice = device
            }
        }

        running.set(true)
        val worker = Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val framesPerChunk = 240 // 5 ms @ 48 kHz
            val readBuf = FloatArray(framesPerChunk * if (isStereo) 2 else 1)
            val stereoBuf = FloatArray(framesPerChunk * 2)
            try {
                record.startRecording()
                while (running.get()) {
                    val read = record.read(readBuf, 0, readBuf.size, AudioRecord.READ_BLOCKING)
                    if (read <= 0) continue
                    if (isStereo) {
                        onAudioSamples(readBuf, read)
                    } else {
                        for (i in 0 until read) {
                            val s = readBuf[i]
                            stereoBuf[i * 2] = s
                            stereoBuf[i * 2 + 1] = s
                        }
                        onAudioSamples(stereoBuf, read * 2)
                    }
                }
            } finally {
                runCatching { record.stop() }
                runCatching { record.release() }
            }
        }, "airrelay-android-mic-capture")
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

    @SuppressLint("MissingPermission")
    private fun createAudioRecord(): Pair<AudioRecord, Boolean>? {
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
