package com.feathercam

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics as Characteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest as Request
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.MediaCodec
import android.os.Build
import android.os.Handler
import android.util.Range
import android.util.Size
import android.view.Surface
import kotlin.math.abs
import kotlin.math.roundToInt

internal class CameraController(context: Context, private val handler: Handler) {
    private val manager = context.getSystemService(CameraManager::class.java)
    private var stream: Capture? = null
    private var preview: SurfaceTexture? = null
    private var previewSurface: Surface? = null
    private var device: CameraDevice? = null
    private var closing: CameraDevice? = null
    private var opening = false
    private var openRequest = 0
    private var session: CameraCaptureSession? = null
    private var controls = CameraControls()
    private var revision = 0
    private var finished: (() -> Unit)? = null

    data class Lens(
        val capability: CameraCapability,
        val deviceId: String,
        val physicalId: String?,
        val characteristics: Characteristics,
    ) {
        val orientation = characteristics.get(Characteristics.SENSOR_ORIENTATION) ?: 0
    }

    data class Mode(val format: StreamFormat, val fpsRange: Range<Int>)

    private data class Capture(
        val lens: Lens,
        val mode: Mode,
        val encoderSurface: Surface,
        val onReady: (Size?) -> Unit,
        val onFailure: (Exception) -> Unit,
    )

