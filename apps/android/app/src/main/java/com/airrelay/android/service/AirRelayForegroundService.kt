package com.airrelay.android.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import com.airrelay.android.MainActivity
import com.airrelay.android.R
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow

/**
 * Android 10-15 compliant foreground service keeping LAN audio/video sessions alive when the app
 * is backgrounded or the screen is locked.
 *
 * Dynamically combines `foregroundServiceType` flags based only on capabilities currently active
 * and authorized, preventing Android 14+ `SecurityException`.
 */
class AirRelayForegroundService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_STOP_FROM_NOTIFICATION -> {
                _stopRequests.tryEmit(Unit)
                stopSelfSafely()
                return START_NOT_STICKY
            }
            ACTION_STOP_SERVICE -> {
                stopSelfSafely()
                return START_NOT_STICKY
            }
        }

        val statusText = intent?.getStringExtra(EXTRA_STATUS_TEXT) ?: "局域网串流运行中"
        val usePlayback = intent?.getBooleanExtra(EXTRA_TYPE_PLAYBACK, true) ?: true
        val useMicrophone = intent?.getBooleanExtra(EXTRA_TYPE_MICROPHONE, false) ?: false
        val useCamera = intent?.getBooleanExtra(EXTRA_TYPE_CAMERA, false) ?: false
        val acquireIntent = intent?.takeIf { it.action == ACTION_ACQUIRE_MEDIA_PROJECTION }
        val isAcquireProjection = acquireIntent != null
        val useMediaProjection =
            isAcquireProjection || (intent?.getBooleanExtra(EXTRA_TYPE_MEDIA_PROJECTION, false) ?: false)

        val serviceType = buildServiceTypeMask(
            usePlayback = usePlayback,
            useMicrophone = useMicrophone,
            useCamera = useCamera,
            useMediaProjection = useMediaProjection
        )

        val notification = buildNotification(statusText)
        val started = runCatching {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, serviceType)
        }
        if (started.isFailure) {
            if (isAcquireProjection) {
                val err = started.exceptionOrNull()
                _mediaProjectionResults.tryEmit(
                    MediaProjectionAcquireResult.Failure(
                        "启动系统内录前台服务失败：${err?.message ?: err?.javaClass?.simpleName ?: "未知错误"}"
                    )
                )
                stopSelfSafely()
                return START_NOT_STICKY
            }
            // Fallback to mediaPlayback if a newly requested hardware type lacks while-in-use permission.
            val fallbackType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            } else {
                0
            }
            runCatching {
                ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, fallbackType)
            }.onFailure {
                stopSelf()
            }
            return START_NOT_STICKY
        }

        if (acquireIntent != null) {
            val resultCode = acquireIntent.getIntExtra(EXTRA_RESULT_CODE, 0)
            val resultData = IntentCompat.getParcelableExtra(acquireIntent, EXTRA_RESULT_DATA, Intent::class.java)
            val startScreenVideo = acquireIntent.getBooleanExtra(EXTRA_START_SCREEN_VIDEO, false)
            if (resultData == null) {
                _mediaProjectionResults.tryEmit(
                    MediaProjectionAcquireResult.Failure("系统未返回有效授权凭据")
                )
            } else {
                val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as? MediaProjectionManager
                val acquired = runCatching { manager?.getMediaProjection(resultCode, resultData) }
                val projection = acquired.getOrNull()
                if (projection != null) {
                    _mediaProjectionResults.tryEmit(
                        MediaProjectionAcquireResult.Success(
                            projection = projection,
                            startScreenVideo = startScreenVideo
                        )
                    )
                } else {
                    val err = acquired.exceptionOrNull()
                    _mediaProjectionResults.tryEmit(
                        MediaProjectionAcquireResult.Failure(
                            "未能获取系统录屏/内录授权：${err?.message ?: "系统拒绝或凭据已失效"}"
                        )
                    )
                }
            }
        }

        return START_NOT_STICKY
    }

    private fun stopSelfSafely() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun buildServiceTypeMask(
        usePlayback: Boolean,
        useMicrophone: Boolean,
        useCamera: Boolean,
        useMediaProjection: Boolean
    ): Int {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return 0
        var mask = 0
        if (usePlayback) {
            mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        }
        if (useMediaProjection) {
            mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (useMicrophone) {
                mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            }
            if (useCamera) {
                mask = mask or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            }
        }
        return if (mask == 0) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else mask
    }

    private fun ensureNotificationChannel() {
        val manager = getSystemService(NotificationManager::class.java) ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.notification_channel_stream),
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = getString(R.string.notification_channel_stream_desc)
            setShowBadge(false)
        }
        manager.createNotificationChannel(channel)
    }

    private fun buildNotification(statusText: String): Notification {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val openPending = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val stopIntent = Intent(this, AirRelayForegroundService::class.java).apply {
            action = ACTION_STOP_FROM_NOTIFICATION
        }
        val stopPending = PendingIntent.getService(
            this,
            1,
            stopIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_ph_broadcast)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(statusText)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setContentIntent(openPending)
            .addAction(0, getString(R.string.notification_stop_action), stopPending)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "airrelay_stream_channel"
        private const val NOTIFICATION_ID = 4102

        private const val ACTION_UPDATE = "com.airrelay.android.service.UPDATE"
        private const val ACTION_ACQUIRE_MEDIA_PROJECTION = "com.airrelay.android.service.ACQUIRE_MEDIA_PROJECTION"
        private const val ACTION_STOP_SERVICE = "com.airrelay.android.service.STOP"
        private const val ACTION_STOP_FROM_NOTIFICATION = "com.airrelay.android.service.STOP_FROM_NOTIFICATION"

        private const val EXTRA_STATUS_TEXT = "status_text"
        private const val EXTRA_TYPE_PLAYBACK = "type_playback"
        private const val EXTRA_TYPE_MICROPHONE = "type_microphone"
        private const val EXTRA_TYPE_CAMERA = "type_camera"
        private const val EXTRA_TYPE_MEDIA_PROJECTION = "type_media_projection"
        private const val EXTRA_RESULT_CODE = "result_code"
        private const val EXTRA_RESULT_DATA = "result_data"
        private const val EXTRA_START_SCREEN_VIDEO = "start_screen_video"

        private val _stopRequests = MutableSharedFlow<Unit>(extraBufferCapacity = 4)
        val stopRequests: SharedFlow<Unit> = _stopRequests.asSharedFlow()

        private val _mediaProjectionResults =
            MutableSharedFlow<MediaProjectionAcquireResult>(extraBufferCapacity = 4)
        val mediaProjectionResults: SharedFlow<MediaProjectionAcquireResult> =
            _mediaProjectionResults.asSharedFlow()

        /**
         * Android 14+ compliant entry point: starts this service in the foreground with
         * `FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION` and only invokes `getMediaProjection()`
         * after `startForeground()` has synchronously completed inside `onStartCommand`.
         */
        fun acquireMediaProjection(
            context: Context,
            statusText: String,
            usePlayback: Boolean,
            useMicrophone: Boolean,
            useCamera: Boolean,
            resultCode: Int,
            data: Intent,
            startScreenVideo: Boolean
        ) {
            val intent = Intent(context, AirRelayForegroundService::class.java).apply {
                action = ACTION_ACQUIRE_MEDIA_PROJECTION
                putExtra(EXTRA_STATUS_TEXT, statusText)
                putExtra(EXTRA_TYPE_PLAYBACK, usePlayback)
                putExtra(EXTRA_TYPE_MICROPHONE, useMicrophone)
                putExtra(EXTRA_TYPE_CAMERA, useCamera)
                putExtra(EXTRA_TYPE_MEDIA_PROJECTION, true)
                putExtra(EXTRA_RESULT_CODE, resultCode)
                putExtra(EXTRA_RESULT_DATA, data)
                putExtra(EXTRA_START_SCREEN_VIDEO, startScreenVideo)
            }
            ContextCompat.startForegroundService(context, intent)
        }

        fun startOrUpdate(
            context: Context,
            statusText: String,
            usePlayback: Boolean,
            useMicrophone: Boolean,
            useCamera: Boolean,
            useMediaProjection: Boolean
        ) {
            val intent = Intent(context, AirRelayForegroundService::class.java).apply {
                action = ACTION_UPDATE
                putExtra(EXTRA_STATUS_TEXT, statusText)
                putExtra(EXTRA_TYPE_PLAYBACK, usePlayback)
                putExtra(EXTRA_TYPE_MICROPHONE, useMicrophone)
                putExtra(EXTRA_TYPE_CAMERA, useCamera)
                putExtra(EXTRA_TYPE_MEDIA_PROJECTION, useMediaProjection)
            }
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            val intent = Intent(context, AirRelayForegroundService::class.java).apply {
                action = ACTION_STOP_SERVICE
            }
            runCatching { context.startService(intent) }
        }
    }
}

sealed class MediaProjectionAcquireResult {
    data class Success(
        val projection: MediaProjection,
        val startScreenVideo: Boolean
    ) : MediaProjectionAcquireResult()

    data class Failure(val reason: String) : MediaProjectionAcquireResult()
}
