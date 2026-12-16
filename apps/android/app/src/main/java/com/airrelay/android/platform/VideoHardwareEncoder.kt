package com.airrelay.android.platform

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Bundle
import android.view.Surface
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Low-latency hardware H.264 Annex-B encoder backed by Android `MediaCodec` Surface input.
 * Can be driven directly by `VirtualDisplay` (MediaProjection) or Camera2/CameraX Surface.
 */
class VideoHardwareEncoder(
    private val width: Int,
    private val height: Int,
    private val fps: Int,
    private val bitrateBps: Int,
    private val isScreenBroadcast: Boolean,
    private val onEncodedAccessUnit: (
        annexB: ByteArray,
        width: Int,
        height: Int,
        timestampUs: Long,
        isKeyframe: Boolean,
        isScreenBroadcast: Boolean
    ) -> Unit
) {
    private val running = AtomicBoolean(false)
    private var codec: MediaCodec? = null
    private var inputSurface: Surface? = null
    private var drainThread: Thread? = null
    private var cachedSpsPps: ByteArray? = null

    fun start(): Result<Surface> = runCatching {
        val format = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
            setInteger(MediaFormat.KEY_MAX_B_FRAMES, 0)
            setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        val codecInfo = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { info ->
            info.isEncoder && info.isHardwareAccelerated &&
                info.supportedTypes.any { it.equals(MediaFormat.MIMETYPE_VIDEO_AVC, ignoreCase = true) } &&
                runCatching {
                    val capabilities = info.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC)
                    capabilities.colorFormats.contains(MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface) &&
                        capabilities.videoCapabilities?.areSizeAndRateSupported(width, height, fps.toDouble()) == true
                }.getOrDefault(false)
        } ?: throw IllegalStateException("设备没有支持 ${width}×${height} ${fps}fps 的硬件 H.264 编码器")
        val encoder = MediaCodec.createByCodecName(codecInfo.name)
        var createdSurface: Surface? = null
        val surface = try {
            encoder.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            encoder.createInputSurface().also {
                createdSurface = it
                encoder.start()
            }
        } catch (error: Exception) {
            runCatching { createdSurface?.release() }
            runCatching { encoder.release() }
            throw error
        }

        codec = encoder
        inputSurface = surface
        running.set(true)

        val worker = Thread({ drainLoop(encoder) }, "airrelay-android-h264-drain")
        drainThread = worker
        worker.start()
        surface
    }

    fun requestKeyframe() {
        val encoder = codec ?: return
        runCatching {
            val params = Bundle().apply {
                putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
            }
            encoder.setParameters(params)
        }
    }

    @Synchronized
    fun stop() {
        if (!running.getAndSet(false)) return
        drainThread?.let { runCatching { it.join(600) } }
        drainThread = null
        runCatching { codec?.stop() }
        runCatching { codec?.release() }
        codec = null
        runCatching { inputSurface?.release() }
        inputSurface = null
        cachedSpsPps = null
    }

    private fun drainLoop(encoder: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        while (running.get()) {
            val outputIndex = runCatching { encoder.dequeueOutputBuffer(info, 20_000) }.getOrElse { -1 }
            if (outputIndex >= 0) {
                try {
                    val buf = encoder.getOutputBuffer(outputIndex)
                    if (buf != null && info.size > 0) {
                        buf.position(info.offset)
                        buf.limit(info.offset + info.size)
                        val chunk = ByteArray(info.size)
                        buf.get(chunk)

                        val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                        if (isConfig) {
                            cachedSpsPps = chunk
                        } else {
                            val isKey = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                            val payload = if (isKey && cachedSpsPps != null && !startsWithSps(chunk)) {
                                cachedSpsPps!! + chunk
                            } else {
                                chunk
                            }
                            onEncodedAccessUnit(
                                payload,
                                width,
                                height,
                                info.presentationTimeUs,
                                isKey,
                                isScreenBroadcast
                            )
                        }
                    }
                } finally {
                    runCatching { encoder.releaseOutputBuffer(outputIndex, false) }
                }
            }
        }
    }

    private fun startsWithSps(data: ByteArray): Boolean {
        if (data.size < 5) return false
        val offset = if (data[0] == 0.toByte() && data[1] == 0.toByte() && data[2] == 0.toByte() && data[3] == 1.toByte()) {
            4
        } else if (data[0] == 0.toByte() && data[1] == 0.toByte() && data[2] == 1.toByte()) {
            3
        } else {
            return false
        }
        return (data[offset].toInt() and 0x1F) == 7
    }
}
