package org.openiptv.player

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.ui.platform.LocalContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.syncDefaults
import kotlin.coroutines.resume
import kotlinx.coroutines.withTimeoutOrNull

/** `url` is the hub's address behind a reverse proxy, as its admin set it (#99), or empty. */
internal data class FoundServer(val name: String, val host: String, val port: UShort, val url: String = "")

/**
 * Sync Hubs on this network that this TV can actually reach. A computer can announce
 * several addresses, and some may be cut off: Wi-Fi networks often keep Wi-Fi devices apart.
 */
@Composable
internal fun rememberSyncServers(store: PlaylistStore): SnapshotStateList<FoundServer> {
    val context = LocalContext.current
    val servers = remember { mutableStateListOf<FoundServer>() }
    val announced = remember { Channel<NsdServiceInfo>(Channel.UNLIMITED) }

    DisposableEffect(Unit) {
        val manager = context.getSystemService(Context.NSD_SERVICE) as NsdManager
        val listener = object : NsdManager.DiscoveryListener {
            override fun onServiceFound(service: NsdServiceInfo) {
                announced.trySend(service)
            }
            override fun onServiceLost(service: NsdServiceInfo) {
                servers.removeAll { it.name == service.serviceName }
            }
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        }
        manager.discoverServices(syncDefaults().service, NsdManager.PROTOCOL_DNS_SD, listener)
        onDispose { manager.stopServiceDiscovery(listener) }
    }

    LaunchedEffect(Unit) {
        val manager = context.getSystemService(Context.NSD_SERVICE) as NsdManager
        // Older Android resolves only one service at a time, so these wait in line.
        for (service in announced) {
            val resolved = manager.resolved(service) ?: continue
            val port = resolved.port.toUShort()
            val url = resolved.attributes["url"]?.let { String(it, Charsets.UTF_8) }.orEmpty()
            for (host in resolved.addresses()) {
                val name = withContext(Dispatchers.IO) { store.syncServerName(host, port) } ?: continue
                val found = FoundServer(name, host, port, url)
                if (found !in servers) servers.add(found)
            }
        }
    }
    return servers
}

/**
 * The addresses Sync Hubs announce on this network, gathered for `seconds`, for finding the
 * paired hub after its address changes. Unchecked: the store proves which, if any, is it.
 */
internal suspend fun findSyncHubs(context: Context, seconds: Long = 4): List<Pair<String, UShort>> {
    val manager = context.getSystemService(Context.NSD_SERVICE) as NsdManager
    val announced = Channel<NsdServiceInfo>(Channel.UNLIMITED)
    val listener = object : NsdManager.DiscoveryListener {
        override fun onServiceFound(service: NsdServiceInfo) {
            announced.trySend(service)
        }
        override fun onServiceLost(service: NsdServiceInfo) {}
        override fun onDiscoveryStarted(serviceType: String) {}
        override fun onDiscoveryStopped(serviceType: String) {}
        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
    }
    val found = mutableListOf<Pair<String, UShort>>()
    try {
        manager.discoverServices(syncDefaults().service, NsdManager.PROTOCOL_DNS_SD, listener)
    } catch (_: IllegalArgumentException) {
        return found
    }
    try {
        withTimeoutOrNull(seconds * 1000) {
            for (service in announced) {
                val resolved = manager.resolved(service) ?: continue
                resolved.addresses().forEach { host ->
                    val address = host to resolved.port.toUShort()
                    if (address !in found) found.add(address)
                }
            }
        }
    } finally {
        runCatching { manager.stopServiceDiscovery(listener) }
    }
    return found
}

private suspend fun NsdManager.resolved(service: NsdServiceInfo): NsdServiceInfo? =
    suspendCancellableCoroutine { waiting ->
        @Suppress("DEPRECATION")
        resolveService(
            service,
            object : NsdManager.ResolveListener {
                override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) = waiting.resume(null)
                override fun onServiceResolved(info: NsdServiceInfo) = waiting.resume(info)
            },
        )
    }

private fun NsdServiceInfo.addresses(): List<String> {
    val all = if (Build.VERSION.SDK_INT >= 34) {
        hostAddresses
    } else {
        @Suppress("DEPRECATION")
        listOfNotNull(host)
    }
    return all.filterIsInstance<java.net.Inet4Address>().mapNotNull { it.hostAddress }
}
