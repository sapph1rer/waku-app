package dev.waku.app

import android.content.Context
import android.webkit.WebView
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import okhttp3.Dispatcher
import okhttp3.Dns
import okhttp3.OkHttpClient
import okio.Path.Companion.toOkioPath
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.Inet6Address
import java.security.MessageDigest

/**
 * One HTTP client for pictures and video. IPv4 first: OkHttp tries addresses one by one, and on networks whose
 * IPv6 is announced but does not route every new connection waited for a timeout (same fix as rmp's dns.rs).
 */
val Net: OkHttpClient = OkHttpClient.Builder()
    .dns(object : Dns {
        override fun lookup(hostname: String) = Dns.SYSTEM.lookup(hostname).sortedBy { it is Inet6Address }
    })
    .dispatcher(Dispatcher().apply { maxRequestsPerHost = 10 })
    .build()

/** Pictures on disk: least recently used go first, 2% of the storage and never more than 200 MB. */
fun imageLoader(context: Context): ImageLoader = ImageLoader.Builder(context)
    .components { add(OkHttpNetworkFetcherFactory(callFactory = { Net })) }
    .diskCache {
        DiskCache.Builder().directory(context.cacheDir.resolve("images").toOkioPath())
            .maxSizePercent(0.02).minimumMaxSizeBytes(50L shl 20).maximumMaxSizeBytes(200L shl 20).build()
    }
    .crossfade(true)
    .build()

/** The last answer of each list / series page, shown at once next time while a fresh one loads. */
object DataCache {
    private const val KEEP = 200
    private lateinit var dir: File

    fun init(context: Context) {
        dir = context.cacheDir.resolve("data").apply { mkdirs() }
        dir.listFiles()?.sortedByDescending { it.lastModified() }?.drop(KEEP)?.forEach { it.delete() }
    }

    private fun file(key: String) = dir.resolve(MessageDigest.getInstance("SHA-1").digest(key.toByteArray()).joinToString("") { "%02x".format(it) })

    fun read(key: String): Any? = runCatching {
        val t = file(key).takeIf { it.exists() }?.readText() ?: return null
        if (t.startsWith("[")) JSONArray(t).objects() else JSONObject(t)
    }.getOrNull()

    fun write(key: String, value: Any) {
        runCatching {
            when (value) {
                is JSONObject -> file(key).writeText(value.toString())
                is List<*> -> if (value.all { it is JSONObject }) file(key).writeText(JSONArray(value).toString())
            }
        }
    }

    fun clear() {
        dir.listFiles()?.forEach { it.delete() }
    }
}

fun cacheSize(context: Context): Long = context.cacheDir.walk().filter { it.isFile }.sumOf { it.length() }

fun clearAllCaches(context: Context) {
    SingletonImageLoader.get(context).run { diskCache?.clear(); memoryCache?.clear() }
    DataCache.clear()
    clearCache()
    WebView(context).run { clearCache(true); destroy() }
}

/** Pictures and data have their own limits; the hidden browser's cache is the one that can keep growing. */
fun trimCaches(context: Context) {
    val web = cacheSize(context) - context.cacheDir.resolve("images").walk().sumOf { if (it.isFile) it.length() else 0 }
    if (web > 150L shl 20) WebView(context).run { clearCache(true); destroy() }
}
