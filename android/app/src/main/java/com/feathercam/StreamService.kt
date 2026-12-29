package com.feathercam

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.SurfaceTexture
import android.os.BatteryManager
import android.os.Binder
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import android.util.Size

class StreamService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val thread = HandlerThread("FeatherCam capture")
    private lateinit var worker: Handler
    private lateinit var camera: CameraController
    private lateinit var encoder: VideoEncoder
    private lateinit var battery: BatteryManager
    private var server: StreamServer? = null
    private var discovery: DiscoveryManager? = null
    private var texture: SurfaceTexture? = null
    private var startingDisplayDegrees = 0
    private var running = false
    private var blackout = false
    private var changing = false
    private var lenses = emptyList<CameraController.Lens>()
    private var active: Setup? = null
    private var controls = CameraControls()
    private var codecConfig: Protocol.Frame? = null
    private var streamGeneration = 0
    private var lastSync = 0L
    private var lastEncoderRecovery: Long? = null
    private var encoderFailure: ((Exception) -> Unit)? = null
    private var microphone: MicrophoneCapture? = null
    private var previewSize: Size? = null
    private var errorMessage: String? = null
    @Volatile private var startToken = 0
    @Volatile private var snapshot = State()
    @Volatile private var info: StreamInfo? = null
    @Volatile private var wakeLock: PowerManager.WakeLock? = null

    internal data class State(
        val running: Boolean = false,
        val connected: Boolean = false,
        val blackout: Boolean = false,
        val changing: Boolean = false,
        val lensLabel: String? = null,
        val canFlip: Boolean = false,
        val frontFacing: Boolean = false,
        val sensorOrientation: Int = 0,
        val previewSize: Size? = null,
        val error: String? = null,
        val format: StreamFormat? = null,
        val availableLenses: List<CameraCapability> = emptyList(),
        val activeCameraId: String? = null,
        val controls: CameraControls = CameraControls(),
        val encoderBackend: String? = null,
    ) {
        val status: String get() = when {
            !running -> "Stopped"
            connected -> "Connected"
            else -> "Waiting"
        }
    }

    private data class StreamInfo(
        val cameras: List<CameraCapability>,
        val cameraId: String,
        val format: StreamFormat,
        val rotation: Int,
    )

    private data class Setup(
        val lens: CameraController.Lens,
        val requested: StreamFormat,
        val mode: CameraController.Mode,
    )

    internal inner class LocalBinder : Binder() {
        val state: State get() = snapshot

        fun attachPreview(surface: SurfaceTexture) {
            worker.post {
                texture = surface
                if (!blackout) camera.setPreview(surface)
            }
        }

        fun detachPreview(surface: SurfaceTexture, release: Boolean = false) {
            if (!worker.post {
                if (texture === surface) {
                    texture = null
                    camera.setPreview(null)
                }
                if (release) surface.release()
            } && release) surface.release()
        }

        fun toggleBlackout() {
            worker.post { setBlackout(!blackout) }
        }

        fun selectLens(id: String) {
            worker.post {
                val current = active ?: return@post
                val lens = lenses.firstOrNull { it.capability.id == id } ?: return@post
                if (lens != current.lens) executeLocally { change(lens, current.requested, ::localResult) }
            }
        }

        fun setControls(changes: CameraControls) {
            worker.post {
                executeLocally {
                    applyControls(changes)
                    localResult(true, "")
                }
            }
        }

        fun flipCamera() {
            worker.post {
                val current = active ?: return@post
                val target = if (current.lens.capability.facing == "front") "back" else "front"
                val lens = lenses.firstOrNull { it.capability.facing == target && it.capability.label == "Back Wide" }
                    ?: lenses.firstOrNull { it.capability.facing == target } ?: return@post
                executeLocally { change(lens, current.requested, ::localResult) }
            }
        }
    }

    private val binder = LocalBinder()

    override fun onCreate() {
        super.onCreate()
        thread.start()
        worker = Handler(thread.looper)
        battery = getSystemService(BatteryManager::class.java)
        camera = CameraController(this, worker)
        encoder = VideoEncoder(
            worker,
            onFrame = { frame ->
                if (frame.type == Protocol.CONFIG) codecConfig = frame
                if (server?.publish(frame) == true) requestSync()
            },
            onFrameDropped = {
                server?.resendConfig()
                requestSync()
            },
            onError = { error -> encoderFailure?.invoke(error) },
        )
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "Camera stream", NotificationManager.IMPORTANCE_LOW),
        )
    }

    override fun onBind(intent: Intent?): IBinder = binder

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startToken = startId
        if (intent?.action == ACTION_START) {
            try {
                val notice = notification(if (snapshot.connected) "Connected" else "Waiting")
                if (Build.VERSION.SDK_INT >= 30) {
                    val microphoneType =
                        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
                        } else {
                            0
                        }
                    startForeground(
                        NOTIFICATION_ID,
                        notice,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA or microphoneType,
                    )
                } else {
                    startForeground(NOTIFICATION_ID, notice)
                }
                val degrees = intent.getIntExtra(EXTRA_DISPLAY_ROTATION, 0)
                worker.post {
                    if (!running && !changing) startingDisplayDegrees = degrees
                    startStream()
                }
            } catch (error: RuntimeException) {
                val message = if (error is SecurityException) "Camera permission is required" else "Could not start the camera service"
                worker.post { failStream(message, error) }
            }
        } else {
            worker.post { stopStream(startId) }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        if (!worker.post {
            worker.postDelayed({ thread.quitSafely() }, CAMERA_TIMEOUT_MS)
            stopStream(startToken, dismiss = false, onCameraClosed = { thread.quitSafely() })
        }) releaseWakeLock()
        super.onDestroy()
    }

    private fun startStream() {
        if (running) return
        running = true
        changing = true
        errorMessage = null
        publishState()
        try {
            acquireWakeLock()
            Diagnostics.record("Camera start requested")
            camera.setPreview(texture)
            lenses = camera.enumerate()
            val lens = lenses.firstOrNull { it.capability.label == "Back Wide" } ?: lenses.firstOrNull()
            checkNotNull(lens) { "No camera is available" }
            startWith(lens, listOf(
                StreamFormat(1920, 1080, 30, 6000),
                StreamFormat(1280, 720, 30, 3500),
                StreamFormat(640, 480, 30, 2000),
            ))
        } catch (error: Exception) {
            failStream("Could not start camera", error)
        }
    }

    private fun startWith(lens: CameraController.Lens, formats: List<StreamFormat>, previous: Exception? = null) {
        val format = formats.firstOrNull()
        if (format == null) {
            failStream("Could not start camera", previous ?: IllegalStateException("No supported format"))
            return
        }
        val setup = try {
            Setup(lens, format, camera.mode(lens, format))
        } catch (error: Exception) {
            Diagnostics.record("Camera format unavailable (${format.width}x${format.height} at ${format.fps} fps)", error)
            startWith(lens, formats.drop(1), error)
            return
        }
        configure(setup, CameraControls(), onSuccess = { startNetwork() }, onFailure = { error ->
            Diagnostics.record("Could not start the selected camera format", error)
            startWith(lens, formats.drop(1), error)
        })
    }

    private fun startNetwork() {
        lateinit var listener: StreamServer
        listener = StreamServer(
            capabilities = ::capabilities,
            onConnectionChanged = {
                worker.post {
                    if (server !== listener) return@post
                    if (listener.connected) requestSync() else stopMicrophone(notify = false)
                    publishState()
                }
            },
            onCommand = { client, command ->
                worker.post {
                    try {
                        if (server?.isCurrent(client) == true) handle(client, command)
                    } finally {
                        client.pendingCommands.release()
                    }
                }
            },
            onError = { error -> worker.post { if (server === listener) failStream("TCP listener stopped", error) } },
        )
        try {
            codecConfig?.let(listener::publish)
            listener.start()
            server = listener
            Diagnostics.record("Listening on TCP port ${Protocol.PORT}")
        } catch (error: Exception) {
            listener.close()
            failStream("Could not listen on port ${Protocol.PORT}", error)
            return
        }
        try {
            discovery = DiscoveryManager(this).also { it.start() }
        } catch (error: Exception) {
            Diagnostics.record("Wi-Fi discovery failed. USB and manual IP are available.", error)
        }
    }

    private fun handle(client: StreamServer.Peer, command: Command) {
        fun reply(ok: Boolean, message: String) {
            client.offerPriority(Protocol.json(Protocol.status(ok, message)))
        }
        try {
            when (command) {
                Command.GetCapabilities -> {
                    val details = capabilities()
                    if (details != null) client.offerPriority(details)
                    else reply(false, "The phone is preparing the camera")
                }
                is Command.SetCamera -> {
                    val lens = lenses.firstOrNull { it.capability.id == command.cameraId }
                        ?: throw IllegalArgumentException("Unknown camera")
                    val current = checkNotNull(active)
                    if (current.lens == lens && !changing) reply(true, "Camera is ready")
                    else change(lens, current.requested, ::reply)
                }
                is Command.SetFormat -> change(checkNotNull(active).lens, command.format, ::reply)
                is Command.SetControl -> {
                    applyControls(command.controls)
                    reply(true, "Controls applied")
                }
                Command.RequestKeyframe -> {
                    // Keyframe recovery is best effort. A camera change may still be in progress.
                    requestSync(resendConfig = true)
                }
                is Command.SetBlackout -> {
                    setBlackout(command.enabled)
                    reply(true, if (blackout) "Blackout enabled" else "Blackout disabled")
                }
                is Command.SetMicrophone -> setMicrophone(command.enabled)
            }
        } catch (error: Exception) {
            Diagnostics.record("Could not apply desktop control (${command.javaClass.simpleName})", error)
            reply(false, error.message ?: "Camera request failed")
        }
    }

    private fun applyControls(changes: CameraControls) {
        check(!changing) { "Camera is reconfiguring" }
        camera.updateControls(changes)
        controls = controls.with(changes)
        publishState()
    }

    private fun change(lens: CameraController.Lens, requested: StreamFormat, reply: (Boolean, String) -> Unit) {
        check(!changing) { "Camera is reconfiguring" }
        val previous = checkNotNull(active) { "Camera is not ready" }
        val mode = if (lens == previous.lens) camera.mode(lens, requested) else modeForLens(lens, requested)
        val next = Setup(lens, requested, mode)
        if (previous.lens == next.lens && previous.mode == next.mode) {
            reply(true, "Camera is ready")
            return
        }
        val previousControls = controls
        val nextControls = if (lens == previous.lens) controls else CameraControls()
        configure(next, nextControls, onSuccess = {
            sendCapabilities()
            reply(true, "${lens.capability.label} · ${next.mode.format.width}×${next.mode.format.height} at ${next.mode.format.fps} fps")
        }, onFailure = { failure ->
            Diagnostics.record("Camera format change failed. Restoring the last working format.", failure)
            reply(false, failure.message ?: "Camera reconfiguration failed")
            configure(previous, previousControls, onSuccess = ::sendCapabilities, onFailure = { error ->
                failStream("Could not restore camera", error)
            })
        })
    }

    private fun modeForLens(lens: CameraController.Lens, requested: StreamFormat): CameraController.Mode {
        val original = runCatching { camera.mode(lens, requested) }
        original.getOrNull()?.let { return it }
        val bitrate1080 = if (requested.fps == 60) 8000 else 6000
        val bitrate720 = if (requested.fps == 60) 5000 else 3500
        for (preset in listOf(
            StreamFormat(1920, 1080, requested.fps, bitrate1080),
            StreamFormat(1280, 720, requested.fps, bitrate720),
        )) {
            runCatching { camera.mode(lens, preset) }.getOrNull()?.let { return it }
        }
        return original.getOrThrow()
    }

    private fun configure(
        setup: Setup,
        values: CameraControls,
        onSuccess: () -> Unit,
        onFailure: (Exception) -> Unit,
    ) {
        val generation = ++streamGeneration
        changing = true
        previewSize = null
        publishState()
        camera.clearStream()
        encoder.close()
        lastSync = 0L
        codecConfig = null
        server?.resetVideo()
        var ready = false
        var failed = false
        lateinit var timeout: Runnable
        val failSetup: (Exception) -> Unit = { error ->
            if (generation == streamGeneration && !failed) {
                failed = true
                worker.removeCallbacks(timeout)
                if (ready) failStream("Camera stopped", error) else onFailure(error)
            }
        }
        timeout = Runnable { if (!ready) failSetup(IllegalStateException("Camera did not start in time")) }
        encoderFailure = { error ->
            if (!ready) failSetup(error)
            else recoverEncoder(setup, error)
        }
        val surface = try {
            encoder.start(setup.mode.format)
        } catch (error: Exception) {
            failSetup(error)
            return
        }
        worker.postDelayed(timeout, CAMERA_TIMEOUT_MS)
        camera.configure(setup.lens, setup.mode, surface, values, onReady = onReady@{ size ->
            if (generation != streamGeneration || failed) return@onReady
            previewSize = size
            if (!ready) {
                ready = true
                worker.removeCallbacks(timeout)
                changing = false
                controls = values
                active = setup
                val lens = setup.lens
                val rotation = outputRotation(lens.orientation, startingDisplayDegrees, lens.capability.facing == "front")
                info = StreamInfo(lenses.map { it.capability }, lens.capability.id, setup.mode.format, rotation)
                Diagnostics.record("Camera ready (${lens.capability.label}, ${setup.mode.format.width}x${setup.mode.format.height} at ${setup.mode.format.fps} fps)")
                onSuccess()
            }
            if (running && generation == streamGeneration) publishState()
        }, onFailure = failSetup)
    }

    private fun recoverEncoder(setup: Setup, error: Exception) {
        val now = SystemClock.elapsedRealtime()
        if (lastEncoderRecovery?.let { now - it < ENCODER_RECOVERY_INTERVAL_MS } == true) {
            failStream("Encoder failure", error)
            return
        }
        lastEncoderRecovery = now
        Diagnostics.record("Restarting the H.264 encoder", error)
        configure(setup, controls, onSuccess = ::sendCapabilities,
            onFailure = { failure -> failStream("Could not restart the encoder", failure) })
    }

    private fun requestSync(resendConfig: Boolean = false) {
        if (changing || active == null) return
        val now = SystemClock.elapsedRealtime()
        if (lastSync != 0L && now - lastSync < 500L) return
        lastSync = now
        try {
            if (resendConfig) server?.resendConfig()
            encoder.requestSyncFrame()
        } catch (error: Exception) {
            Diagnostics.record("Could not request a keyframe", error)
        }
    }

    private fun sendCapabilities() {
        capabilities()?.let { server?.send(it) }
    }

    private fun capabilities(): Protocol.Frame? {
        val stream = info ?: return null
        val percent = runCatching { battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY) }
            .getOrNull()?.takeIf { it in 0..100 } ?: 255
        return Protocol.json(Protocol.capabilities(stream.cameras, stream.cameraId, stream.format, percent, stream.rotation))
    }

    private fun setBlackout(enabled: Boolean) {
        if (!running || blackout == enabled) return
        blackout = enabled
        camera.setPreview(if (enabled) null else texture)
        publishState()
    }

    private fun setMicrophone(enabled: Boolean) {
        if (!enabled) {
            stopMicrophone(notify = true)
            return
        }
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            val message = "Allow microphone access for FeatherCam in Android Settings, then reconnect."
            server?.send(Protocol.json(Protocol.microphoneStatus(false, message)))
            return
        }
        if (microphone?.isRunning == true) {
            server?.send(Protocol.json(Protocol.microphoneStatus(true)))
            return
        }
        lateinit var capture: MicrophoneCapture
        capture = MicrophoneCapture(
            onFrame = { frame -> worker.post { if (microphone === capture) server?.sendAudio(frame) } },
            onStopped = { error ->
                worker.post {
                    if (microphone === capture) {
                        microphone = null
                        val message = when (error) {
                            null -> null
                            is SecurityException -> "Restart the phone camera after allowing microphone access."
                            else -> "Phone microphone stopped. ${error.message.orEmpty()}".trim()
                        }
                        server?.send(Protocol.json(Protocol.microphoneStatus(false, message)))
                        publishState()
                    }
                }
            },
        )
        try {
            capture.start()
            microphone = capture
            Diagnostics.record("Phone microphone started")
            server?.send(Protocol.json(Protocol.microphoneStatus(true)))
        } catch (error: Exception) {
            Diagnostics.record("Could not start the phone microphone", error)
            val message = when (error) {
                is SecurityException -> "Allow microphone access, then restart the phone camera."
                else -> error.message ?: "Could not start the phone microphone"
            }
            server?.send(Protocol.json(Protocol.microphoneStatus(false, message)))
        }
    }

    private fun stopMicrophone(notify: Boolean) {
        val capture = microphone ?: return
        microphone = null
        capture.stop()
        Diagnostics.record("Phone microphone stopped")
        if (notify) server?.send(Protocol.json(Protocol.microphoneStatus(false)))
    }

    private fun executeLocally(action: () -> Unit) {
        try {
            action()
        } catch (error: Exception) {
            localResult(false, error.message ?: "Camera request failed")
        }
    }

    private fun localResult(ok: Boolean, message: String) {
        if (!ok) Diagnostics.record(message)
        errorMessage = if (ok) null else message
        publishState()
    }

    private fun failStream(message: String, error: Exception) {
        Log.e("FeatherCam", message, error)
        Diagnostics.record(message, error)
        errorMessage = error.message?.let { "$message. $it" } ?: message
        server?.send(Protocol.json(Protocol.status(false, checkNotNull(errorMessage))))
        stopStream(startToken)
    }

    @SuppressLint("WakelockTimeout")
    private fun acquireWakeLock() {
        val power = getSystemService(PowerManager::class.java)
        val lock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "FeatherCam:CameraStream")
        lock.setReferenceCounted(false)
        lock.acquire()
        wakeLock = lock
    }

    private fun releaseWakeLock() {
        val lock = wakeLock ?: return
        wakeLock = null
        if (lock.isHeld) lock.release()
    }

    private fun stopStream(token: Int, dismiss: Boolean = true, onCameraClosed: () -> Unit = {}) {
        if (running) Diagnostics.record("Camera stream stopped")
        streamGeneration++
        running = false
        blackout = false
        changing = false
        encoderFailure = null
        try {
            stopMicrophone(notify = false)
            server?.close()
            server = null
            discovery?.close()
            discovery = null
            camera.clearStream()
            camera.close(onCameraClosed)
            encoder.close()
        } finally {
            releaseWakeLock()
        }
        codecConfig = null
        active = null
        info = null
        previewSize = null
        lastSync = 0L
        lastEncoderRecovery = null
        publishState()
        if (dismiss) main.post {
            if (token == startToken && !snapshot.running) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelfResult(token)
            }
        }
    }

    private fun publishState() {
        val lens = active?.lens
        val next = State(
            running, server?.connected == true, blackout, changing, lens?.capability?.label,
            lenses.any { it.capability.facing == "back" } && lenses.any { it.capability.facing == "front" },
            lens?.capability?.facing == "front", lens?.orientation ?: 0, previewSize, errorMessage,
            format = active?.mode?.format,
            availableLenses = lenses.map { it.capability },
            activeCameraId = lens?.capability?.id,
            controls = controls,
            encoderBackend = encoder.backend,
        )
        val previous = snapshot
        if (next == previous) return
        snapshot = next
        sendBroadcast(Intent(ACTION_STATE).setPackage(packageName), STATE_PERMISSION)
        if (next.running && next.status != previous.status) main.post {
            if (snapshot.running) getSystemService(NotificationManager::class.java)
                .notify(NOTIFICATION_ID, notification(snapshot.status))
        }
    }

    private fun notification(text: String): Notification {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, StreamService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_camera)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(text)
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
    }

    internal companion object {
        const val EXTRA_DISPLAY_ROTATION = "display_rotation"
        const val ACTION_START = "com.feathercam.START"
        const val ACTION_STOP = "com.feathercam.STOP"
        const val ACTION_STATE = "com.feathercam.STATE"
        const val STATE_PERMISSION = "com.feathercam.permission.STREAM_STATE"
        private const val CHANNEL = "feathercam-stream"
        private const val NOTIFICATION_ID = 1
        private const val CAMERA_TIMEOUT_MS = 6_000L
        private const val ENCODER_RECOVERY_INTERVAL_MS = 30_000L
    }
}
