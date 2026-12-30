package app.sounder.deck.discovery

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import androidx.annotation.RequiresApi
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import java.util.ArrayDeque

/**
 * mDNS discovery of Sounder desktops via [NsdManager]. Collecting [servers] runs discovery; cancelling the
 * collection stops it. Resolution uses `registerServiceInfoCallback` on Android 14+ (live address updates)
 * and a serialized `resolveService` queue below (the legacy API allows one resolve at a time).
 */
class NsdDiscovery(context: Context) {
    private val appContext = context.applicationContext

    /** Live list of discovered servers (sorted by name). Never fails; errors just yield what was found. */
    fun servers(): Flow<List<DiscoveredServer>> = callbackFlow {
        val nsd = appContext.getSystemService(NsdManager::class.java)
        if (nsd == null) {
            trySend(emptyList())
            awaitClose()
            return@callbackFlow
        }
        val multicast = acquireMulticastLock()
        val lock = Any()
        var found = emptyList<DiscoveredServer>()
        var closed = false

        fun publish(update: (List<DiscoveredServer>) -> List<DiscoveredServer>) {
            synchronized(lock) {
                if (closed) return
                found = update(found)
                trySend(found)
            }
        }

        val resolver: Resolver = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            CallbackResolver(nsd, ::publish)
        } else {
            LegacyResolver(nsd, ::publish)
        }

        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) = Unit
            override fun onDiscoveryStopped(serviceType: String) = Unit
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                trySend(emptyList())
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                synchronized(lock) { if (closed) return }
                resolver.resolve(serviceInfo)
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                val name = serviceInfo.serviceName ?: return
                resolver.forget(name)
                publish { DiscoveryRecords.remove(it, name) }
            }
        }

        trySend(emptyList())
        val started = try {
            nsd.discoverServices(DiscoveryRecords.SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
            true
        } catch (_: IllegalArgumentException) {
            false
        } catch (_: SecurityException) {
            false
        }

        awaitClose {
            synchronized(lock) { closed = true }
            if (started) {
                try {
                    nsd.stopServiceDiscovery(listener)
                } catch (_: IllegalArgumentException) {
                }
            }
            resolver.close()
            try {
                multicast?.release()
            } catch (_: RuntimeException) {
            }
        }
    }.distinctUntilChanged()

    private fun acquireMulticastLock(): WifiManager.MulticastLock? = try {
        appContext.getSystemService(WifiManager::class.java)?.createMulticastLock("sounder-discovery")?.apply {
            setReferenceCounted(false)
            acquire()
        }
    } catch (_: SecurityException) {
        null
    } catch (_: RuntimeException) {
        null
    }

    private interface Resolver {
        fun resolve(info: NsdServiceInfo)
        fun forget(serviceName: String)
        fun close()
    }

    /**
     * Android 14+: one live ServiceInfoCallback per service.
     *
     * Callbacks run directly on NsdManager's own handler thread (like the discovery listener). NsdManager keeps
     * dispatching to the executor after `unregisterServiceInfoCallback` returns (`onServiceInfoCallbackUnregistered`
     * arrives asynchronously), so an executor that is shut down when discovery stops makes NsdManager's thread
     * throw `RejectedExecutionException` and kills the app. A direct executor has no lifetime to get wrong.
     */
    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private class CallbackResolver(
        private val nsd: NsdManager,
        private val publish: ((List<DiscoveredServer>) -> List<DiscoveredServer>) -> Unit,
    ) : Resolver {
        private val executor = java.util.concurrent.Executor { it.run() }
        private val callbacks = HashMap<String, NsdManager.ServiceInfoCallback>()

        override fun resolve(info: NsdServiceInfo) {
            val name = info.serviceName ?: return
            val cb = object : NsdManager.ServiceInfoCallback {
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                    synchronized(callbacks) { callbacks.remove(name) }
                }

                override fun onServiceUpdated(serviceInfo: NsdServiceInfo) {
                    val server = DiscoveryRecords.fromResolved(
                        serviceName = name,
                        port = serviceInfo.port,
                        addresses = serviceInfo.hostAddresses,
                        attributes = serviceInfo.attributes,
                    ) ?: return
                    publish { DiscoveryRecords.upsert(it, server) }
                }

                override fun onServiceLost() {
                    publish { DiscoveryRecords.remove(it, name) }
                }

                override fun onServiceInfoCallbackUnregistered() = Unit
            }
            synchronized(callbacks) {
                if (name in callbacks) return
                callbacks[name] = cb
            }
            try {
                nsd.registerServiceInfoCallback(info, executor, cb)
            } catch (_: IllegalArgumentException) {
                synchronized(callbacks) { callbacks.remove(name) }
            }
        }

        override fun forget(serviceName: String) {
            val cb = synchronized(callbacks) { callbacks.remove(serviceName) } ?: return
            unregister(cb)
        }

        override fun close() {
            val all = synchronized(callbacks) { callbacks.values.toList().also { callbacks.clear() } }
            all.forEach(::unregister)
        }

        private fun unregister(cb: NsdManager.ServiceInfoCallback) {
            try {
                nsd.unregisterServiceInfoCallback(cb)
            } catch (_: IllegalArgumentException) {
            }
        }
    }

    /** Android 8–13: `resolveService` allows one resolution at a time, so services are queued. */
    @Suppress("DEPRECATION")
    private class LegacyResolver(
        private val nsd: NsdManager,
        private val publish: ((List<DiscoveredServer>) -> List<DiscoveredServer>) -> Unit,
    ) : Resolver {
        private val queue = ArrayDeque<NsdServiceInfo>()
        private var busy = false
        private var closed = false

        override fun resolve(info: NsdServiceInfo) {
            synchronized(this) {
                if (closed || queue.any { it.serviceName == info.serviceName }) return
                queue.add(info)
            }
            next()
        }

        override fun forget(serviceName: String) {
            synchronized(this) { queue.removeAll { it.serviceName == serviceName } }
        }

        override fun close() {
            synchronized(this) {
                closed = true
                queue.clear()
            }
        }

        private fun next() {
            val info = synchronized(this) {
                if (busy || closed) return
                queue.poll()?.also { busy = true } ?: return
            }
            val listener = object : NsdManager.ResolveListener {
                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = done()

                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    val server = DiscoveryRecords.fromResolved(
                        serviceName = info.serviceName.orEmpty(),
                        port = serviceInfo.port,
                        addresses = listOfNotNull(serviceInfo.host),
                        attributes = serviceInfo.attributes.orEmpty(),
                    )
                    if (server != null) publish { DiscoveryRecords.upsert(it, server) }
                    done()
                }
            }
            try {
                nsd.resolveService(info, listener)
            } catch (_: IllegalArgumentException) {
                done()
            }
        }

        private fun done() {
            synchronized(this) { busy = false }
            next()
        }
    }
}
