package com.feathercam

import android.Manifest
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.SurfaceTexture
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.view.GestureDetector
import android.view.Gravity
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.net.Inet4Address

class MainActivity : Activity(), TextureView.SurfaceTextureListener {
    private lateinit var content: ScrollView
    private val statusDot = GradientDrawable().apply { shape = GradientDrawable.OVAL }
    private lateinit var statusText: TextView
    private lateinit var preview: TextureView
    private lateinit var previewEmpty: LinearLayout
    private lateinit var previewTitle: TextView
    private lateinit var previewHint: TextView
    private lateinit var lensLabel: TextView
    private lateinit var formatLabel: TextView
    private lateinit var startStop: Button
    private lateinit var flip: Button
    private lateinit var blackoutButton: Button
    private lateinit var message: TextView
    private lateinit var address: TextView
    private lateinit var qr: QrView
    private lateinit var blackoutOverlay: BlackoutView
    private var binder: StreamService.LocalBinder? = null
    private var previewOwner: StreamService.LocalBinder? = null
    private var binding = false
    private var watchingNetwork = false
    private var startPending = false
    private var blackedOut = false
    private var previousBrightness = -1f
    private var state = StreamService.State()
    private val networks = linkedMapOf<Network, String>()
    private val connectivity get() = getSystemService(ConnectivityManager::class.java)

