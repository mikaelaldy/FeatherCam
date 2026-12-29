package com.feathercam

import android.Manifest
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.app.Dialog
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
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
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.hardware.display.DisplayManager
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.text.SpannableString
import android.text.Spanned
import android.text.TextUtils
import android.text.style.ImageSpan
import android.view.GestureDetector
import android.view.Gravity
import android.view.MotionEvent
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.net.Inet4Address

class MainActivity : Activity(), TextureView.SurfaceTextureListener {
    private lateinit var content: LinearLayout
    private val statusDot = GradientDrawable().apply { shape = GradientDrawable.OVAL }
    private lateinit var statusText: TextView
    private lateinit var preview: TextureView
    private lateinit var previewEmpty: LinearLayout
    private lateinit var previewTitle: TextView
    private lateinit var previewHint: TextView
    private lateinit var previewGuide: Button
    private lateinit var lensLabel: TextView
    private lateinit var formatLabel: TextView
    private lateinit var startStop: Button
    private lateinit var flip: Button
    private lateinit var blackoutButton: Button
    private lateinit var message: TextView
    private lateinit var address: TextView
    private lateinit var addressControl: LinearLayout
    private lateinit var qrButton: Button
    private lateinit var blackoutOverlay: BlackoutView
    private var wifiEndpoint: String? = null
    private var qrDialog: Dialog? = null
    private val restoreAddress = Runnable { renderAddress() }
    private var binder: StreamService.LocalBinder? = null
    private var previewOwner: StreamService.LocalBinder? = null
    private var binding = false
    private var watchingNetwork = false
    private var startPending = false
    private var blackedOut = false
    private var previousBrightness = -1f
    private var updateTag: String? = null
    private var updateButton: Button? = null
    private var state = StreamService.State()
    private val networks = linkedMapOf<Network, String>()
    private val connectivity get() = getSystemService(ConnectivityManager::class.java)
    private val displays get() = getSystemService(DisplayManager::class.java)
    @Suppress("DEPRECATION")
    private val installedVersion by lazy {
        packageManager.getPackageInfo(packageName, 0).versionName.orEmpty()
    }
    private val appVersion by lazy { getString(R.string.studio_app_version, installedVersion) }

