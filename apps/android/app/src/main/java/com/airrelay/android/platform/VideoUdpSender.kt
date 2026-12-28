package com.airrelay.android.platform

import com.airrelay.android.core.VideoStreamTelemetry
import java.io.BufferedOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Dual-path LAN video sender implementing AirRelay's canonical protocols:
 * 1. Reliable length-prefixed TCP (`b"AVS1"`, 32-byte header, `TCP_NODELAY`) when connected,
 *    eliminating Wi-Fi UDP chunk loss on 720p/1080p H.264 frames.
 * 2. Automatic fallback to MTU-safe UDP chunks (`b"AV"`, 28-byte header) if TCP is unavailable.
 *
 * Byte-for-byte compatible with `crates/relay-protocol/src/video.rs`.
 * Bounded queue drops expired non-keyframes on congestion so real-time latency never snowballs.
 */
class VideoUdpSender {
    private data class QueuedFrame(
        val annexB: ByteArray,
        val width: Int,
        val height: Int,
        val timestampUs: Long,
        val isKeyframe: Boolean,
        val isScreenBroadcast: Boolean
    )

    private val running = AtomicBoolean(false)
    private val frameQueue = ArrayBlockingQueue<QueuedFrame>(MAX_QUEUED_FRAMES)
    private var sendThread: Thread? = null

    @Volatile
    private var telemetrySnapshot = VideoStreamTelemetry()

    private val droppedFrames = AtomicLong(0)
    private val totalFramesSent = AtomicLong(0)

    fun telemetry(): VideoStreamTelemetry = telemetrySnapshot

    @Synchronized
    fun start(
        targetHost: String,
        servicePort: Int,
        localDeviceId: String,
        sourceLabel: String
    ) {
        stop()
        val videoPort = videoPortFor(servicePort)
        val deviceIdBytes = localDeviceId.toByteArray(Charsets.UTF_8).let {
            if (it.size > MAX_DEVICE_ID_LEN) it.copyOf(MAX_DEVICE_ID_LEN) else it
        }
        droppedFrames.set(0)
        totalFramesSent.set(0)
        frameQueue.clear()
        running.set(true)

        val endpoint = "$targetHost:$videoPort"
        telemetrySnapshot = VideoStreamTelemetry(
            active = true,
            sourceLabel = sourceLabel,
            targetEndpoint = endpoint
        )

        val worker = Thread({
            var udpSocket: DatagramSocket? = null
            var tcpSocket: Socket? = null
            var tcpOut: BufferedOutputStream? = null
            var lastTcpRetryNs = 0L

            try {
                val addr = InetAddress.getByName(targetHost)
                udpSocket = DatagramSocket()

                fun tryConnectTcp(nowNs: Long) {
                    if (tcpOut != null) return
                    if (nowNs - lastTcpRetryNs < TCP_RETRY_INTERVAL_NS) return
                    lastTcpRetryNs = nowNs
                    runCatching {
                        val s = Socket()
                        s.tcpNoDelay = true
                        s.sendBufferSize = 1024 * 1024
                        s.connect(InetSocketAddress(addr, videoPort), 800)
                        tcpSocket = s
                        tcpOut = BufferedOutputStream(s.getOutputStream(), 128 * 1024)
                    }.onFailure {
                        runCatching { tcpSocket?.close() }
                        tcpSocket = null
                        tcpOut = null
                    }
                }

                tryConnectTcp(System.nanoTime())

                var frameId = 0
                var windowStartNs = System.nanoTime()
                var windowBytes = 0L
                var windowFrames = 0

                while (running.get()) {
                    val frame = frameQueue.poll(100, TimeUnit.MILLISECONDS) ?: continue
                    frameId += 1
                    val payload = frame.annexB
                    if (payload.isEmpty()) continue

                    var flags = 0
                    if (frame.isKeyframe) flags = flags or FLAG_KEYFRAME
                    if (frame.isScreenBroadcast) flags = flags or FLAG_SCREEN_BROADCAST

                    val nowNs = System.nanoTime()
                    tryConnectTcp(nowNs)

                    var sentViaTcp = false
                    val out = tcpOut
                    if (out != null) {
                        val header = ByteBuffer.allocate(VIDEO_STREAM_HEADER_LEN).order(ByteOrder.BIG_ENDIAN)
                        header.put('A'.code.toByte())
                        header.put('V'.code.toByte())
                        header.put('S'.code.toByte())
                        header.put('1'.code.toByte())
                        header.putShort(PROTOCOL_MAJOR.toShort())
                        header.putInt(frameId)
                        header.putLong(frame.timestampUs)
                        header.putShort(frame.width.toShort())
                        header.putShort(frame.height.toShort())
                        header.put(CODEC_H264_ANNEX_B.toByte())
                        header.put(flags.toByte())
                        header.putShort(deviceIdBytes.size.toShort())
                        header.putShort(0.toShort())
                        header.putInt(payload.size)

                        val ok = runCatching {
                            out.write(header.array())
                            out.write(deviceIdBytes)
                            out.write(payload)
                            out.flush()
                        }.isSuccess
                        if (ok) {
                            sentViaTcp = true
                            windowBytes += VIDEO_STREAM_HEADER_LEN + deviceIdBytes.size + payload.size
                        } else {
                            runCatching { tcpSocket?.close() }
                            tcpSocket = null
                            tcpOut = null
                        }
                    }

                    if (!sentViaTcp) {
                        val chunkCount = ((payload.size + MAX_CHUNK_PAYLOAD_BYTES - 1) / MAX_CHUNK_PAYLOAD_BYTES)
                            .coerceIn(1, 0xFFFF)
                        for (chunkIndex in 0 until chunkCount) {
                            val start = chunkIndex * MAX_CHUNK_PAYLOAD_BYTES
                            val end = minOf(start + MAX_CHUNK_PAYLOAD_BYTES, payload.size)
                            val chunkLen = end - start

                            val packetLen = VIDEO_HEADER_LEN + deviceIdBytes.size + chunkLen
                            val buf = ByteBuffer.allocate(packetLen).order(ByteOrder.BIG_ENDIAN)
                            buf.put('A'.code.toByte())
                            buf.put('V'.code.toByte())
                            buf.putShort(PROTOCOL_MAJOR.toShort())
                            buf.putInt(frameId)
                            buf.putShort(chunkIndex.toShort())
                            buf.putShort(chunkCount.toShort())
                            buf.putLong(frame.timestampUs)
                            buf.putShort(frame.width.toShort())
                            buf.putShort(frame.height.toShort())
                            buf.put(CODEC_H264_ANNEX_B.toByte())
                            buf.put(flags.toByte())
                            buf.put(deviceIdBytes.size.toByte())
                            buf.put(0.toByte())
                            buf.put(deviceIdBytes)
                            buf.put(payload, start, chunkLen)

                            val bytes = buf.array()
                            udpSocket.send(DatagramPacket(bytes, bytes.size, addr, videoPort))
                            windowBytes += bytes.size
                        }
                    }

                    windowFrames += 1
                    val sent = totalFramesSent.incrementAndGet()
                    val elapsedNs = nowNs - windowStartNs
                    if (elapsedNs >= 1_000_000_000L) {
                        val seconds = elapsedNs / 1_000_000_000.0
                        val fps = (windowFrames / seconds).toInt()
                        val bps = ((windowBytes * 8) / seconds).toLong()
                        telemetrySnapshot = VideoStreamTelemetry(
                            active = true,
                            sourceLabel = sourceLabel,
                            width = frame.width,
                            height = frame.height,
                            fps = fps,
                            bitrateBps = bps,
                            framesSent = sent,
                            droppedFrames = droppedFrames.get(),
                            targetEndpoint = endpoint
                        )
                        windowStartNs = nowNs
                        windowBytes = 0L
                        windowFrames = 0
                    }
                }
            } catch (_: Exception) {
                // Socket closed or host unreachable; coordinator updates status cleanly.
            } finally {
                runCatching { tcpSocket?.close() }
                runCatching { udpSocket?.close() }
                telemetrySnapshot = VideoStreamTelemetry()
            }
        }, "airrelay-android-video-tx")
        sendThread = worker
        worker.start()
    }

