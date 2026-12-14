package dev.waku.app

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.annotation.Keep
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.lang.ref.WeakReference
import kotlin.coroutines.resume

/**
 * The Android twin of crates/waku-browser: a hidden WebView for Cloudflare checks and for players
 * that build the video link in JavaScript. Called from Rust threads, one page at a time.
 */
class WebBrowser(private val app: Context) {
    companion object {
        var activity = WeakReference<Activity>(null)
    }

    private val lock = Mutex()
    private var web: WebView? = null
    private val media = LinkedHashMap<String, String>() // url -> frame that asked for it
    private var navOrigin = ""
    private var started = false
    private var ua = ""
    private var pageOrigin = "" // a page of this site is still open and has passed its check
    private var answer: CompletableDeferred<JSONObject>? = null
    private var token = 0

    @Keep
    fun call(req: String): String = runBlocking {
        val r = JSONObject(req)
        val queued = System.currentTimeMillis()
        lock.withLock {
            withContext(Dispatchers.Main) {
                val began = System.currentTimeMillis()
                Log.i("waku", "browser ${r.optString("op")} ${r.optString("url")} (waited ${began - queued} ms)")
                try {
                    val url = r.getString("url")
                    when (r.getString("op")) {
                        "cookies" -> JSONObject().put("cookies", cookies(url)).put("ua", ua)
                        "fetch" -> fetch(url, r.str("referer"))
                        else -> sniff(url, r.str("referer"))
                    }
                } catch (e: Exception) {
                    pageOrigin = ""
                    done()
                    JSONObject().put("error", e.message ?: "browser error")
                }.also { Log.i("waku", "browser done ${System.currentTimeMillis() - began} ms ${it.optString("error")}") }.toString()
            }
        }
    }

    private fun cookies(url: String) = CookieManager.getInstance().getCookie(url) ?: ""
    private fun origin(u: String) = u.split('/').take(3).joinToString("/")

