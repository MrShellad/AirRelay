package com.airrelay.android.platform

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Process
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Low-latency `AudioTrack` output loop pulling 48 kHz interleaved stereo Float32 audio from
 * the lock-avoiding Rust `AudioReceiveSlot`. Zero heap allocation inside the playback loop.
 */
class AudioPlaybackService(
    private val pullAudioSamples: (FloatArray, Int) -> Int
) {
    private val running = AtomicBoolean(false)
    private var playbackThread: Thread? = null

    val isRunning: Boolean get() = running.get()

    @Synchronized
    fun start(): Result<Unit> {
        if (running.get()) return Result.success(Unit)

        val minBytes = AudioTrack.getMinBufferSize(
            SAMPLE_RATE_HZ,
            AudioFormat.CHANNEL_OUT_STEREO,
            AudioFormat.ENCODING_PCM_FLOAT
        )
        if (minBytes <= 0) {
            return Result.failure(IllegalStateException("设备不支持 48 kHz 立体声低延迟播放"))
        }

        val track = runCatching {
            AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build()
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
                        .setSampleRate(SAMPLE_RATE_HZ)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                        .build()
                )
                .setBufferSizeInBytes(maxOf(minBytes, 4096))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build()
        }.getOrElse { err ->
            return Result.failure(err)
        }

        if (track.state != AudioTrack.STATE_INITIALIZED) {
            track.release()
            return Result.failure(IllegalStateException("AudioTrack 初始化失败"))
        }

        running.set(true)
        val worker = Thread({
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val samplesPerChunk = 240 * 2 // 5 ms stereo
            val buffer = FloatArray(samplesPerChunk)
            try {
                track.play()
                while (running.get()) {
                    pullAudioSamples(buffer, samplesPerChunk)
                    track.write(buffer, 0, samplesPerChunk, AudioTrack.WRITE_BLOCKING)
                }
            } finally {
                runCatching { track.pause() }
                runCatching { track.flush() }
                runCatching { track.stop() }
                runCatching { track.release() }
            }
        }, "airrelay-android-audio-play")
        playbackThread = worker
        worker.start()
        return Result.success(Unit)
    }

    @Synchronized
    fun stop() {
        if (!running.getAndSet(false)) return
        playbackThread?.let { thread ->
            runCatching { thread.join(600) }
        }
        playbackThread = null
    }

    companion object {
        const val SAMPLE_RATE_HZ = 48_000
    }
}
