package com.airrelay.android.platform

import android.annotation.SuppressLint
import android.content.Context
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.os.Handler
import android.os.HandlerThread
import android.util.Range
import android.view.Surface

/** Feeds the hardware encoder directly from Camera2 without copying camera frames through the UI. */
class CameraVideoCapture(private val context: Context) {
    private val lock = Any()
    private var worker: HandlerThread? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var active = false
    private var generation = 0L

    @SuppressLint("MissingPermission") // The coordinator checks CAMERA before calling start.
    fun start(
        frontCamera: Boolean,
        encoderSurface: Surface,
        fps: Int,
        onStarted: () -> Unit,
        onError: (String) -> Unit
    ) {
        stop()
        val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
        val cameraId = try {
            manager.cameraIdList.firstOrNull { id ->
                val facing = manager.getCameraCharacteristics(id)
                    .get(CameraCharacteristics.LENS_FACING)
                facing == if (frontCamera) CameraCharacteristics.LENS_FACING_FRONT
                else CameraCharacteristics.LENS_FACING_BACK
            } ?: throw IllegalStateException("没有可用的${if (frontCamera) "前置" else "后置"}摄像头")
        } catch (error: Exception) {
            onError(error.message ?: "无法枚举摄像头")
            return
        }

        val thread = HandlerThread("airrelay-camera-capture").also { it.start() }
        val handler = Handler(thread.looper)
        val runGeneration = synchronized(lock) {
            active = true
            worker = thread
            generation
        }
        try {
            manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    synchronized(lock) {
                        if (!active || generation != runGeneration) {
                            device.close()
                            return
                        }
                        camera = device
                    }
                    try {
                        @Suppress("DEPRECATION")
                        device.createCaptureSession(listOf(encoderSurface), object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(captureSession: CameraCaptureSession) {
                                synchronized(lock) {
                                    if (!active || generation != runGeneration) {
                                        captureSession.close()
                                        return
                                    }
                                    session = captureSession
                                }
                                try {
                                    val request = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                        addTarget(encoderSurface)
                                        set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
                                        selectFpsRange(manager, cameraId, fps)?.let {
                                            set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it)
                                        }
                                    }.build()
                                    captureSession.setRepeatingRequest(request, null, handler)
                                    if (synchronized(lock) { active && generation == runGeneration }) onStarted()
                                } catch (error: Exception) {
                                    fail(runGeneration, error.message ?: "启动摄像头采集失败", onError)
                                }
                            }

                            override fun onConfigureFailed(captureSession: CameraCaptureSession) {
                                captureSession.close()
                                fail(runGeneration, "摄像头不支持当前编码 Surface", onError)
                            }
                        }, handler)
                    } catch (error: Exception) {
                        fail(runGeneration, error.message ?: "创建摄像头会话失败", onError)
                    }
                }

                override fun onDisconnected(device: CameraDevice) {
                    device.close()
                    fail(runGeneration, "摄像头已断开", onError)
                }

                override fun onError(device: CameraDevice, error: Int) {
                    device.close()
                    fail(runGeneration, "摄像头启动失败（$error）", onError)
                }
            }, handler)
        } catch (error: Exception) {
            fail(runGeneration, error.message ?: "无法打开摄像头", onError)
        }
    }

    fun stop() {
        val thread: HandlerThread?
        synchronized(lock) {
            active = false
            generation += 1
            runCatching { session?.close() }
            session = null
            runCatching { camera?.close() }
            camera = null
            thread = worker
            worker = null
        }
        thread?.quitSafely()
    }

    private fun fail(runGeneration: Long, message: String, onError: (String) -> Unit) {
        val shouldReport = synchronized(lock) { active && generation == runGeneration }
        if (!shouldReport) return
        stop()
        onError(message)
    }

    private fun selectFpsRange(manager: CameraManager, cameraId: String, fps: Int): Range<Int>? {
        val ranges = manager.getCameraCharacteristics(cameraId)
            .get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
        return ranges.filter { it.lower <= fps && it.upper >= fps }
            .minWithOrNull(compareBy<Range<Int>> { it.upper - it.lower }.thenBy { it.upper })
    }
}