    @SuppressLint("SetJavaScriptEnabled")
    private fun view(): WebView = web ?: WebView(activity.get() ?: app).also { w ->
        w.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            mediaPlaybackRequiresUserGesture = false
            mixedContentMode = WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
            // Cloudflare treats the WebView marker as a bot
            userAgentString = userAgentString.replace("; wv", "").replace("Version/4.0 ", "")
            ua = userAgentString
        }
        w.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        CookieManager.getInstance().setAcceptThirdPartyCookies(w, true)
        w.addJavascriptInterface(object {
            @JavascriptInterface
            fun postMessage(s: String) {
                val m = JSONObject(s)
                w.post {
                    if (m.optString("k") == "media") media.putIfAbsent(m.getString("url"), m.optString("page"))
                    if (m.optString("k") == "fetch" && m.optInt("t") == token) answer?.complete(m)
                }
            }
        }, "ipc")
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            val hook = app.assets.open("hook.js").bufferedReader().readText()
            WebViewCompat.addDocumentStartJavaScript(w, hook, setOf("*"))
        }
        w.webViewClient = object : WebViewClient() {
            override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
                if (url != "about:blank") started = true
            }

            // ad scripts like to send the window elsewhere
            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (!request.isForMainFrame) return false
                val u = request.url.toString()
                return origin(u) != navOrigin && "challenges.cloudflare.com" !in u
            }
        }
        web = w
    }

    private fun load(url: String, referer: String?): WebView {
        val w = view()
        activity.get()?.findViewById<ViewGroup>(android.R.id.content)?.let { content ->
            // under the app's own view: laid out full size, seen only when a check needs a tap
            if (w.parent !== content) {
                (w.parent as? ViewGroup)?.removeView(w)
                content.addView(w, 0)
            }
        }
        media.clear()
        started = false
        navOrigin = origin(url)
        w.onResume()
        w.loadUrl(url, if (referer == null) emptyMap() else mapOf("Referer" to referer))
        return w
    }

    private fun done() {
        val w = web ?: return
        (w.parent as? ViewGroup)?.let { if (it.indexOfChild(w) != 0) { it.removeView(w); it.addView(w, 0) } }
        w.loadUrl("about:blank")
    }

    private suspend fun js(w: WebView, code: String): String = suspendCancellableCoroutine { c ->
        w.evaluateJavascript(code) { c.resume(it ?: "null") }
    }

    private suspend fun state(w: WebView): Pair<Boolean, Boolean> {
        val v = js(w, "(function(){var t=document.title||'';var b=document.body?document.body.innerText.slice(0,400):'';" +
            "var c=/just a moment|attention required|checking your browser|verify you are human|โปรดรอสักครู่|security check/i.test(t+' '+b)" +
            "||!!document.querySelector('#challenge-form,#cf-challenge-running,.cf-turnstile,#turnstile-wrapper,[name=cf-turnstile-response]');" +
            "return [document.readyState!=='loading',c]})()")
        val a = JSONTokener(v).nextValue() as? JSONArray ?: return false to false
        return a.getBoolean(0) to a.getBoolean(1)
    }

    /** The same site is open: ask from inside the page, much faster than loading it (and its ads). */
    private suspend fun inPage(url: String): String? {
        val w = web ?: return null
        if (origin(url) != pageOrigin) return null
        val a = CompletableDeferred<JSONObject>()
        answer = a
        val t = ++token
        js(w, "fetch(${JSONObject.quote(url)},{credentials:'include'}).then(function(r){return r.text().then(function(b){" +
            "ipc.postMessage(JSON.stringify({k:'fetch',t:$t,status:r.status,body:b}))})})" +
            ".catch(function(){ipc.postMessage(JSON.stringify({k:'fetch',t:$t,status:0}))})")
        val m = withTimeoutOrNull(12_000) { a.await() } ?: return null
        val body = m.optString("body")
        val ok = m.optInt("status") in 200..299 && !(body.length < 20_000 && "Just a moment" in body)
        return body.takeIf { ok }
    }

    private suspend fun fetch(url: String, referer: String?): JSONObject {
        inPage(url)?.let { return JSONObject().put("html", it) }
        pageOrigin = ""
        val w = load(url, referer)
        val start = System.currentTimeMillis()
        while (System.currentTimeMillis() - start < 60_000) {
            delay(400)
            if (!started) continue
            val (ready, challenged) = state(w)
            if (challenged) {
                // does not pass on its own: the person has to tap it
                if (System.currentTimeMillis() - start > 8_000 && w.visibility == View.VISIBLE) w.bringToFront()
            } else if (ready) {
                val html = JSONTokener(js(w, "document.documentElement.outerHTML")).nextValue() as? String ?: ""
                if (html.length >= 64) {
                    // stays open for the next request to this site
                    pageOrigin = origin(url)
                    (w.parent as? ViewGroup)?.let { if (it.indexOfChild(w) != 0) { it.removeView(w); it.addView(w, 0) } }
                    return JSONObject().put("html", html)
                }
            }
        }
        throw RuntimeException("browser check not passed")
    }

    private suspend fun sniff(url: String, referer: String?): JSONObject {
        pageOrigin = ""
        val w = load(url, referer)
        val start = System.currentTimeMillis()
        var first = 0L
        var tick = 0
        while (System.currentTimeMillis() - start < 25_000) {
            delay(500)
            if (media.isNotEmpty() && first == 0L) first = System.currentTimeMillis()
            if (first != 0L && System.currentTimeMillis() - first > 2_500) break
            if (started && ++tick % 3 == 0) js(w, "window.__wkKick&&window.__wkKick()")
        }
        fun rank(u: String) = u.lowercase().let { l ->
            if (listOf(".m3u8", "/hls/", "/m3u8/", "master", "playlist").any { it in l }) 0
            else if (listOf(".mp4", ".mkv", ".webm").any { it in l }) 1 else 2
        }
        val urls = media.keys.sortedBy(::rank)
        done() // stop the page's player
        return JSONObject()
            .put("urls", JSONArray(urls))
            .put("page", urls.firstOrNull()?.let { media[it] }?.ifEmpty { null } ?: url)
            .put("cookies", urls.firstOrNull()?.let(::cookies) ?: "")
            .put("ua", ua)
    }
}