    private val displayUpdates = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) = Unit
        override fun onDisplayRemoved(displayId: Int) = Unit
        override fun onDisplayChanged(displayId: Int) {
            if (preview.display?.displayId == displayId) orientPreview()
        }
    }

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
            startPending = false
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
                if (!watchingNetwork) return@runOnUiThread
                networks.remove(network)
                showAddress()
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        configureWindow()
        buildUi()
        setSystemBars(hidden = false)
        render(state)
        renderAddress()
        checkForUpdates()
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
        displays.registerDisplayListener(displayUpdates, Handler(Looper.getMainLooper()))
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
        showAddress()
        displays.unregisterDisplayListener(displayUpdates)
        unregisterReceiver(updates)
        preview.surfaceTexture?.let { surface -> previewOwner?.detachPreview(surface) }
        if (binding) unbindService(connection)
        binding = false
        binder = null
        super.onStop()
    }

    private fun buildUi() {
        val root = FrameLayout(this).apply { setBackgroundColor(STUDIO_BG) }
        val landscape = resources.configuration.orientation ==
            android.content.res.Configuration.ORIENTATION_LANDSCAPE
        val dock = buildDock(landscape)
        val monitor = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(buildViewfinder(), LinearLayout.LayoutParams(-1, 0, 1f).apply {
                marginStart = dp(12)
                marginEnd = dp(12)
            })
            addView(buildMetadata(), LinearLayout.LayoutParams(-1, -2))
        }
        message = label(BODY_SIZE, INK).apply {
            background = shape(STUDIO_SURFACE, 6, DANGER)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            visibility = View.GONE
        }
        val controls = android.widget.ScrollView(this).apply {
            isFillViewport = landscape
            addView(LinearLayout(this@MainActivity).apply {
                orientation = LinearLayout.VERTICAL
                addView(message, block(0))
                addView(dock, block(0))
            })
        }
        content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(buildTopBar(), LinearLayout.LayoutParams(-1, -2))
            if (landscape) {
                addView(row().apply {
                    gravity = Gravity.TOP
                    addView(monitor, LinearLayout.LayoutParams(0, -1, 1f))
                    addView(controls, LinearLayout.LayoutParams(dp(216), -1))
                }, LinearLayout.LayoutParams(-1, 0, 1f))
            } else {
                addView(monitor, LinearLayout.LayoutParams(-1, 0, 1f))
                addView(controls, LinearLayout.LayoutParams(-1, -2))
            }
        }
        root.addView(content, FrameLayout.LayoutParams(-1, -1))

        blackoutOverlay = BlackoutView(this) { binder?.toggleBlackout() }
        root.addView(blackoutOverlay, FrameLayout.LayoutParams(-1, -1))
        root.setOnApplyWindowInsetsListener { _, insets ->
            applyStudioInsets(insets, dock, landscape)
            insets
        }
        setContentView(root)
    }

    private fun buildTopBar() = row().apply {
        minimumHeight = dp(52)
        setPadding(dp(12), 0, dp(12), 0)
        addView(LinearLayout(this@MainActivity).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(18f, INK, R.string.app_name).apply {
                typeface = semibold()
                letterSpacing = -0.015f
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            })
            addView(row().apply {
                addView(View(this@MainActivity).apply {
                    background = statusDot
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }, LinearLayout.LayoutParams(dp(7), dp(7)).apply { marginEnd = dp(6) })
                statusText = label(LABEL_SIZE, MUTED).apply {
                    accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                }
                addView(statusText)
            })
        }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        val update = action(R.string.studio_update, primary = true, radius = 6) {
            openUpdateRelease()
        }.apply {
            visibility = View.GONE
            textSize = LABEL_SIZE
            minimumWidth = dp(48)
            setPadding(dp(10), 0, dp(10), 0)
        }
        updateButton = update
        addView(update, LinearLayout.LayoutParams(-2, -2).apply { marginEnd = dp(6) })
        val guide = action(R.string.studio_guide, radius = 6) {
            showSetupGuide()
        }.apply {
            minimumWidth = dp(48)
            setPadding(dp(8), 0, dp(8), 0)
        }
        val settings = action(R.string.studio_settings, radius = 6) {
            showCameraSettings()
        }.apply {
            minimumWidth = dp(48)
            setPadding(dp(8), 0, dp(8), 0)
        }
        addView(guide, LinearLayout.LayoutParams(-2, -2))
        addView(settings, LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(6) })
    }

    private fun showCameraSettings() {
        val snapshot = state
        val cameras = snapshot.availableLenses
        val active = cameras.firstOrNull { it.id == snapshot.activeCameraId }
        val dialog = android.app.AlertDialog.Builder(this)
            .setTitle(R.string.studio_settings)
            .setPositiveButton(R.string.studio_close, null)
            .create()
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), 0, dp(24), dp(8))
            addView(label(LABEL_SIZE, MUTED).apply { text = appVersion }, block(0))
            val check = action(R.string.studio_check_updates, radius = 8) {}
            fun applyAvailable(tag: String) {
                check.text = getString(R.string.studio_download_update, tag)
                check.background = actionBackground(PRIMARY, 8)
                check.setTextColor(ON_FILL)
                check.setOnClickListener { openUpdateRelease() }
            }
            lateinit var runCheck: () -> Unit
            runCheck = {
                check.text = getString(R.string.studio_checking_updates)
                check.isEnabled = false
                check.alpha = 0.48f
                checkForUpdates { available, failed ->
                    check.isEnabled = true
                    check.alpha = 1f
                    if (available != null) {
                        applyAvailable(available)
                    } else {
                        check.text = getString(
                            if (failed) R.string.studio_update_failed else R.string.studio_up_to_date,
                        )
                        check.setOnClickListener { runCheck() }
                    }
                }
            }
            if (updateTag != null) applyAvailable(updateTag!!) else check.setOnClickListener { runCheck() }
            addView(check, block(8))
            addView(row().apply {
                addView(action(R.string.studio_setup_guide) {
                    dialog.dismiss()
                    showSetupGuide()
                }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
                addView(action(R.string.studio_diagnostics) {
                    dialog.dismiss()
                    showDiagnostics()
                }, LinearLayout.LayoutParams(0, -2, 1f))
            }, block(12))
            if (snapshot.running && !snapshot.changing && active != null) {
                addView(action(R.string.studio_choose_lens) {
                    android.app.AlertDialog.Builder(this@MainActivity)
                        .setTitle(R.string.studio_choose_lens)
                        .setSingleChoiceItems(
                            cameras.map { it.label }.toTypedArray(), cameras.indexOf(active),
                        ) { picker, index ->
                            binder?.selectLens(cameras[index].id)
                            picker.dismiss()
                            dialog.dismiss()
                        }
                        .setNegativeButton(android.R.string.cancel, null)
                        .show()
                }, block(12))
                if (active.hasTorch) cameraSwitch(R.string.studio_torch, snapshot.controls.torch) {
                    CameraControls(torch = it)
                }
                if (active.hasFocusLock) cameraSwitch(R.string.studio_focus_lock, snapshot.controls.afLock) {
                    CameraControls(afLock = it)
                }
                if (active.hasExposureLock) cameraSwitch(R.string.studio_exposure_lock, snapshot.controls.aeLock) {
                    CameraControls(aeLock = it)
                }
                val zoomSteps = ((active.maxZoom - 1f) * 10).toInt()
                if (zoomSteps > 0) {
                    cameraSlider(R.string.studio_zoom, 0, zoomSteps, (((snapshot.controls.zoom ?: 1f) - 1f) * 10).toInt()) {
                        CameraControls(zoom = 1f + it / 10f)
                    }
                }
                active.exposureRange?.takeIf { it.lower < it.upper }?.let { range ->
                    cameraSlider(R.string.studio_exposure, range.lower, range.upper, snapshot.controls.evComp ?: 0) {
                        CameraControls(evComp = it)
                    }
                }
            } else {
                addView(label(BODY_SIZE, MUTED, R.string.studio_settings_camera_unavailable), block(12))
            }
        }
        dialog.setView(ScrollView(this).apply { addView(panel) })
        dialog.show()
    }

    private fun checkForUpdates(onResult: ((available: String?, failed: Boolean) -> Unit)? = null) {
        val installed = installedVersion
        Thread({
            val latest = AppUpdates.fetchLatestTag()
            val tag = latest.getOrNull()?.let { AppUpdates.availableTag(installed, it) }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (tag != null) showUpdateAvailable(tag)
                onResult?.invoke(tag, latest.isFailure && tag == null)
            }
        }, "FeatherCam update check").apply {
            isDaemon = true
            start()
        }
    }

    private fun showUpdateAvailable(tag: String) {
        updateTag = tag
        updateButton?.apply {
            text = getString(R.string.studio_update_available, tag)
            visibility = View.VISIBLE
        }
    }

    private fun openUpdateRelease() {
        val tag = updateTag ?: return
        val url = AppUpdates.releasePage(tag)
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        } catch (error: Exception) {
            Toast.makeText(this, url, Toast.LENGTH_LONG).show()
        }
    }

    private fun LinearLayout.cameraSwitch(title: Int, checked: Boolean?, change: (Boolean) -> CameraControls) {
        addView(android.widget.Switch(this@MainActivity).apply {
            setText(title)
            minimumHeight = dp(48)
            isChecked = checked == true
            setOnCheckedChangeListener { _, value -> binder?.setControls(change(value)) }
        }, block(4))
    }

    private fun LinearLayout.cameraSlider(
        title: Int, low: Int, high: Int, value: Int, change: (Int) -> CameraControls,
    ) {
        val caption = label(BODY_SIZE, INK, title)
        val slider = android.widget.SeekBar(this@MainActivity).apply {
            id = View.generateViewId()
            contentDescription = getString(title)
            minimumHeight = dp(48)
            max = high - low
            progress = value.coerceIn(low, high) - low
            setOnSeekBarChangeListener(object : android.widget.SeekBar.OnSeekBarChangeListener {
                override fun onProgressChanged(view: android.widget.SeekBar, position: Int, fromUser: Boolean) {
                    if (fromUser && !view.isPressed) binder?.setControls(change(position + low))
                }

                override fun onStartTrackingTouch(view: android.widget.SeekBar) = Unit

                override fun onStopTrackingTouch(view: android.widget.SeekBar) {
                    binder?.setControls(change(view.progress + low))
                }
            })
        }
        caption.labelFor = slider.id
        addView(caption, block(8))
        addView(slider, block(0))
    }

    private enum class GuidePage(val title: Int, val sections: List<Pair<Int, Int>>) {
        USB(R.string.studio_guide_usb, listOf(
            R.string.studio_guide_phone to R.string.studio_guide_usb_phone,
            R.string.studio_guide_windows to R.string.studio_guide_usb_windows,
            R.string.studio_guide_connect to R.string.studio_guide_usb_connect,
        )),
        WIFI(R.string.studio_guide_wifi, listOf(
            R.string.studio_guide_phone to R.string.studio_guide_wifi_phone,
            R.string.studio_guide_windows to R.string.studio_guide_wifi_windows,
        )),
        WEBCAM(R.string.studio_guide_tips, listOf(
            R.string.studio_guide_select_camera to R.string.studio_guide_webcam,
            R.string.studio_blackout to R.string.studio_guide_blackout,
            R.string.studio_guide_adjust_camera to R.string.studio_guide_controls,
        )),
    }

    private fun showSetupGuide() {
        val dialog = Dialog(this).apply {
            requestWindowFeature(Window.FEATURE_NO_TITLE)
            setTitle(R.string.studio_setup_guide)
        }
        val instructions = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val scroll = ScrollView(this).apply { addView(instructions) }
        val tabs = row().apply {
            background = shape(STUDIO_BG, 8)
            setPadding(dp(3), dp(3), dp(3), dp(3))
        }
        val buttons = mutableListOf<Button>()
        fun showPage(page: GuidePage) {
            instructions.removeAllViews()
            page.sections.forEachIndexed { index, (title, details) ->
                instructions.addView(label(BODY_SIZE, INK, title).apply {
                    typeface = semibold()
                    if (Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
                }, block(if (index == 0) 0 else 12))
                instructions.addView(label(BODY_SIZE, INK, details), block(4))
            }
            for ((index, button) in buttons.withIndex()) {
                val selected = index == page.ordinal
                button.isSelected = selected
                button.background = actionBackground(if (selected) STUDIO_RAISED else STUDIO_BG, 6)
                button.setTextColor(if (selected) INK else MUTED)
            }
            scroll.scrollTo(0, 0)
        }
        for (page in GuidePage.entries) {
            val tab = action(page.title, radius = 6) { showPage(page) }.apply {
                textSize = LABEL_SIZE
            }
            tabs.addView(tab, LinearLayout.LayoutParams(0, -2, 1f))
            buttons.add(tab)
        }
        showPage(GuidePage.USB)
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(16), dp(16), dp(16))
            background = shape(STUDIO_SURFACE, 12, STUDIO_BORDER)
            addView(row().apply {
                addView(label(18f, INK, R.string.studio_setup_guide).apply {
                    typeface = semibold()
                    if (Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
                }, LinearLayout.LayoutParams(0, -2, 1f))
                addView(label(LABEL_SIZE, MUTED).apply { text = appVersion },
                    LinearLayout.LayoutParams(-2, -2).apply { marginStart = dp(8) })
            }, block(0))
            addView(tabs, block(12))
            addView(scroll, LinearLayout.LayoutParams(-1, -2, 1f).apply { topMargin = dp(12) })
            addView(row().apply {
                addView(action(R.string.studio_diagnostics) {
                    dialog.dismiss()
                    showDiagnostics()
                }, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
                addView(action(R.string.studio_close) { dialog.dismiss() },
                    LinearLayout.LayoutParams(0, -2, 1f))
            }, block(12))
        }
        dialog.setContentView(panel)
        dialog.setCanceledOnTouchOutside(true)
        dialog.window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
            setDimAmount(0.64f)
        }
        dialog.show()
        val safeWidth = content.width - content.paddingLeft - content.paddingRight
        dialog.window?.setLayout(minOf(safeWidth - dp(24), dp(440)), -2)
    }

    private fun showDiagnostics() {
        val snapshot = state
        val report = buildString {
            appendLine("${getString(R.string.app_name)} $appVersion")
            appendLine(getString(R.string.studio_diagnostics_device, Build.MODEL, Build.VERSION.RELEASE))
            appendLine(getString(R.string.studio_diagnostics_connection, snapshot.status))
            appendLine(getString(R.string.studio_diagnostics_encoder, snapshot.encoderBackend
                ?: getString(R.string.studio_diagnostics_encoder_idle)))
            snapshot.error?.let { appendLine(getString(R.string.studio_diagnostics_error, it)) }
            appendLine()
            appendLine(getString(R.string.studio_diagnostics_recent))
            val recent = Diagnostics.recent()
            if (recent.isEmpty()) appendLine(getString(R.string.studio_diagnostics_empty))
            recent.forEach { appendLine(it) }
        }
        val content = android.widget.ScrollView(this).apply {
            addView(label(BODY_SIZE, INK).apply {
                text = report
                setTextIsSelectable(true)
                setPadding(dp(24), dp(12), dp(24), dp(12))
            })
        }
        android.app.AlertDialog.Builder(this)
            .setTitle(R.string.studio_diagnostics)
            .setView(content)
            .setPositiveButton(R.string.studio_close, null)
            .setNeutralButton(R.string.studio_copy_diagnostics, null)
            .show().also { dialog ->
                dialog.getButton(android.app.AlertDialog.BUTTON_NEUTRAL).setOnClickListener {
                    getSystemService(ClipboardManager::class.java).setPrimaryClip(
                        ClipData.newPlainText(getString(R.string.studio_diagnostics), report),
                    )
                    if (Build.VERSION.SDK_INT < 33) {
                        android.widget.Toast.makeText(this, R.string.studio_copied, android.widget.Toast.LENGTH_SHORT).show()
                    }
                }
            }
    }

    private fun buildViewfinder() = FrameLayout(this).apply {
        background = shape(STUDIO_BG, 14)
        foreground = shape(Color.TRANSPARENT, 14, STUDIO_BORDER)
        clipToOutline = true
        preview = TextureView(this@MainActivity).apply {
            isOpaque = false
            surfaceTextureListener = this@MainActivity
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        addView(preview, FrameLayout.LayoutParams(-1, -1))
        previewEmpty = LinearLayout(this@MainActivity).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(STUDIO_BG)
            setPadding(dp(16), 0, dp(16), 0)
        }
        previewTitle = label(BODY_SIZE, INK).apply {
            gravity = Gravity.CENTER
            typeface = semibold()
        }
        previewHint = label(LABEL_SIZE, MUTED, R.string.studio_preview_hint).apply {
            gravity = Gravity.CENTER
            maxWidth = dp(260)
        }
        previewEmpty.addView(previewTitle)
        previewEmpty.addView(previewHint, LinearLayout.LayoutParams(-2, -2).apply { topMargin = dp(4) })
        previewGuide = action(R.string.studio_how_to_connect) { showSetupGuide() }.apply {
            setPadding(dp(12), 0, dp(12), 0)
        }
        previewEmpty.addView(previewGuide, LinearLayout.LayoutParams(-2, -2).apply { topMargin = dp(8) })
        addView(previewEmpty, FrameLayout.LayoutParams(-1, -1))
    }

    private fun buildMetadata() = row().apply {
        setPadding(dp(16), dp(8), dp(16), dp(8))
        lensLabel = label(LABEL_SIZE, MUTED)
        formatLabel = label(LABEL_SIZE, MUTED).apply {
            gravity = Gravity.END
            fontFeatureSettings = "tnum"
        }
        addView(lensLabel, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(8) })
        addView(formatLabel)
    }

    private fun buildDock(landscape: Boolean) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(16), dp(16), dp(16), dp(16))
        setBackgroundColor(STUDIO_SURFACE)
        foreground = topDivider(STUDIO_BORDER)

        startStop = action(R.string.studio_start_camera, primary = true) {
            if (state.running) stopStreaming() else askForCamera()
        }
        flip = action(R.string.studio_flip, icon = R.drawable.ic_flip_lens) { binder?.flipCamera() }
        blackoutButton = action(R.string.studio_blackout, icon = R.drawable.ic_blackout) { binder?.toggleBlackout() }

        if (landscape) {
            addView(startStop, block(0, 48))
            addView(row().apply {
                addView(flip, LinearLayout.LayoutParams(0, dp(48), 1f).apply { marginEnd = dp(6) })
                addView(blackoutButton, LinearLayout.LayoutParams(0, dp(48), 1f))
            }, block(8))
        } else {
            addView(row().apply {
                addView(flip, LinearLayout.LayoutParams(0, dp(52), 1f).apply { marginEnd = dp(8) })
                addView(startStop, LinearLayout.LayoutParams(0, dp(52), 1.4f).apply { marginEnd = dp(8) })
                addView(blackoutButton, LinearLayout.LayoutParams(0, dp(52), 1f))
            }, block(0))
        }
        addView(buildConnectionFooter(), block(12))
    }

    private fun buildConnectionFooter() = row().apply {
        foreground = topDivider(STUDIO_RAISED)
        setPadding(0, dp(10), 0, 0)
        addressControl = LinearLayout(this@MainActivity).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(48)
            background = RippleDrawable(ColorStateList.valueOf(0x26FFFFFF), null, shape(ON_FILL, 8))
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            setOnClickListener { copyAddress() }
        }
        address = label(BODY_SIZE, INK).apply { fontFeatureSettings = "tnum" }
        addressControl.addView(address)
        addressControl.addView(label(LABEL_SIZE, MUTED, R.string.studio_wifi_address))
        addView(addressControl, LinearLayout.LayoutParams(0, -2, 1f).apply { marginEnd = dp(12) })
        qrButton = action(R.string.studio_qr, icon = R.drawable.ic_qr, radius = 8) {
            if (qrDialog == null) showQrSheet() else qrDialog?.dismiss()
        }.apply {
            contentDescription = getString(R.string.studio_show_qr)
            setPadding(dp(10), 0, dp(10), 0)
        }
        addView(qrButton, LinearLayout.LayoutParams(-2, dp(48)))
    }

    private fun topDivider(color: Int) = LayerDrawable(arrayOf(ColorDrawable(color))).apply {
        setLayerGravity(0, Gravity.TOP or Gravity.FILL_HORIZONTAL)
        setLayerHeight(0, dp(1))
    }

    private fun render(next: StreamService.State) {
        if (next.running != state.running) {
            startStop.setText(if (next.running) R.string.studio_stop else R.string.studio_start_camera)
            startStop.background = actionBackground(if (next.running) DANGER else PRIMARY)
        }
        state = next
        if (next.running || next.error != null) startPending = false
        startStop.setAvailable(!startPending)
        flip.setAvailable(next.running && !next.changing && next.canFlip)
        blackoutButton.setAvailable(next.running && !next.changing)
        previewTitle.setText(when {
            startPending || next.changing -> R.string.studio_opening_camera
            !next.running -> R.string.studio_camera_ready
            else -> R.string.studio_preview_unavailable
        })
        val showSetup = !next.running && !next.changing && !startPending
        previewHint.visibility = if (showSetup) View.VISIBLE else View.GONE
        previewGuide.visibility = previewHint.visibility
        previewEmpty.visibility = if (next.previewSize == null) View.VISIBLE else View.GONE
        lensLabel.text = when (val lens = next.lensLabel) {
            "Back Wide" -> getString(R.string.studio_back_wide)
            null -> getString(R.string.studio_no_lens)
            else -> lens
        }
        formatLabel.text = next.format?.let {
            val aspect = when {
                it.width * 9 == it.height * 16 -> "16:9"
                it.width * 16 == it.height * 9 -> "9:16"
                it.width == it.height -> "1:1"
                else -> null
            }
            val format = getString(R.string.studio_format, it.width, it.height, it.fps)
            if (aspect == null) format else getString(R.string.studio_format_aspect, format, aspect)
        }
            ?: if (next.running) getString(R.string.studio_format_pending) else ""
        message.text = next.error.orEmpty()
        message.visibility = if (next.error == null) View.GONE else View.VISIBLE
        statusText.text = when {
            next.error != null -> getString(R.string.studio_error)
            startPending || next.changing -> getString(R.string.studio_starting)
            else -> next.status
        }
        statusDot.setColor(when {
            next.error != null -> DANGER
            next.connected -> ACCENT
            next.running -> PRIMARY
            else -> MUTED
        })
        showBlackout(next.blackout)
        orientPreview()
    }

    private fun showAddress() {
        val ip = networks[connectivity.activeNetwork] ?: networks.values.firstOrNull()
        val endpoint = ip?.let { "$it:${Protocol.PORT}" }
        if (endpoint == wifiEndpoint) return
        wifiEndpoint = endpoint
        qrDialog?.dismiss()
        address.removeCallbacks(restoreAddress)
        renderAddress()
    }

    private fun renderAddress(copied: Boolean = false) {
        val endpoint = wifiEndpoint
        address.text = when {
            copied -> getString(R.string.studio_copied)
            endpoint != null -> endpoint
            else -> getString(R.string.studio_no_lan)
        }
        addressControl.contentDescription = when {
            copied -> getString(R.string.studio_copied)
            endpoint != null -> getString(R.string.studio_copy_address, endpoint)
            else -> null
        }
        addressControl.isClickable = endpoint != null
        addressControl.isFocusable = endpoint != null
        qrButton.setAvailable(endpoint != null)
    }

    private fun copyAddress() {
        val endpoint = wifiEndpoint ?: return
        getSystemService(ClipboardManager::class.java).setPrimaryClip(
            ClipData.newPlainText(getString(R.string.studio_wifi_address), endpoint),
        )
        address.removeCallbacks(restoreAddress)
        renderAddress(copied = true)
        address.postDelayed(restoreAddress, 1500)
    }

    private fun showQrSheet() {
        val endpoint = wifiEndpoint ?: return
        val dialog = Dialog(this).apply { requestWindowFeature(Window.FEATURE_NO_TITLE) }
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(16), dp(16), dp(16), dp(16))
            background = shape(STUDIO_SURFACE, 12, STUDIO_BORDER)
            addView(QrView(this@MainActivity, endpoint).apply {
                background = shape(ON_FILL, 8)
                clipToOutline = true
            }, LinearLayout.LayoutParams(dp(180), dp(180)))
            addView(label(BODY_SIZE, INK).apply {
                text = endpoint
                gravity = Gravity.CENTER
                fontFeatureSettings = "tnum"
            }, block(12))
            addView(action(R.string.studio_close) { dialog.dismiss() }, block(12, 48))
        }
        dialog.setContentView(ScrollView(this).apply { addView(panel) })
        dialog.setCanceledOnTouchOutside(true)
        dialog.setOnDismissListener { if (qrDialog === dialog) qrDialog = null }
        dialog.window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            setGravity(Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL)
            addFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
            setDimAmount(0.64f)
        }
        qrDialog = dialog
        dialog.show()
        dialog.window?.setLayout(minOf(resources.displayMetrics.widthPixels - dp(24), dp(420)), -2)
    }

    private fun showBlackout(enabled: Boolean) {
        if (enabled == blackedOut) return
        blackedOut = enabled
        if (enabled) {
            qrDialog?.dismiss()
            previousBrightness = window.attributes.screenBrightness
        }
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
    private fun configureWindow() {
        window.statusBarColor = Color.TRANSPARENT
        window.navigationBarColor = Color.TRANSPARENT
        if (Build.VERSION.SDK_INT >= 29) window.isNavigationBarContrastEnforced = false
        if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
    }

    @Suppress("DEPRECATION")
    private fun applyStudioInsets(insets: WindowInsets, dock: LinearLayout, landscape: Boolean) {
        val bottom: Int
        if (Build.VERSION.SDK_INT >= 30) {
            val safe = insets.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            content.setPadding(safe.left, safe.top, safe.right, 0)
            bottom = safe.bottom
        } else {
            var left = insets.stableInsetLeft
            var top = insets.stableInsetTop
            var right = insets.stableInsetRight
            var legacyBottom = insets.stableInsetBottom
            if (Build.VERSION.SDK_INT >= 28) {
                insets.displayCutout?.let { cutout ->
                    left = maxOf(left, cutout.safeInsetLeft)
                    top = maxOf(top, cutout.safeInsetTop)
                    right = maxOf(right, cutout.safeInsetRight)
                    legacyBottom = maxOf(legacyBottom, cutout.safeInsetBottom)
                }
            }
            content.setPadding(left, top, right, 0)
            bottom = legacyBottom
        }
        if (landscape) content.setPadding(content.paddingLeft, content.paddingTop, content.paddingRight, bottom)
        dock.setPadding(dp(16), dp(12), dp(16), dp(12) + if (landscape) 0 else bottom)
    }

    @Suppress("DEPRECATION")
    private fun setSystemBars(hidden: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (hidden) hide(WindowInsets.Type.systemBars()) else show(WindowInsets.Type.systemBars())
            }
        } else {
            val layout = View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            val visibility = if (hidden) {
                View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            } else 0
            window.decorView.systemUiVisibility = layout or visibility
        }
    }

    @Deprecated("Use the system back gesture callback when targeting newer Android versions")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (blackedOut) binder?.toggleBlackout() else super.onBackPressed()
    }

    private fun askForCamera() {
        val needed = mutableListOf<String>()
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            needed += Manifest.permission.CAMERA
        }
        val preferences = getPreferences(MODE_PRIVATE)
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED &&
            !preferences.getBoolean("asked_for_microphone", false)
        ) {
            preferences.edit().putBoolean("asked_for_microphone", true).apply()
            needed += Manifest.permission.RECORD_AUDIO
        }
        if (needed.isEmpty()) {
            askForNotifications()
        } else {
            requestPermissions(needed.toTypedArray(), CAMERA_PERMISSION)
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
            CAMERA_PERMISSION -> {
                val camera = permissions.indexOf(Manifest.permission.CAMERA)
                val granted = camera < 0 || results.getOrNull(camera) == PackageManager.PERMISSION_GRANTED
                if (granted) {
                    askForNotifications()
                } else {
                    render(state.copy(error = getString(R.string.studio_camera_permission)))
                }
            }
            NOTIFICATION_PERMISSION -> if (results.isNotEmpty()) startStreaming()
        }
    }

    private fun startStreaming() {
        try {
            startPending = true
            render(state.copy(error = null))
            val displayRotation = preview.display?.rotation ?: Surface.ROTATION_0
            startForegroundService(Intent(this, StreamService::class.java)
                .setAction(StreamService.ACTION_START)
                .putExtra(StreamService.EXTRA_DISPLAY_ROTATION, displayRotation * 90))
        } catch (error: RuntimeException) {
            startPending = false
            render(state.copy(error = error.message ?: getString(R.string.studio_start_failed)))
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

    private fun orientPreview() {
        val size = state.previewSize ?: return
        val width = preview.width
        val height = preview.height
        if (width == 0 || height == 0) return
        val display = preview.display ?: return
        val displayDegrees = when (display.rotation) {
            Surface.ROTATION_90 -> -90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 90
            else -> 0
        }
        preview.setTransform(Matrix().apply {
            setValues(previewTransform(width, height, size.width, size.height, state.sensorOrientation, displayDegrees))
        })
    }

    private fun label(size: Float, color: Int, title: Int = 0) = TextView(this).apply {
        if (title != 0) setText(title)
        textSize = size
        setTextColor(color)
        if (size == LABEL_SIZE) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }

    private fun action(
        title: Int,
        primary: Boolean = false,
        icon: Int = 0,
        radius: Int = 10,
        click: () -> Unit,
    ) = Button(this).apply {
        setText(title)
        if (icon != 0) {
            val caption = getString(title)
            val glyph = requireNotNull(getDrawable(icon)).apply {
                setBounds(0, 0, dp(18), dp(18))
            }
            val alignment = if (Build.VERSION.SDK_INT >= 29) ImageSpan.ALIGN_CENTER else ImageSpan.ALIGN_BOTTOM
            text = SpannableString("\uFFFC\u2002$caption").apply {
                setSpan(ImageSpan(glyph, alignment), 0, 1, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
            contentDescription = caption
        }
        isAllCaps = false
        textSize = BODY_SIZE
        letterSpacing = 0f
        typeface = if (primary) semibold() else Typeface.create("sans-serif-medium", Typeface.NORMAL)
        minHeight = 0
        minimumHeight = dp(48)
        minWidth = 0
        minimumWidth = 0
        setPadding(0, 0, 0, 0)
        gravity = Gravity.CENTER
        stateListAnimator = null
        background = actionBackground(if (primary) PRIMARY else STUDIO_RAISED, radius)
        setTextColor(if (primary) ON_FILL else INK)
        setOnClickListener { click() }
    }

    private fun actionBackground(fill: Int, radius: Int = 10): RippleDrawable {
        val base = shape(fill, radius)
        val neutral = fill != PRIMARY && fill != DANGER
        val border = if (fill == STUDIO_RAISED) STUDIO_BORDER else Color.TRANSPARENT
        val focus = if (neutral) PRIMARY else ON_FILL
        val hover = if (fill == PRIMARY) PRIMARY_HOVER else focus
        base.setStroke(dp(1), ColorStateList(
            arrayOf(intArrayOf(android.R.attr.state_focused), intArrayOf(android.R.attr.state_hovered), intArrayOf()),
            intArrayOf(focus, hover, border),
        ))
        val rippleColor = if (neutral) 0x26FFFFFF else 0x26000000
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
            textSize = LABEL_SIZE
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
            contentDescription = context.getString(R.string.studio_blackout_description)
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

    private class QrView(context: Context, endpoint: String) : View(context) {
        private val paint = Paint().apply { color = Color.BLACK }
        private val modules = LanQr.encode(endpoint)

        init {
            contentDescription = context.getString(R.string.studio_qr_description, endpoint)
        }

        override fun onDraw(canvas: Canvas) {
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
