package com.airrelay.android.platform

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.os.Bundle
import android.view.Surface
import androidx.camera.core.ImageProxy
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Low-latency hardware H.264 Annex-B encoder backed by Android `MediaCodec`.
 * Supports:
 * - Surface input mode (`startSurfaceInput()`) for `MediaProjection` VirtualDisplay.
 * - ByteBuffer YUV420 input mode (`startBufferInput()` + `encodeYuvImageProxy()`) for live CameraX streaming.
 */
class VideoHardwareEncoder(
    val width: Int,
    val height: Int,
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
    private var yuvScratch: ByteArray? = null

    fun start(): Result<Surface> = startSurfaceInput()

    fun startSurfaceInput(): Result<Surface> = runCatching {
        val encoder = createConfiguredEncoder(
            colorFormat = MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface
        )
        val surface = encoder.createInputSurface()
        encoder.start()

        codec = encoder
        inputSurface = surface
        running.set(true)

        val worker = Thread({ drainLoop(encoder) }, "airrelay-android-h264-drain")
        drainThread = worker
        worker.start()
        surface
    }

    fun startBufferInput(): Result<Unit> = runCatching {
        val encoder = createConfiguredEncoder(
            colorFormat = MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible
        )
        encoder.start()

        codec = encoder
        yuvScratch = ByteArray(width * height * 3 / 2)
        running.set(true)

        val worker = Thread({ drainLoop(encoder) }, "airrelay-android-cam-h264-drain")
        drainThread = worker
        worker.start()
    }

    /**
     * Configures hardware H.264 for smooth reliable TCP casting (2s GOP, VBR, High profile with
     * automatic fallback to default profile on devices that reject High profile).
     */
    private fun createConfiguredEncoder(colorFormat: Int): MediaCodec {
        val highFormat = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, colorFormat)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, CAST_GOP_SECONDS)
            setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR)
            setInteger(MediaFormat.KEY_PROFILE, MediaCodecInfo.CodecProfileLevel.AVCProfileHigh)
            setInteger(MediaFormat.KEY_LEVEL, MediaCodecInfo.CodecProfileLevel.AVCLevel42)
        }
        val primary = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        val configuredHigh = runCatching {
            primary.configure(highFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        }.isSuccess
        if (configuredHigh) {
            return primary
        }
        runCatching { primary.release() }

        val fallbackFormat = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, width, height).apply {
            setInteger(MediaFormat.KEY_COLOR_FORMAT, colorFormat)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateBps)
            setInteger(MediaFormat.KEY_FRAME_RATE, fps)
            setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, CAST_GOP_SECONDS)
            setInteger(MediaFormat.KEY_BITRATE_MODE, MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_VBR)
        }
        val fallback = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
        fallback.configure(fallbackFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        return fallback
    }

    /**
     * Converts a CameraX YUV_420_888 `ImageProxy` into NV12/YUV420 semi-planar bytes and feeds
     * the hardware H.264 encoder without blocking UI threads.
     */
    fun encodeYuvImageProxy(image: ImageProxy) {
        if (!running.get()) return
        val encoder = codec ?: return
        if (image.width != width || image.height != height) return
        val scratch = yuvScratch ?: return

        val inputIdx = runCatching { encoder.dequeueInputBuffer(0) }.getOrElse { -1 }
        if (inputIdx < 0) return

        val inputBuf = encoder.getInputBuffer(inputIdx) ?: return
        val bytesWritten = copyYuv420ToNv12(image, scratch)
        inputBuf.clear()
        val toWrite = minOf(bytesWritten, inputBuf.remaining())
        inputBuf.put(scratch, 0, toWrite)
        val ptsUs = image.imageInfo.timestamp / 1000L
        runCatching {
            encoder.queueInputBuffer(inputIdx, 0, toWrite, ptsUs, 0)
        }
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
        yuvScratch = null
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

    private fun copyYuv420ToNv12(image: ImageProxy, dst: ByteArray): Int {
        val w = image.width
        val h = image.height
        val yPlane = image.planes[0]
        val uPlane = image.planes[1]
        val vPlane = image.planes[2]

        var pos = 0
        val yBuf = yPlane.buffer
        val yRowStride = yPlane.rowStride
        val yPixelStride = yPlane.pixelStride
        for (row in 0 until h) {
            val rowStart = row * yRowStride
            if (yPixelStride == 1) {
                yBuf.position(rowStart)
                yBuf.get(dst, pos, w)
                pos += w
            } else {
                for (col in 0 until w) {
                    dst[pos++] = yBuf.get(rowStart + col * yPixelStride)
                }
            }
        }

        val uBuf = uPlane.buffer
        val vBuf = vPlane.buffer
        val uvRowStride = uPlane.rowStride
        val uvPixelStride = uPlane.pixelStride
        val halfH = h / 2
        val halfW = w / 2
        for (row in 0 until halfH) {
            val rowStart = row * uvRowStride
            for (col in 0 until halfW) {
                val idx = rowStart + col * uvPixelStride
                dst[pos++] = uBuf.get(idx)
                dst[pos++] = vBuf.get(idx)
            }
        }
        return pos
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

    companion object {
        private const val CAST_GOP_SECONDS = 2
    }
}
