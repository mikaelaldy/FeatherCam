package com.feathercam

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log

internal class DiscoveryManager(context: Context) {
    private val manager = context.getSystemService(NsdManager::class.java)
    private var listener: NsdManager.RegistrationListener? = null

    fun start() {
        val service = NsdServiceInfo().apply {
            serviceName = "FeatherCam ${Build.MODEL.take(16)}"
            serviceType = "_feathercam._tcp."
            port = Protocol.PORT
            setAttribute("model", Build.MODEL.take(60))
        }
        val registration = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) = Unit
            override fun onServiceUnregistered(info: NsdServiceInfo) = Unit
            override fun onRegistrationFailed(info: NsdServiceInfo, error: Int) {
                Log.w("FeatherCam", "mDNS registration failed ($error)")
                Diagnostics.record("Wi-Fi discovery registration failed ($error)")
            }
            override fun onUnregistrationFailed(info: NsdServiceInfo, error: Int) {
                Log.w("FeatherCam", "mDNS unregistration failed ($error)")
            }
        }
        listener = registration
        runCatching { manager.registerService(service, NsdManager.PROTOCOL_DNS_SD, registration) }
            .onFailure {
                Log.w("FeatherCam", "Could not start mDNS discovery", it)
                Diagnostics.record("Could not start Wi-Fi discovery", it)
            }
    }

    fun close() {
        val registration = listener ?: return
        listener = null
        runCatching { manager.unregisterService(registration) }
    }
}