    fun enumerate(): List<Lens> {
        val ids = manager.cameraIdList
        val raw = ids.map { id -> Triple(id, null as String?, manager.getCameraCharacteristics(id)) }
            .toMutableList()
        if (Build.VERSION.SDK_INT >= 29) {
            val known = ids.toMutableSet()
            for ((logicalId, _, device) in raw.toList()) {
                for (physicalId in device.physicalCameraIds.sorted()) {
                    if (!known.add(physicalId)) continue
                    val physical = runCatching { manager.getCameraCharacteristics(physicalId) }.getOrNull() ?: continue
                    raw.add(Triple(logicalId, physicalId, physical))
                }
            }
        }
        val backCameras = raw.filter { it.third.get(Characteristics.LENS_FACING) == Characteristics.LENS_FACING_BACK }
        val mainBack = backCameras.firstOrNull {
            Build.VERSION.SDK_INT >= 28 && it.third.physicalCameraIds.isNotEmpty()
        } ?: backCameras.minByOrNull { abs(relativeFocalLength(it.third) - 0.68f) }
        val primaryBack = mainBack?.third?.let(::relativeFocalLength) ?: 0f
        return raw.map { (id, physical, metadata) ->
            val facing = when (metadata.get(Characteristics.LENS_FACING)) {
                Characteristics.LENS_FACING_FRONT -> "front"
                Characteristics.LENS_FACING_BACK -> "back"
                else -> "external"
            }
            val focal = relativeFocalLength(metadata)
            val label = when {
                facing == "front" -> "Front"
                facing == "external" -> "External"
                focal > 0f && focal < primaryBack * 0.85f -> "Ultrawide"
                primaryBack > 0f && focal > primaryBack * 1.2f -> "Telephoto"
                else -> "Back Wide"
            }
            val zoom = if (Build.VERSION.SDK_INT >= 30 && physical == null) {
                metadata.get(Characteristics.CONTROL_ZOOM_RATIO_RANGE)?.upper
            } else null
            val requestMetadata = if (physical == null) metadata else manager.getCameraCharacteristics(id)
            val lens = Lens(CameraCapability(
                physical ?: id, facing, label,
                zoom ?: metadata.get(Characteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f,
                metadata.get(Characteristics.FLASH_INFO_AVAILABLE) == true,
                requestMetadata.get(Characteristics.CONTROL_AF_AVAILABLE_MODES)
                    ?.contains(Request.CONTROL_AF_MODE_AUTO) == true,
                requestMetadata.get(Characteristics.CONTROL_AE_LOCK_AVAILABLE) == true,
                requestMetadata.get(Characteristics.CONTROL_AE_COMPENSATION_RANGE),
            ), id, physical, metadata)
            val formats = listOf(1920 to 1080, 1280 to 720, 1080 to 1920, 720 to 1280).flatMap { (width, height) ->
                listOf(30, 60).mapNotNull { fps ->
                    val requested = StreamFormat(width, height, fps, 6000)
                    runCatching { mode(lens, requested).format }.getOrNull()?.takeIf { it.fps == fps }
                }
            }
            lens.copy(capability = lens.capability.copy(supportedFormats = formats))
        }
    }

    private fun relativeFocalLength(metadata: Characteristics): Float {
        val focal = metadata.get(Characteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull() ?: return 0f
        val sensorWidth = metadata.get(Characteristics.SENSOR_INFO_PHYSICAL_SIZE)?.width ?: return focal
        return if (sensorWidth > 0f) focal / sensorWidth else focal
    }

    fun mode(lens: Lens, requested: StreamFormat): Mode {
        val map = checkNotNull(lens.characteristics.get(Characteristics.SCALER_STREAM_CONFIGURATION_MAP)) {
            "Camera has no supported video outputs"
        }
        val size = Size(requested.width, requested.height)
        require(map.getOutputSizes(MediaCodec::class.java)?.contains(size) == true) {
            "${lens.capability.label} does not support ${size.width}×${size.height}"
        }
        val frameDuration = map.getOutputMinFrameDuration(MediaCodec::class.java, size)
        val maxFps = if (frameDuration > 0) (1e9 / frameDuration).roundToInt() else requested.fps
        val desired = minOf(requested.fps, maxFps.coerceAtLeast(1))
        val ranges = lens.characteristics.get(Characteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES).orEmpty()
        val usable = ranges.filter { it.lower <= maxFps }.ifEmpty { ranges.toList() }
        val range = usable.filter { it.lower == it.upper }.minWithOrNull(
            compareBy<Range<Int>> { abs(it.upper - desired) }.thenBy { it.upper },
        ) ?: usable.minWithOrNull(
            compareBy<Range<Int>> { abs(it.clamp(desired) - desired) }.thenBy { it.upper - it.lower },
        ) ?: Range(desired, desired)
        return Mode(requested.copy(fps = range.clamp(desired).coerceIn(1, 60)), range)
    }

    fun configure(
        lens: Lens,
        mode: Mode,
        encoderSurface: Surface,
        controls: CameraControls,
        onReady: (Size?) -> Unit,
        onFailure: (Exception) -> Unit,
    ) {
        this.controls = controls
        stream = Capture(lens, mode, encoderSurface, onReady, onFailure)
        reconcile()
    }

    fun setPreview(texture: SurfaceTexture?) {
        if (preview === texture) return
        preview = texture
        if (stream != null && device != null && closing == null) reconcile()
    }

    fun clearStream() {
        stream = null
        closeSession()
    }

    fun close(onClosed: () -> Unit) {
        finished = onClosed
        clearStream()
        closeDevice()
        finishWhenClosed()
    }

    private fun finishWhenClosed() {
        if (opening || device != null || closing != null) return
        val onClosed = finished
        finished = null
        onClosed?.invoke()
    }

    private fun closeDevice() {
        val current = device ?: return
        device = null
        closing = current
        current.close()
    }

    private fun closeSession() {
        revision++
        session?.close()
        session = null
        previewSurface?.release()
        previewSurface = null
    }

    private fun reconcile() {
        val capture = stream ?: return
        if (opening || closing != null) return
        closeSession()
        val current = device
        when {
            current == null -> open(capture)
            current.id != capture.lens.deviceId -> closeDevice()
            else -> createSession(current, capture, withPreview = true)
        }
    }

    @SuppressLint("MissingPermission")
    private fun open(capture: Capture) {
        val request = ++openRequest
        opening = true
        try {
            manager.openCamera(capture.lens.deviceId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    if (request != openRequest) {
                        camera.close()
                        return
                    }
                    opening = false
                    device = camera
                    if (stream == null) closeDevice() else reconcile()
                }

                override fun onDisconnected(camera: CameraDevice) {
                    if (request == openRequest) deviceFailed(camera, "Camera disconnected")
                }

                override fun onError(camera: CameraDevice, error: Int) {
                    if (request == openRequest) deviceFailed(camera, "Camera unavailable (error $error)")
                }

                override fun onClosed(camera: CameraDevice) {
                    if (closing !== camera) return
                    closing = null
                    if (stream != null) reconcile() else finishWhenClosed()
                }
            }, handler)
        } catch (error: Exception) {
            opening = false
            fail(capture, error)
            finishWhenClosed()
        }
    }

