package com.airrelay.android.platform

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.util.Log
import java.net.Inet4Address
import java.net.InetAddress
import java.nio.charset.StandardCharsets
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/**
 * Native Android mDNS-SD (`NsdManager`) broadcaster and browser for `_airrelay._udp`.
 * Feeds discovered LAN peers into the shared Rust `relay-protocol` TXT parser.
 *
 * On Android 14+ (API 34+), keeps `ServiceInfoCallback` registered across incremental
 * `onServiceUpdated` deliveries so multi-packet mDNS responders (such as Windows `mdns-sd`,
 * which often delivers SRV/TXT before A/AAAA records) resolve reliably.
 */
class NsdDiscoveryService(
    context: Context,
    private val onPeerResolved: (hostIp: String, port: Int, txtRecords: Map<String, String>) -> Unit,
    private val onPeerLost: (deviceId: String) -> Unit
) {
    private val appContext = context.applicationContext
    private val nsdManager = appContext.getSystemService(Context.NSD_SERVICE) as? NsdManager
    private val wifiManager = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
    private val resolveExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "airrelay-nsd-resolve").apply { isDaemon = true }
    }

    private var multicastLock: WifiManager.MulticastLock? = null
    private var registrationListener: NsdManager.RegistrationListener? = null
    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private val serviceNameToDeviceId = ConcurrentHashMap<String, String>()
    private val resolvedIpv4ByDeviceId = ConcurrentHashMap<String, String>()
    private val activeInfoCallbacks = ConcurrentHashMap<String, Any>()

    @Synchronized
    fun start(
        serviceType: String,
        serviceName: String,
        port: Int,
        txtRecords: Map<String, String>
    ) {
        stop()
        val manager = nsdManager ?: return
        acquireMulticastLock()

        val normalizedType = normalizeServiceType(serviceType)
        registerService(manager, normalizedType, serviceName, port, txtRecords)
        startDiscovery(manager, normalizedType)
    }

    @Synchronized
    fun stop() {
        val manager = nsdManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE && manager != null) {
            activeInfoCallbacks.values.forEach { cb ->
                (cb as? NsdManager.ServiceInfoCallback)?.let { callback ->
                    runCatching { manager.unregisterServiceInfoCallback(callback) }
                }
            }
        }
        activeInfoCallbacks.clear()

        discoveryListener?.let { listener ->
            runCatching { manager?.stopServiceDiscovery(listener) }
        }
        discoveryListener = null

        registrationListener?.let { listener ->
            runCatching { manager?.unregisterService(listener) }
        }
        registrationListener = null
        serviceNameToDeviceId.clear()
        resolvedIpv4ByDeviceId.clear()
        releaseMulticastLock()
    }

    private fun normalizeServiceType(raw: String): String {
        val trimmed = raw.trim().removeSuffix(".local.").removeSuffix(".")
        return if (trimmed.isEmpty()) "_airrelay._udp." else "$trimmed."
    }

    private fun registerService(
        manager: NsdManager,
        serviceType: String,
        serviceName: String,
        port: Int,
        txtRecords: Map<String, String>
    ) {
        val info = NsdServiceInfo().apply {
            this.serviceName = serviceName.ifBlank { "AirRelay Android" }
            this.serviceType = serviceType
            this.port = port
            txtRecords.forEach { (k, v) ->
                setAttribute(k, v)
            }
        }
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) = Unit
            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                Log.w(TAG, "NSD registration failed: code=$errorCode")
            }

            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = Unit
        }
        registrationListener = listener
        runCatching {
            manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        }
    }

    private fun startDiscovery(manager: NsdManager, serviceType: String) {
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) = Unit
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.w(TAG, "NSD start discovery failed: code=$errorCode")
                runCatching { manager.stopServiceDiscovery(this) }
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                runCatching { manager.stopServiceDiscovery(this) }
            }

            override fun onDiscoveryStopped(serviceType: String) = Unit

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                Log.d(TAG, "NSD found service: ${serviceInfo.serviceName}")
                resolveService(manager, serviceInfo)
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                val name = serviceInfo.serviceName
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    (activeInfoCallbacks.remove(name) as? NsdManager.ServiceInfoCallback)?.let { cb ->
                        runCatching { manager.unregisterServiceInfoCallback(cb) }
                    }
                }
                val deviceId = serviceNameToDeviceId.remove(name)
                if (deviceId != null) {
                    onPeerLost(deviceId)
                }
            }
        }
        discoveryListener = listener
        runCatching {
            manager.discoverServices(serviceType, NsdManager.PROTOCOL_DNS_SD, listener)
        }
    }

    private fun resolveService(manager: NsdManager, serviceInfo: NsdServiceInfo) {
        val key = serviceInfo.serviceName
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            if (activeInfoCallbacks.containsKey(key)) return
            val callback = object : NsdManager.ServiceInfoCallback {
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                    activeInfoCallbacks.remove(key)
                    Log.w(TAG, "ServiceInfoCallback registration failed for $key: code=$errorCode")
                }

                override fun onServiceUpdated(info: NsdServiceInfo) {
                    handleResolved(info)
                }

                override fun onServiceLost() {
                    activeInfoCallbacks.remove(key)
                    val deviceId = serviceNameToDeviceId.remove(key)
                    if (deviceId != null) {
                        onPeerLost(deviceId)
                    }
                }

                override fun onServiceInfoCallbackUnregistered() {
                    activeInfoCallbacks.remove(key)
                }
            }
            activeInfoCallbacks[key] = callback
            runCatching {
                manager.registerServiceInfoCallback(serviceInfo, resolveExecutor, callback)
            }.onFailure {
                activeInfoCallbacks.remove(key)
            }
        } else {
            resolveExecutor.execute {
                @Suppress("DEPRECATION")
                runCatching {
                    manager.resolveService(
                        serviceInfo,
                        object : NsdManager.ResolveListener {
                            override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {
                                Log.w(TAG, "resolveService failed for ${info.serviceName}: code=$errorCode")
                            }

                            override fun onServiceResolved(info: NsdServiceInfo) {
                                handleResolved(info)
                            }
                        }
                    )
                }
            }
        }
    }

    private fun handleResolved(info: NsdServiceInfo): Boolean {
        val hostAddress = pickPreferredIpv4(info) ?: return false
        val port = info.port
        if (port <= 0) return false

        val txt = mutableMapOf<String, String>()
        info.attributes.forEach { (key, value) ->
            if (value != null) {
                txt[key] = String(value, StandardCharsets.UTF_8)
            }
        }
        val deviceId = txt["id"]?.takeIf { it.isNotBlank() } ?: return false
        serviceNameToDeviceId[info.serviceName] = deviceId

        val isIpv4 = !hostAddress.contains(':')
        val effectiveHost = if (isIpv4) {
            resolvedIpv4ByDeviceId[deviceId] = hostAddress
            hostAddress
        } else {
            resolvedIpv4ByDeviceId[deviceId] ?: hostAddress
        }

        Log.d(TAG, "NSD resolved ${info.serviceName} -> $effectiveHost:$port (kind=${txt["kind"]})")
        onPeerResolved(effectiveHost, port, txt)
        return true
    }

    private fun isUsableAddress(addr: InetAddress): Boolean {
        return !addr.isLoopbackAddress &&
            !addr.isLinkLocalAddress &&
            !addr.isMulticastAddress &&
            !addr.isAnyLocalAddress
    }

    /**
     * Strips Android's IPv6 `%zone` scope suffix (e.g. `fd00::1%wlan0` -> `fd00::1`)
     * so Rust's `IpAddr::from_str` parses the address cleanly.
     */
    private fun sanitizeHostAddress(addr: InetAddress): String? {
        val raw = addr.hostAddress?.trim().orEmpty()
        if (raw.isEmpty()) return null
        val cleaned = raw.substringBefore('%').trim('[', ']').trim()
        return cleaned.takeIf { it.isNotEmpty() }
    }

    private fun pickPreferredIpv4(info: NsdServiceInfo): String? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val usable = info.hostAddresses.filter(::isUsableAddress)
            val v4List = usable.filterIsInstance<Inet4Address>()
            // Prefer 192.168.x.x LAN addresses over virtual WSL/Hyper-V 172.x/10.x interfaces when multiple exist.
            val preferredV4 = v4List.firstOrNull { sanitizeHostAddress(it)?.startsWith("192.168.") == true }
                ?: v4List.firstOrNull { it.isSiteLocalAddress }
                ?: v4List.firstOrNull()
            if (preferredV4 != null) return sanitizeHostAddress(preferredV4)

            val fallback = usable.firstOrNull()
            return fallback?.let(::sanitizeHostAddress)
        }
        @Suppress("DEPRECATION")
        return info.host?.takeIf(::isUsableAddress)?.let(::sanitizeHostAddress)
    }

    private fun acquireMulticastLock() {
        runCatching {
            val lock = wifiManager?.createMulticastLock("airrelay-nsd")?.apply {
                setReferenceCounted(false)
                acquire()
            }
            multicastLock = lock
        }
    }

    private fun releaseMulticastLock() {
        runCatching {
            multicastLock?.let { if (it.isHeld) it.release() }
        }
        multicastLock = null
    }

    companion object {
        private const val TAG = "AirRelayNsd"
    }
}
