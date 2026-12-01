package com.feathercam

import android.Manifest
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
    private lateinit var badge: TextView
    private lateinit var preview: TextureView
    private lateinit var previewHint: TextView
    private lateinit var lensLabel: TextView
    private lateinit var startStop: Button
    private lateinit var flip: Button
    private lateinit var blackoutButton: Button
    private lateinit var message: TextView
    private lateinit var address: TextView
    private lateinit var qr: QrView
    private lateinit var blackoutOverlay: View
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
        val root = FrameLayout(this).apply { setBackgroundColor(BACKGROUND) }
        content = ScrollView(this).apply { isFillViewport = true }
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(20), dp(18), dp(20), dp(20))
        }
        val top = row()
        top.addView(label("FeatherCam", 29, INK).apply {
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        }, LinearLayout.LayoutParams(0, -2, 1f))
        badge = label("", 13, ACCENT).apply {
            gravity = Gravity.CENTER
            setPadding(dp(12), dp(6), dp(12), dp(6))
            background = shape(PANEL, 20)
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        top.addView(badge)
        panel.addView(top, block(0))

        val finder = FrameLayout(this).apply {
            background = shape(Color.BLACK, 10)
            clipToOutline = true
        }
        preview = TextureView(this).apply {
            isOpaque = false
            surfaceTextureListener = this@MainActivity
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        finder.addView(preview, FrameLayout.LayoutParams(-1, -1))
        previewHint = label("", 14, MUTED).apply { gravity = Gravity.CENTER }
        finder.addView(previewHint, FrameLayout.LayoutParams(-1, -1))
        lensLabel = label("", 13, INK).apply {
            setPadding(dp(9), dp(4), dp(9), dp(4))
            background = shape(0xe6101213.toInt(), 6)
        }
        finder.addView(lensLabel, FrameLayout.LayoutParams(-2, -2, Gravity.BOTTOM or Gravity.START).apply {
            marginStart = dp(10)
            bottomMargin = dp(10)
        })
        panel.addView(finder, block(20, minOf(260, (resources.configuration.screenWidthDp - 40) * 9 / 16)))

        startStop = action("Start streaming", primary = true) {
            if (state.running) stopStreaming() else askForCamera()
        }
        panel.addView(startStop, block(14))

        val actions = row()
        flip = action("Flip camera") { binder?.flipCamera() }
        blackoutButton = action("Blackout") { binder?.toggleBlackout() }
        actions.addView(flip, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        actions.addView(blackoutButton, LinearLayout.LayoutParams(0, -2, 1f))
        panel.addView(actions, block(8))

        message = label("", 14, ERROR).apply {
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            visibility = View.GONE
        }
        panel.addView(message, block(12))

        panel.addView(View(this).apply { setBackgroundColor(PANEL) }, block(20, 1))
        val connection = row()
        val connectionText = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        connectionText.addView(label("LAN address", 16, INK).apply {
            typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        })
        address = label("", 14, MUTED).apply {
            typeface = Typeface.MONOSPACE
            setTextIsSelectable(true)
        }
        connectionText.addView(address, block(5))
        connection.addView(connectionText, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(12) })
        qr = QrView(this)
        connection.addView(qr, LinearLayout.LayoutParams(dp(112), dp(112)))
        panel.addView(connection, block(12))
        content.addView(panel)
        root.addView(content, FrameLayout.LayoutParams(-1, -1))

        blackoutOverlay = BlackoutView(this) { binder?.toggleBlackout() }
        root.addView(blackoutOverlay, FrameLayout.LayoutParams(-1, -1))
        setContentView(root)
    }

    private fun render(next: StreamService.State) {
        state = next
        if (next.running || next.error != null) startPending = false
        badge.text = next.status
        badge.setTextColor(if (next.connected) ACCENT else MUTED)
        startStop.text = if (next.running) "Stop streaming" else "Start streaming"
        startStop.isEnabled = !startPending
        flip.text = if (next.frontFacing) "Use back camera" else "Use front camera"
        flip.isEnabled = next.running && !next.changing && next.canFlip
        blackoutButton.isEnabled = next.running && !next.changing
        previewHint.text = when {
            !next.running -> "Camera off"
            next.changing -> "Opening camera…"
            else -> "Preview unavailable"
        }
        previewHint.visibility = if (next.previewSize == null) View.VISIBLE else View.INVISIBLE
        lensLabel.text = next.lensLabel
        lensLabel.visibility = if (next.lensLabel != null && !next.changing) View.VISIBLE else View.GONE
        showMessage(next.error)
        showBlackout(next.blackout)
        orientPreview()
    }

    private fun showMessage(text: String?) {
        message.text = text.orEmpty()
        message.visibility = if (text == null) View.GONE else View.VISIBLE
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
        blackoutOverlay.visibility = if (enabled) View.VISIBLE else View.GONE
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
            startStop.isEnabled = false
            showMessage(null)
            startForegroundService(Intent(this, StreamService::class.java).setAction(StreamService.ACTION_START))
        } catch (error: RuntimeException) {
            startPending = false
            startStop.isEnabled = true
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
        val fit = minOf(width / rotatedWidth, height / rotatedHeight)
        preview.setTransform(Matrix().apply {
            setTranslate(-width / 2, -height / 2)
            postScale(size.width * fit / width, size.height * fit / height)
            postRotate(rotation.toFloat())
            if (state.frontFacing) postScale(-1f, 1f)
            postTranslate(width / 2, height / 2)
        })
    }

    private fun label(value: String, size: Int, color: Int) = TextView(this).apply {
        text = value
        textSize = size.toFloat()
        setTextColor(color)
    }

    private fun action(text: String, primary: Boolean = false, click: () -> Unit) = Button(this).apply {
        this.text = text
        isAllCaps = false
        textSize = 15f
        minHeight = dp(48)
        minimumHeight = dp(48)
        minWidth = 0
        minimumWidth = 0
        setPadding(dp(8), dp(8), dp(8), dp(8))
        stateListAnimator = null
        val enabled = intArrayOf(android.R.attr.state_enabled)
        val disabled = intArrayOf(-android.R.attr.state_enabled)
        background = RippleDrawable(
            ColorStateList.valueOf(if (primary) 0x38101213 else 0x38ffffff),
            shape(if (primary) ACCENT else PANEL, 8), null,
        )
        setTextColor(ColorStateList(arrayOf(disabled, enabled),
            intArrayOf(if (primary) BACKGROUND else MUTED, if (primary) BACKGROUND else INK)))
        setOnClickListener { click() }
    }

    private fun row() = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }

    private fun shape(color: Int, radius: Int) = GradientDrawable().apply {
        setColor(color)
        cornerRadius = dp(radius).toFloat()
    }

    private fun block(top: Int, height: Int = -2) = LinearLayout.LayoutParams(
        -1, if (height < 0) height else dp(height),
    ).apply { topMargin = dp(top) }

    private fun dp(value: Int) = (value * resources.displayMetrics.density + 0.5f).toInt()

    private class BlackoutView(context: Context, exit: () -> Unit) : View(context) {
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
            contentDescription = "Blackout mode. Double-tap to exit."
            setOnClickListener { exit() }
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
            canvas.drawColor(Color.WHITE)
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
        val BACKGROUND = 0xff101213.toInt()
        val PANEL = 0xff252c2f.toInt()
        val INK = 0xfff4f7f8.toInt()
        val MUTED = 0xffa8b6bc.toInt()
        val ACCENT = 0xfface6ee.toInt()
        val ERROR = 0xffffb7a9.toInt()
    }
}