    private val updates = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            binder?.let { render(it.state) }
        }
    }

    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            val local = service as StreamService.LocalBinder
            binder = local
            preview.surfaceTexture?.let { attachPreview(local, it) }
            render(local.state)
        }

        override fun onServiceDisconnected(name: ComponentName) {
            binder = null
            render(StreamService.State())
        }
    }

    private val networkUpdates = object : ConnectivityManager.NetworkCallback() {
        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
            val ip = properties.linkAddresses.asSequence().map { it.address }.firstOrNull {
                it is Inet4Address && !it.isLoopbackAddress && !it.isLinkLocalAddress
            }?.hostAddress
            runOnUiThread {
                if (!watchingNetwork) return@runOnUiThread
                if (ip == null) networks.remove(network) else networks[network] = ip
                showAddress()
            }
        }

        override fun onLost(network: Network) {
            runOnUiThread {
                networks.remove(network)
                showAddress()
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        buildUi()
        render(state)
        showAddress()
    }

    override fun onStart() {
        super.onStart()
        val filter = IntentFilter(StreamService.ACTION_STATE)
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(updates, filter, RECEIVER_NOT_EXPORTED)
        } else {
            registerLegacyStateReceiver(filter)
        }
        binding = bindService(Intent(this, StreamService::class.java), connection, BIND_AUTO_CREATE)
        val networkRequest = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .build()
        watchingNetwork = true
        connectivity.registerNetworkCallback(networkRequest, networkUpdates)
    }

    @SuppressLint("UnspecifiedRegisterReceiverFlag")
    private fun registerLegacyStateReceiver(filter: IntentFilter) {
        // API 26–32 protect this receiver with the app's signature permission.
        registerReceiver(updates, filter, StreamService.STATE_PERMISSION, null)
    }

    override fun onStop() {
        watchingNetwork = false
        connectivity.unregisterNetworkCallback(networkUpdates)
        networks.clear()
        unregisterReceiver(updates)
        preview.surfaceTexture?.let { surface -> previewOwner?.detachPreview(surface) }
        if (binding) unbindService(connection)
        binding = false
        binder = null
        super.onStop()
    }

    private fun buildUi() {
        val root = FrameLayout(this).apply { setBackgroundColor(STUDIO_BG) }
        content = ScrollView(this).apply { isFillViewport = true }
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(16), dp(16), dp(24))
        }
        val top = row()
        top.addView(label(getString(R.string.app_name), 18f, INK).apply {
            typeface = semibold()
            letterSpacing = -0.015f
        }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        top.addView(View(this).apply {
            background = statusDot
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LinearLayout.LayoutParams(dp(8), dp(8)).apply { marginEnd = dp(8) })
        statusText = label("", LABEL_SIZE, MUTED).apply {
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        top.addView(statusText)
        panel.addView(top, block(0))

        val finder = object : FrameLayout(this) {
            override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
                val measuredWidth = MeasureSpec.getSize(widthMeasureSpec)
                val isPortrait = resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_PORTRAIT
                val desiredHeight = if (isPortrait) {
                    minOf(measuredWidth * 4 / 3, (resources.displayMetrics.heightPixels * 0.44f).toInt())
                } else {
                    measuredWidth * 9 / 16
                }
                super.onMeasure(widthMeasureSpec, MeasureSpec.makeMeasureSpec(desiredHeight, MeasureSpec.EXACTLY))
            }
        }.apply {
            background = shape(STUDIO_BG, 10)
            foreground = shape(Color.TRANSPARENT, 10, STUDIO_BORDER)
            clipToOutline = true
        }
        preview = TextureView(this).apply {
            isOpaque = false
            surfaceTextureListener = this@MainActivity
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        finder.addView(preview, FrameLayout.LayoutParams(-1, -1))
        previewEmpty = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(STUDIO_BG)
            setPadding(dp(12), 0, dp(12), 0)
        }
        previewTitle = label("", BODY_SIZE, INK).apply { gravity = Gravity.CENTER }
        previewHint = label("Tap Start camera, then connect over USB or Wi-Fi.", LABEL_SIZE, MUTED).apply {
            gravity = Gravity.CENTER
        }
        previewEmpty.addView(previewTitle)
        previewEmpty.addView(previewHint, block(4))
        finder.addView(previewEmpty, FrameLayout.LayoutParams(-1, -1))
        panel.addView(finder, block(16))

        val metadata = row()
        lensLabel = label("", LABEL_SIZE, MUTED)
        formatLabel = label("", LABEL_SIZE, MUTED).apply {
            gravity = Gravity.END
            fontFeatureSettings = "tnum"
        }
        metadata.addView(lensLabel, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        metadata.addView(formatLabel)
        panel.addView(metadata, block(8))

        startStop = action("Start camera", primary = true) {
            if (state.running) stopStreaming() else askForCamera()
        }
        panel.addView(startStop, block(16))

        val actions = row()
        flip = action("Flip lens") { binder?.flipCamera() }
        blackoutButton = action("Blackout mode") { binder?.toggleBlackout() }
        actions.addView(flip, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        actions.addView(blackoutButton, LinearLayout.LayoutParams(0, -2, 1f))
        panel.addView(actions, block(8))

        message = label("", BODY_SIZE, INK).apply {
            background = shape(STUDIO_SURFACE, 10, DANGER)
            setPadding(dp(12), dp(12), dp(12), dp(12))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            visibility = View.GONE
        }
        panel.addView(message, block(12))

        panel.addView(View(this).apply { setBackgroundColor(STUDIO_BORDER) }, block(16, 1))
        val connection = row()
        val connectionText = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        connectionText.addView(label("Wi-Fi address", LABEL_SIZE, MUTED))
        address = label("", BODY_SIZE, INK).apply {
            fontFeatureSettings = "tnum"
            setTextIsSelectable(true)
        }
        connectionText.addView(address, block(4))
        connectionText.addView(label("USB connects automatically", LABEL_SIZE, MUTED), block(4))
        connection.addView(connectionText, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(12) })
        qr = QrView(this).apply {
            background = shape(ON_FILL, 8)
            clipToOutline = true
        }
        connection.addView(qr, LinearLayout.LayoutParams(dp(112), dp(112)))
        panel.addView(connection, block(12))
        content.addView(panel)
        root.addView(content, FrameLayout.LayoutParams(-1, -1))

        blackoutOverlay = BlackoutView(this) { binder?.toggleBlackout() }
        root.addView(blackoutOverlay, FrameLayout.LayoutParams(-1, -1))
        setContentView(root)
    }

    private fun render(next: StreamService.State) {
        if (next.running != state.running) {
            startStop.text = if (next.running) "Stop streaming" else "Start camera"
            startStop.background = actionBackground(if (next.running) DANGER else PRIMARY)
        }
        state = next
        if (next.running || next.error != null) startPending = false
        startStop.setAvailable(!startPending)
        flip.setAvailable(next.running && !next.changing && next.canFlip)
        blackoutButton.setAvailable(next.running && !next.changing)
        previewTitle.text = when {
            !next.running -> "Camera ready"
            next.changing -> "Opening camera…"
            else -> "Preview unavailable"
        }
        previewHint.visibility = if (next.running) View.GONE else View.VISIBLE
        previewEmpty.visibility = if (next.previewSize == null) View.VISIBLE else View.GONE
        lensLabel.text = when (val lens = next.lensLabel) {
            "Back Wide" -> "Back wide"
            null -> "Lens"
            else -> lens
        }
        formatLabel.text = next.format?.let { "${it.width}×${it.height} · ${it.fps} fps" }
            ?: if (next.running) "Format pending" else "Format appears when running"
        showMessage(next.error)
        showBlackout(next.blackout)
        orientPreview()
    }

    private fun showMessage(text: String?) {
        message.text = text.orEmpty()
        message.visibility = if (text == null) View.GONE else View.VISIBLE
        statusText.text = if (text == null) state.status else "Error"
        statusDot.setColor(when {
            text != null -> DANGER
            state.connected -> ACCENT
            state.running -> PRIMARY
            else -> MUTED
        })
    }

    private fun showAddress() {
        val ip = networks[connectivity.activeNetwork] ?: networks.values.firstOrNull()
        val endpoint = ip?.let { "$it:${Protocol.PORT}" }
        address.text = endpoint ?: "No Wi-Fi or Ethernet"
        qr.show(endpoint)
    }

    private fun showBlackout(enabled: Boolean) {
        if (enabled == blackedOut) return
        blackedOut = enabled
        if (enabled) previousBrightness = window.attributes.screenBrightness
        window.attributes = window.attributes.apply { screenBrightness = if (enabled) 0.01f else previousBrightness }
        blackoutOverlay.show(enabled)
        content.importantForAccessibility =
            if (enabled) View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        if (enabled) {
            blackoutOverlay.requestFocus()
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        setSystemBars(hidden = enabled)
    }

    @Suppress("DEPRECATION")
    private fun setSystemBars(hidden: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (hidden) hide(WindowInsets.Type.systemBars()) else show(WindowInsets.Type.systemBars())
            }
        } else {
            window.decorView.systemUiVisibility = if (hidden) {
                View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            } else 0
        }
    }

    @Deprecated("Use the system back gesture callback when targeting newer Android versions")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (blackedOut) binder?.toggleBlackout() else super.onBackPressed()
    }

    private fun askForCamera() {
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            askForNotifications()
        } else {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), CAMERA_PERMISSION)
        }
    }

    private fun askForNotifications() {
        val preferences = getPreferences(MODE_PRIVATE)
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED &&
            !preferences.getBoolean("asked_for_notifications", false)
        ) {
            preferences.edit().putBoolean("asked_for_notifications", true).apply()
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATION_PERMISSION)
        } else {
            startStreaming()
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, results)
        when (requestCode) {
            CAMERA_PERMISSION -> if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
                askForNotifications()
            } else {
                showMessage("Allow camera access to start streaming.")
            }
            NOTIFICATION_PERMISSION -> if (results.isNotEmpty()) startStreaming()
        }
    }

    private fun startStreaming() {
        try {
            startPending = true
            startStop.setAvailable(false)
            showMessage(null)
            startForegroundService(Intent(this, StreamService::class.java).setAction(StreamService.ACTION_START))
        } catch (error: RuntimeException) {
            startPending = false
            startStop.setAvailable(true)
            showMessage(error.message ?: "Could not start streaming.")
        }
    }

    private fun stopStreaming() {
        startService(Intent(this, StreamService::class.java).setAction(StreamService.ACTION_STOP))
    }

    private fun attachPreview(local: StreamService.LocalBinder, surface: SurfaceTexture) {
        previewOwner = local
        local.attachPreview(surface)
    }

    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
        binder?.let { attachPreview(it, surface) }
        orientPreview()
    }

    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
        val local = previewOwner ?: return true
        previewOwner = null
        local.detachPreview(surface, release = true)
        return false
    }

    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) = orientPreview()

    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) = Unit

    @Suppress("DEPRECATION")
    private fun orientPreview() {
        val size = state.previewSize ?: return
        val width = preview.width.toFloat()
        val height = preview.height.toFloat()
        if (width == 0f || height == 0f) return
        val displayRotation = when (windowManager.defaultDisplay.rotation) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        val rotation = state.sensorOrientation + if (state.frontFacing) displayRotation else -displayRotation
        val sideways = rotation % 180 != 0
        val rotatedWidth = if (sideways) size.height else size.width
        val rotatedHeight = if (sideways) size.width else size.height
        val fill = maxOf(width / rotatedWidth, height / rotatedHeight)
        preview.setTransform(Matrix().apply {
            setTranslate(-width / 2, -height / 2)
            postScale(size.width * fill / width, size.height * fill / height)
            postRotate(rotation.toFloat())
            if (state.frontFacing) postScale(-1f, 1f)
            postTranslate(width / 2, height / 2)
        })
    }

    private fun label(value: String, size: Float, color: Int) = TextView(this).apply {
        text = value
        textSize = size
        setTextColor(color)
        if (size == LABEL_SIZE) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    private fun action(text: String, primary: Boolean = false, click: () -> Unit) = Button(this).apply {
        this.text = text
        isAllCaps = false
        textSize = BODY_SIZE
        letterSpacing = 0f
        typeface = if (primary) semibold() else Typeface.create("sans-serif-medium", Typeface.NORMAL)
        minHeight = dp(48)
        minimumHeight = dp(48)
        minWidth = 0
        minimumWidth = 0
        val horizontalPadding = dp(if (primary) 16 else 14)
        setPadding(horizontalPadding, dp(8), horizontalPadding, dp(8))
        stateListAnimator = null
        background = actionBackground(if (primary) PRIMARY else STUDIO_RAISED)
        setTextColor(if (primary) ON_FILL else INK)
        setOnClickListener { click() }
    }

    private fun actionBackground(fill: Int): RippleDrawable {
        val base = shape(fill, 10, if (fill == STUDIO_RAISED) STUDIO_BORDER else null)
        if (fill == PRIMARY) {
            base.setStroke(dp(1), ColorStateList(
                arrayOf(intArrayOf(android.R.attr.state_enabled, android.R.attr.state_hovered), intArrayOf()),
                intArrayOf(PRIMARY_HOVER, Color.TRANSPARENT),
            ))
        }
        val rippleColor = if (fill == STUDIO_RAISED) 0x26FFFFFF else 0x26000000
        return RippleDrawable(ColorStateList.valueOf(rippleColor), base, null)
    }

    private fun Button.setAvailable(available: Boolean) {
        isEnabled = available
        alpha = if (available) 1f else 0.48f
    }

    private fun semibold(): Typeface = if (Build.VERSION.SDK_INT >= 28) {
        Typeface.create(Typeface.DEFAULT, 600, false)
    } else {
        Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    private fun row() = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }

    private fun shape(color: Int, radius: Int, border: Int? = null) = GradientDrawable().apply {
        setColor(color)
        cornerRadius = dp(radius).toFloat()
        if (border != null) setStroke(dp(1), border)
    }

    private fun block(top: Int, height: Int = -2) = LinearLayout.LayoutParams(
        -1, if (height < 0) height else dp(height),
    ).apply { topMargin = dp(top) }

    private fun dp(value: Int) = (value * resources.displayMetrics.density + 0.5f).toInt()

    private class BlackoutView(context: Context, exit: () -> Unit) : FrameLayout(context) {
        private val hint = TextView(context).apply {
            setText(R.string.blackout_wake)
            textSize = 13f
            setTextColor(0xFF3A3A3A.toInt())
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        private val fadeHint = Runnable {
            if (ValueAnimator.areAnimatorsEnabled()) {
                hint.animate().alpha(0f).setDuration(200).start()
            } else {
                hint.alpha = 0f
            }
        }
        private var doubleTapped = false
        private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(event: MotionEvent) = true
            override fun onDoubleTapEvent(event: MotionEvent): Boolean {
                doubleTapped = event.actionMasked == MotionEvent.ACTION_UP
                return true
            }
        })

        init {
            setBackgroundColor(Color.BLACK)
            visibility = GONE
            isFocusable = true
            contentDescription = "Blackout mode. Double-tap to wake."
            setOnClickListener { exit() }
            addView(hint, LayoutParams(-2, -2, Gravity.CENTER))
        }

        fun show(enabled: Boolean) {
            cancelHintFade()
            visibility = if (enabled) VISIBLE else GONE
            if (enabled) {
                hint.alpha = 1f
                postDelayed(fadeHint, 3000)
            }
        }

        private fun cancelHintFade() {
            removeCallbacks(fadeHint)
            hint.animate().cancel()
        }

        override fun onDetachedFromWindow() {
            cancelHintFade()
            super.onDetachedFromWindow()
        }

        override fun onTouchEvent(event: MotionEvent): Boolean {
            gestures.onTouchEvent(event)
            if (doubleTapped) {
                doubleTapped = false
                performClick()
            }
            return true
        }

        override fun performClick(): Boolean = super.performClick()
    }

    private class QrView(context: Context) : View(context) {
        private val paint = Paint().apply { color = Color.BLACK }
        private var endpoint: String? = null
        private var matrix: Array<BooleanArray>? = null

        fun show(value: String?) {
            visibility = if (value == null) GONE else VISIBLE
            if (endpoint == value) return
            endpoint = value
            matrix = value?.let(LanQr::encode)
            contentDescription = value?.let { "QR code for $it" }
            invalidate()
        }

        override fun onDraw(canvas: Canvas) {
            val modules = matrix ?: return
            val step = minOf(width, height) / (LanQr.SIZE + 8)
            if (step == 0) return
            val left = (width - LanQr.SIZE * step) / 2
            val top = (height - LanQr.SIZE * step) / 2
            for (y in modules.indices) for (x in modules[y].indices) {
                if (!modules[y][x]) continue
                val px = (left + x * step).toFloat()
                val py = (top + y * step).toFloat()
                canvas.drawRect(px, py, px + step, py + step, paint)
            }
        }
    }

    private companion object {
        const val CAMERA_PERMISSION = 1
        const val NOTIFICATION_PERMISSION = 2
        const val BODY_SIZE = 14f
        const val LABEL_SIZE = 12.5f
        const val STUDIO_BG = 0xFF0C0C0C.toInt()
        const val STUDIO_SURFACE = 0xFF171717.toInt()
        const val STUDIO_RAISED = 0xFF232323.toInt()
        const val STUDIO_BORDER = 0xFF303030.toInt()
        const val INK = 0xFFF0F0F0.toInt()
        const val MUTED = 0xFFA1A1A1.toInt()
        const val ON_FILL = 0xFFFFFFFF.toInt()
        const val PRIMARY = 0xFFC94A00.toInt()
        const val PRIMARY_HOVER = 0xFFDA5A1D.toInt()
        const val ACCENT = 0xFF3DAA6D.toInt()
        const val DANGER = 0xFFC92F33.toInt()
    }
}
