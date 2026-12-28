package com.airrelay.android.platform

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper

/**
 * Monitors Android AudioFocus transitions (phone calls, VoIP/WeChat voice calls, exclusive voice apps)
 * so AirRelay automatically pauses streaming during interruptions and resumes cleanly afterward.
 */
class AudioInterruptionMonitor(
    context: Context,
    private val onInterruptionBegan: () -> Unit,
    private val onInterruptionEnded: () -> Unit
) {
    private val audioManager = context.applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private var focusRequest: AudioFocusRequest? = null
    private var hasRequestedFocus = false

    private val focusListener = AudioManager.OnAudioFocusChangeListener { focusChange ->
        when (focusChange) {
            AudioManager.AUDIOFOCUS_LOSS,
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT,
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                onInterruptionBegan()
            }
            AudioManager.AUDIOFOCUS_GAIN -> {
                onInterruptionEnded()
            }
        }
    }

    @Synchronized
    fun acquire() {
        if (hasRequestedFocus) return
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
            .build()
        val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attrs)
            .setAcceptsDelayedFocusGain(true)
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener(focusListener, mainHandler)
            .build()
        focusRequest = request
        val result = audioManager.requestAudioFocus(request)
        hasRequestedFocus = true
        if (result == AudioManager.AUDIOFOCUS_REQUEST_DELAYED) {
            onInterruptionBegan()
        }
    }

    @Synchronized
    fun release() {
        if (!hasRequestedFocus) return
        focusRequest?.let { req ->
            runCatching { audioManager.abandonAudioFocusRequest(req) }
        }
        focusRequest = null
        hasRequestedFocus = false
    }
}
