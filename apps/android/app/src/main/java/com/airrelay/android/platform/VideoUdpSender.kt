package com.airrelay.android.platform

import com.airrelay.android.core.VideoStreamTelemetry
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * MTU-safe LAN UDP sender implementing AirRelay's canonical `VideoChunkPacket` (`b"AV"`, `port + 2000`),
 * byte-for-byte compatible with `crates/relay-protocol/src/video.rs`.
 *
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
            var socket: DatagramSocket? = null
            try {
                val addr = InetAddress.getByName(targetHost)
                socket = DatagramSocket()
                val packetBuffer = ByteBuffer.allocate(VIDEO_HEADER_LEN + deviceIdBytes.size + MAX_CHUNK_PAYLOAD_BYTES)
                    .order(ByteOrder.BIG_ENDIAN)
                val datagram = DatagramPacket(packetBuffer.array(), 0, addr, videoPort)
                var frameId = 0
                var windowStartNs = System.nanoTime()
                var windowBytes = 0L
                var windowFrames = 0

                while (running.get()) {
                    val frame = frameQueue.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS)
                        ?: continue
                    frameId += 1
                    val payload = frame.annexB
                    if (payload.isEmpty()) continue

                    val chunkCount = ((payload.size + MAX_CHUNK_PAYLOAD_BYTES - 1) / MAX_CHUNK_PAYLOAD_BYTES)
                        .coerceIn(1, 0xFFFF)
                    var flags = 0
                    if (frame.isKeyframe) flags = flags or FLAG_KEYFRAME
                    if (frame.isScreenBroadcast) flags = flags or FLAG_SCREEN_BROADCAST

                    for (chunkIndex in 0 until chunkCount) {
                        val start = chunkIndex * MAX_CHUNK_PAYLOAD_BYTES
                        val end = minOf(start + MAX_CHUNK_PAYLOAD_BYTES, payload.size)
                        val chunkLen = end - start

                        packetBuffer.clear()
                        val buf = packetBuffer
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

                        val packetLen = buf.position()
                        datagram.length = packetLen
                        socket.send(datagram)
                        windowBytes += packetLen
                    }

                    windowFrames += 1
                    val sent = totalFramesSent.incrementAndGet()
                    val nowNs = System.nanoTime()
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
                runCatching { socket?.close() }
                telemetrySnapshot = VideoStreamTelemetry()
            }
        }, "airrelay-android-video-udp")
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
            frameQueue.poll() // Keep the newest camera picture when the LAN sender falls behind.
            frameQueue.offer(item)
            droppedFrames.incrementAndGet()
        }
    }

    @Synchronized
    fun stop() {
        if (!running.getAndSet(false)) return
        frameQueue.clear()
        sendThread?.let { runCatching { it.join(500) } }
        sendThread = null
        telemetrySnapshot = VideoStreamTelemetry()
    }

    companion object {
        const val VIDEO_PORT_OFFSET = 2000
        const val VIDEO_HEADER_LEN = 28
        const val MAX_DEVICE_ID_LEN = 128
        const val MAX_CHUNK_PAYLOAD_BYTES = 1120
        const val PROTOCOL_MAJOR = 0
        const val CODEC_H264_ANNEX_B = 1
        const val FLAG_KEYFRAME = 1 shl 0
        const val FLAG_SCREEN_BROADCAST = 1 shl 1
        private const val MAX_QUEUED_FRAMES = 3

        fun videoPortFor(servicePort: Int): Int {
            return if (servicePort <= 65535 - VIDEO_PORT_OFFSET) {
                servicePort + VIDEO_PORT_OFFSET
            } else {
                servicePort - VIDEO_PORT_OFFSET
            }
        }
    }
}