    private fun deviceFailed(camera: CameraDevice, message: String) {
        if (!opening && device !== camera) return
        opening = false
        if (device === camera) device = null
        closing = camera
        camera.close()
        stream?.let { if (it.lens.deviceId == camera.id) fail(it, IllegalStateException(message)) }
    }

    @Suppress("DEPRECATION")
    private fun createSession(camera: CameraDevice, capture: Capture, withPreview: Boolean) {
        val token = revision
        val texture = preview.takeIf { withPreview }
        val size = texture?.let { previewSize(capture) }
        val surfaces = mutableListOf(capture.encoderSurface)
        try {
            if (texture != null && size != null) {
                texture.setDefaultBufferSize(size.width, size.height)
                previewSurface = Surface(texture).also { surfaces.add(it) }
            }
            val callback = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(configured: CameraCaptureSession) {
                    if (token != revision) {
                        configured.close()
                        return
                    }
                    session = configured
                    try {
                        submit(camera, configured, capture, controls, updateAf = controls.afLock == true)
                        capture.onReady(size)
                    } catch (error: Exception) {
                        retrySession(camera, capture, texture != null, error)
                    }
                }

                override fun onConfigureFailed(failed: CameraCaptureSession) {
                    failed.close()
                    if (token != revision) return
                    retrySession(camera, capture, texture != null, IllegalStateException("Camera outputs are unavailable"))
                }
            }
            val physicalId = capture.lens.physicalId
            if (Build.VERSION.SDK_INT >= 28 && physicalId != null) {
                val outputs = surfaces.map { OutputConfiguration(it).apply { setPhysicalCameraId(physicalId) } }
                camera.createCaptureSession(SessionConfiguration(
                    SessionConfiguration.SESSION_REGULAR, outputs, { handler.post(it) }, callback,
                ))
            } else {
                camera.createCaptureSession(surfaces, callback, handler)
            }
        } catch (error: Exception) {
            retrySession(camera, capture, texture != null, error)
        }
    }

    private fun retrySession(camera: CameraDevice, capture: Capture, hadPreview: Boolean, error: Exception) {
        if (hadPreview) {
            Diagnostics.record("Camera preview unavailable. Retrying the encoder surface alone.", error)
            closeSession()
            createSession(camera, capture, withPreview = false)
        } else {
            fail(capture, error)
        }
    }

    private fun fail(capture: Capture, error: Exception) {
        if (stream !== capture) return
        clearStream()
        capture.onFailure(error)
    }

    private fun previewSize(capture: Capture): Size? {
        val format = capture.mode.format
        return capture.lens.characteristics.get(Characteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?.getOutputSizes(SurfaceTexture::class.java)
            ?.filter { it.width <= 1920 && it.height <= 1080 }
            ?.minWithOrNull(compareBy<Size> {
                abs(it.width.toDouble() / it.height - format.width.toDouble() / format.height)
            }.thenBy { abs(it.width - minOf(format.width, 1280)) })
    }

    fun updateControls(changes: CameraControls) {
        val capture = checkNotNull(stream) { "Camera is not ready" }
        val current = checkNotNull(device) { "Camera is not ready" }
        val configured = checkNotNull(session) { "Camera is not ready" }
        val next = controls.with(changes)
        submit(current, configured, capture, next, updateAf = next.afLock != controls.afLock)
        controls = next
    }

    private fun submit(
        camera: CameraDevice,
        configured: CameraCaptureSession,
        capture: Capture,
        controls: CameraControls,
        updateAf: Boolean,
    ) {
        val lens = capture.lens
        val metadata = manager.getCameraCharacteristics(lens.deviceId)
        require(controls.torch != true || lens.capability.hasTorch) { "Torch is unavailable on this camera" }
        require(controls.aeLock != true || metadata.get(Characteristics.CONTROL_AE_LOCK_AVAILABLE) == true) {
            "Exposure lock is unavailable on this camera"
        }
        val builder = if (Build.VERSION.SDK_INT >= 28 && lens.physicalId != null) {
            camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD, setOf(lens.physicalId))
        } else {
            camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
        }
        val request = builder.apply {
            addTarget(capture.encoderSurface)
            previewSurface?.let(::addTarget)
            set(Request.CONTROL_AE_TARGET_FPS_RANGE, capture.mode.fpsRange)
            if (metadata.get(Characteristics.CONTROL_AE_LOCK_AVAILABLE) == true) {
                set(Request.CONTROL_AE_LOCK, controls.aeLock ?: false)
            }
            metadata.get(Characteristics.CONTROL_AE_COMPENSATION_RANGE)?.let { range ->
                set(Request.CONTROL_AE_EXPOSURE_COMPENSATION, range.clamp(controls.evComp ?: 0))
            }
            if (lens.capability.hasTorch) {
                set(Request.FLASH_MODE, if (controls.torch == true) Request.FLASH_MODE_TORCH else Request.FLASH_MODE_OFF)
            }
            applyZoom(this, lens, metadata, controls.zoom ?: 1f)
        }
        val modes = metadata.get(Characteristics.CONTROL_AF_AVAILABLE_MODES) ?: intArrayOf()
        val canLock = Request.CONTROL_AF_MODE_AUTO in modes
        if (canLock && updateAf) {
            request.set(Request.CONTROL_AF_MODE, Request.CONTROL_AF_MODE_AUTO)
            request.set(Request.CONTROL_AF_TRIGGER,
                if (controls.afLock == true) Request.CONTROL_AF_TRIGGER_START else Request.CONTROL_AF_TRIGGER_CANCEL)
            configured.capture(request.build(), null, handler)
        }
        if (controls.afLock == true && canLock) {
            request.set(Request.CONTROL_AF_MODE, Request.CONTROL_AF_MODE_AUTO)
        } else if (Request.CONTROL_AF_MODE_CONTINUOUS_VIDEO in modes) {
            request.set(Request.CONTROL_AF_MODE, Request.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
        }
        if (canLock) request.set(Request.CONTROL_AF_TRIGGER, Request.CONTROL_AF_TRIGGER_IDLE)
        configured.setRepeatingRequest(request.build(), null, handler)
    }

    private fun applyZoom(request: Request.Builder, lens: Lens, metadata: Characteristics, zoom: Float) {
        if (Build.VERSION.SDK_INT >= 30 && lens.physicalId == null) {
            metadata.get(Characteristics.CONTROL_ZOOM_RATIO_RANGE)?.let { range ->
                request.set(Request.CONTROL_ZOOM_RATIO, range.clamp(zoom))
                return
            }
        }
        val physicalId = lens.physicalId
        if (Build.VERSION.SDK_INT >= 28 && physicalId != null &&
            Request.SCALER_CROP_REGION in metadata.availablePhysicalCameraRequestKeys.orEmpty()
        ) {
            lens.characteristics.get(Characteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)?.let { bounds ->
                request.setPhysicalCameraKey(Request.SCALER_CROP_REGION,
                    crop(bounds, zoom.coerceIn(1f, lens.capability.maxZoom)), physicalId)
            }
        } else {
            val max = metadata.get(Characteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f
            metadata.get(Characteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)?.let { bounds ->
                request.set(Request.SCALER_CROP_REGION, crop(bounds, zoom.coerceIn(1f, max)))
            }
        }
    }

    private fun crop(bounds: Rect, zoom: Float): Rect {
        val dx = (bounds.width() - (bounds.width() / zoom).roundToInt().coerceAtLeast(1)) / 2
        val dy = (bounds.height() - (bounds.height() / zoom).roundToInt().coerceAtLeast(1)) / 2
        return Rect(bounds).apply { inset(dx, dy) }
    }
}