    fun enqueueFrame(
        annexB: ByteArray,
        width: Int,
        height: Int,
        timestampUs: Long,
        isKeyframe: Boolean,
        isScreenBroadcast: Boolean
    ) {
        if (!running.get()) return
        val item = QueuedFrame(annexB, width, height, timestampUs, isKeyframe, isScreenBroadcast)
        if (!frameQueue.offer(item)) {
            if (isKeyframe) {
                frameQueue.poll()
                frameQueue.offer(item)
            }
            droppedFrames.incrementAndGet()
        }
    }

    @Synchronized
    fun stop() {
        if (!running.getAndSet(false)) return
        frameQueue.clear()
        sendThread?.let { runCatching { it.join(600) } }
        sendThread = null
        telemetrySnapshot = VideoStreamTelemetry()
    }

    companion object {
        const val VIDEO_PORT_OFFSET = 2000
        const val VIDEO_HEADER_LEN = 28
        const val VIDEO_STREAM_HEADER_LEN = 32
        const val MAX_DEVICE_ID_LEN = 128
        const val MAX_CHUNK_PAYLOAD_BYTES = 1120
        const val PROTOCOL_MAJOR = 0
        const val CODEC_H264_ANNEX_B = 1
        const val FLAG_KEYFRAME = 1 shl 0
        const val FLAG_SCREEN_BROADCAST = 1 shl 1
        private const val MAX_QUEUED_FRAMES = 8
        private const val TCP_RETRY_INTERVAL_NS = 2_000_000_000L

        fun videoPortFor(servicePort: Int): Int {
            return if (servicePort <= 65535 - VIDEO_PORT_OFFSET) {
                servicePort + VIDEO_PORT_OFFSET
            } else {
                servicePort - VIDEO_PORT_OFFSET
            }
        }
    }
}
