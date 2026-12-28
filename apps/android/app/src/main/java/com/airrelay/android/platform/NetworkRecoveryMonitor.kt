package com.airrelay.android.platform

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest

/**
 * Watches local network availability (Wi-Fi / Ethernet / USB tethering) so AirRelay can refresh
 * NSD discovery and recover cleanly after transient disconnects.
 */
class NetworkRecoveryMonitor(
    context: Context,
    private val onNetworkAvailable: () -> Unit,
    private val onNetworkLost: () -> Unit
) {
    private val connectivityManager =
        context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
    private var registered = false

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            onNetworkAvailable()
        }

        override fun onLost(network: Network) {
            onNetworkLost()
        }
    }

    @Synchronized
    fun start() {
        if (registered) return
        val cm = connectivityManager ?: return
        val request = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .addTransportType(NetworkCapabilities.TRANSPORT_USB)
            .build()
        runCatching {
            cm.registerNetworkCallback(request, callback)
            registered = true
        }
    }

    @Synchronized
    fun stop() {
        if (!registered) return
        val cm = connectivityManager ?: return
        runCatching { cm.unregisterNetworkCallback(callback) }
        registered = false
    }
}
