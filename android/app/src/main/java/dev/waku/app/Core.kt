package dev.waku.app

import android.app.Application
import android.content.pm.ApplicationInfo
import android.os.Build
import android.system.Os
import android.util.Log
import coil3.PlatformContext
import coil3.SingletonImageLoader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.util.TimeZone

/** waku-core (Rust) over JNI: one JSON in, one JSON out. */
object Core {
    external fun init(dir: String, browser: WebBrowser)
    private external fun call(op: String, args: String): String

    /** Returns the "ok" value (JSONObject, JSONArray, String, Number, Boolean or null); throws on "error". */
    suspend fun ask(op: String, vararg args: Pair<String, Any?>): Any? = withContext(Dispatchers.IO) {
        val a = JSONObject()
        args.forEach { (k, v) -> a.put(k, v ?: JSONObject.NULL) }
        val t0 = System.currentTimeMillis()
        val r = JSONObject(call(op, a.toString()))
        if (op != "party" && op != "dl") Log.i("waku", "core $op ${a.optString("source")} ${System.currentTimeMillis() - t0} ms ${r.optString("error").take(300)}")
        if (r.has("error")) throw RuntimeException(r.getString("error"))
        r.opt("ok").takeIf { it != JSONObject.NULL }
    }

    suspend fun list(op: String, vararg args: Pair<String, Any?>): List<JSONObject> = (ask(op, *args) as JSONArray).objects()
    suspend fun obj(op: String, vararg args: Pair<String, Any?>): JSONObject = ask(op, *args) as JSONObject
}

fun JSONArray?.objects(): List<JSONObject> = if (this == null) emptyList() else List(length()) { getJSONObject(it) }
fun JSONArray?.strings(): List<String> = if (this == null) emptyList() else List(length()) { getString(it) }

/** optString gives "null" for JSON null: this gives null. */
fun JSONObject.str(k: String): String? = if (isNull(k)) null else optString(k).ifEmpty { null }

/** The core names episodes in English. */
fun JSONObject.epName(k: String = "label") = optString(k).replace("Episode", "ตอนที่").replace("(Dub)", "(พากย์)")

class App : Application(), SingletonImageLoader.Factory {
    override fun newImageLoader(context: PlatformContext) = imageLoader(context)

    companion object { lateinit var context: App private set }

    override fun onCreate() {
        super.onCreate()
        context = this
        // debug builds keep waku-core's timing notes in files/http.log
        if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) Os.setenv("WAKU_HTTP_LOG", "${filesDir.absolutePath}/http.log", true)
        // what the account's list of devices shows
        Os.setenv("WAKU_DEVICE", if (Build.MODEL.startsWith(Build.MANUFACTURER, true)) Build.MODEL else "${Build.MANUFACTURER.replaceFirstChar(Char::uppercase)} ${Build.MODEL}", true)
        Os.setenv("WAKU_UTC_OFFSET", "${TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000}", true)
        System.loadLibrary("waku_android")
        Core.init(filesDir.absolutePath, WebBrowser(this))
        DataCache.init(this)
        Incognito.load(this)
    }
}
