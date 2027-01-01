package dev.waku.app

import android.content.Context
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import org.json.JSONArray
import org.json.JSONObject
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.ImageRequest
import kotlinx.coroutines.CancellationException

// Material You roles in one fixed palette: black, greys and orange
val Accent = Color(0xFFFF7A3D)
val OnAccent = Color(0xFF2B0E00)
val Bg = Color(0xFF0E0E10)
val Panel = Color(0xFF1C1C1F)
val Muted = Color(0xFFAFAFB6)

private val colors = darkColorScheme(
    primary = Accent, onPrimary = OnAccent, primaryContainer = Color(0xFF5C2509), onPrimaryContainer = Color(0xFFFFDBCB),
    secondary = Color(0xFFE6BEAD), onSecondary = Color(0xFF432A1E), secondaryContainer = Color(0xFF43291D), onSecondaryContainer = Color(0xFFFFDBCB),
    tertiary = Color(0xFFC8C6CA), onTertiary = Color(0xFF303033), tertiaryContainer = Color(0xFF39393D), onTertiaryContainer = Color(0xFFE5E1E6),
    background = Bg, onBackground = Color(0xFFEDEDEF), surface = Bg, onSurface = Color(0xFFEDEDEF), surfaceVariant = Color(0xFF2B2B2F), onSurfaceVariant = Muted,
    surfaceContainerLowest = Color(0xFF09090A), surfaceContainerLow = Color(0xFF161618), surfaceContainer = Panel,
    surfaceContainerHigh = Color(0xFF26262A), surfaceContainerHighest = Color(0xFF313136), outline = Color(0xFF75757C), outlineVariant = Color(0xFF3A3A3F),
)
private val shapes = Shapes(
    extraSmall = RoundedCornerShape(12.dp), small = RoundedCornerShape(12.dp), medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(24.dp), extraLarge = RoundedCornerShape(28.dp),
)

// Mitr is drawn heavier than most fonts: one step lighter than asked for looks right
private val mitr = FontFamily(
    Font(R.font.mitr_light, FontWeight.Normal), Font(R.font.mitr_regular, FontWeight.Medium),
    Font(R.font.mitr_medium, FontWeight.SemiBold), Font(R.font.mitr_semibold, FontWeight.Bold),
)
private val type = Typography(fontFamily = mitr)

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun WakuTheme(content: @Composable () -> Unit) =
    MaterialTheme(colorScheme = colors, shapes = shapes, typography = type, motionScheme = MotionScheme.expressive()) { Surface(Modifier.fillMaxSize(), content = content) }

/** Set by WakuApp: lets a poster fly from the list it was tapped in to the series page. */
val LocalShared = compositionLocalOf<SharedTransitionScope?> { null }
val LocalPane = compositionLocalOf<AnimatedVisibilityScope?> { null }

@Composable
fun Modifier.sharedPoster(key: String?): Modifier {
    val shared = LocalShared.current ?: return this
    val pane = LocalPane.current ?: return this
    if (key == null) return this
    return with(shared) { this@sharedPoster.sharedElement(rememberSharedContentState(key), pane, clipInOverlayDuringTransition = OverlayClip(RoundedCornerShape(16.dp))) }
}

/** Press: shrink a little and spring back. */
fun Modifier.bounceClick(onClick: () -> Unit): Modifier = composed {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.94f else 1f, spring(dampingRatio = 0.5f, stiffness = 600f), label = "press")
    graphicsLayer { scaleX = scale; scaleY = scale }.clickable(source, null, onClick = onClick)
}

/** Fade and slide up, once and for the first screenful only: further down it would leave gaps while scrolling. */
fun Modifier.appear(index: Int): Modifier = composed {
    var seen by rememberSaveable { mutableStateOf(index >= 9) }
    val a = remember { Animatable(if (seen) 1f else 0f) }
    LaunchedEffect(Unit) {
        if (seen) return@LaunchedEffect
        seen = true
        a.animateTo(1f, tween(320, delayMillis = index * 35, easing = FastOutSlowInEasing))
    }
    graphicsLayer { alpha = a.value; translationY = (1f - a.value) * 60f }
}

fun Modifier.shimmer(): Modifier = composed {
    val t = rememberInfiniteTransition(label = "shimmer")
    val a by t.animateFloat(0.35f, 0.8f, infiniteRepeatable(tween(800), RepeatMode.Reverse), label = "a")
    background(Panel.copy(alpha = a))
}

/** A picture from an anime site (some refuse requests without their own Referer). A tiny [size] stretched out is a blur that costs the GPU nothing. */
@Composable
fun Poster(url: String?, modifier: Modifier, scale: ContentScale = ContentScale.Crop, size: Int? = null) {
    val context = LocalContext.current
    val request = remember(url) {
        ImageRequest.Builder(context).data(url).apply {
            if (url != null) httpHeaders(NetworkHeaders.Builder().set("Referer", url.split('/').take(3).joinToString("/") + "/").build())
            if (size != null) size(size).memoryCacheKey("$url $size") // its own entry: the sharp copy stays cached
        }.build()
    }
    AsyncImage(request, null, modifier.background(Panel), contentScale = scale)
}

@Composable
fun PosterCard(title: String, poster: String?, modifier: Modifier = Modifier, badge: String? = null, shared: String? = null, onClick: () -> Unit) {
    Column(modifier.bounceClick(onClick)) {
        Box(Modifier.fillMaxWidth().aspectRatio(0.7f)) {
            Poster(poster, Modifier.sharedPoster(shared).fillMaxSize().clip(RoundedCornerShape(16.dp)))
            if (!badge.isNullOrBlank()) Pill(badge, Modifier.padding(8.dp), Color(0xCC0E0E10), Color.White)
        }
        Text(title, fontSize = 13.sp, lineHeight = 18.sp, minLines = 2, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 2.dp, vertical = 6.dp))
    }
}

/** A small fact on a rounded background. */
@Composable
fun Pill(text: String, modifier: Modifier = Modifier, color: Color = MaterialTheme.colorScheme.surfaceContainerHigh, content: Color = MaterialTheme.colorScheme.onSurface) =
    Text(
        text, fontSize = 11.sp, lineHeight = 16.sp, color = content, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
        modifier = modifier.clip(CircleShape).background(color).padding(horizontal = 9.dp, vertical = 3.dp),
    )

/** An empty or failed screen: what it is, why, and what to do. */
@Composable
fun Empty(icon: ImageVector, title: String, text: String? = null, action: String? = null, onAction: () -> Unit = {}) {
    Column(Modifier.fillMaxWidth().padding(32.dp).appear(0), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Icon(icon, null, Modifier.size(48.dp), Muted)
        Text(title, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
        if (text != null) Text(text, color = Muted, fontSize = 14.sp, lineHeight = 21.sp, textAlign = TextAlign.Center, maxLines = 6, overflow = TextOverflow.Ellipsis)
        if (action != null) FilledTonalButton(onAction) { Text(action) }
    }
}

/** The last searches, newest first. */
object SearchHistory {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun all(c: Context): List<String> = prefs(c).getString("search_history", "")!!.split('\n').filter { it.isNotBlank() }
    fun add(c: Context, q: String) = if (Incognito.on) Unit else prefs(c).edit().putString("search_history", (listOf(q) + all(c).filter { !it.equals(q, true) }).take(12).joinToString("\n")).apply()
    fun clear(c: Context) = prefs(c).edit().remove("search_history").apply()
}

/** While it is on, nothing about what is watched or searched is kept: no History, resume points or past searches. */
object Incognito {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    var on by mutableStateOf(false)
        private set
    fun load(c: Context) { on = prefs(c).getBoolean("incognito", false) }
    fun set(c: Context, on: Boolean) { this.on = on; prefs(c).edit().putBoolean("incognito", on).apply() }
}

/** The sub / dub track picked last, for shows never watched before. */
object TrackPref {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun dub(c: Context) = prefs(c).getBoolean("dub", false)
    fun set(c: Context, dub: Boolean) = prefs(c).edit().putBoolean("dub", dub).apply()
}

/** Small values kept with the library, so that they follow the account: a My List show's status, the user's groups. */
object Notes {
    private val scope = CoroutineScope(Dispatchers.Main)
    private val turn = Mutex() // written in the order they were set

    fun get(key: String): Any? = Lib.notes.optJSONObject(key)?.opt("value")?.takeIf { it != JSONObject.NULL }
    fun keys(prefix: String): List<String> = Lib.notes.keys().asSequence().filter { it.startsWith(prefix) && get(it) != null }.toList()

    /** Shown at once, saved right after; null removes. */
    fun set(key: String, value: Any?) {
        val all = JSONObject().apply { Lib.notes.keys().forEach { put(it, Lib.notes.get(it)) } }
        Lib.notes = all.put(key, JSONObject().put("value", value ?: JSONObject.NULL))
        scope.launch { turn.withLock { runCatching { Core.ask("note", "key" to key, "value" to value) } } }
    }

    /** Up to v0.6.0 these were in the app's preferences. */
    fun adopt(c: Context) {
        val prefs = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
        val old = prefs.all.filterKeys { it.startsWith("status_") || it == "groups" }.ifEmpty { return }
        old.forEach { (k, v) ->
            if (k != "groups") set("status:" + k.removePrefix("status_"), v)
            else JSONObject(v as String).let { o -> o.keys().asSequence().forEachIndexed { i, name -> set("group:$name", JSONObject().put("urls", o.getJSONArray(name)).put("made", i)) } }
        }
        scope.launch { turn.withLock { prefs.edit().apply { old.keys.forEach(::remove) }.apply() } } // after the last one is saved
    }
}

/** Where a My List show stands; until one is picked it follows History. */
object ListStatus {
    val all = listOf("watching" to "กำลังดู", "plan" to "อยากดู", "done" to "ดูจบ", "hold" to "พักไว้")
    fun get(url: String): String =
        Notes.get("status:$url") as? String ?: if (Lib.history.any { it.getJSONObject("card").getString("url") == url }) "watching" else "plan"
    fun set(url: String, status: String) = Notes.set("status:$url", status)
}

/** The user's own groups of My List shows, in the order they were made. A show can be in several. */
object Groups {
    private fun of(name: String) = Notes.get("group:$name") as? JSONObject
    private fun save(name: String, urls: Collection<String>, made: Long) = Notes.set("group:$name", JSONObject().put("urls", JSONArray(urls)).put("made", made))

    fun names(): List<String> = Notes.keys("group:").map { it.removePrefix("group:") }.sortedWith(compareBy({ of(it)?.optLong("made") }, { it }))
    fun urls(name: String): Set<String> = of(name)?.optJSONArray("urls").strings().toSet()
    fun create(name: String) { if (of(name) == null) save(name, emptyList(), System.currentTimeMillis()) }
    fun delete(name: String) = Notes.set("group:$name", null)
    fun put(name: String, url: String, inside: Boolean) = save(name, if (inside) urls(name) + url else urls(name) - url, of(name)?.optLong("made") ?: 0)
    /** Keeps its place. */
    fun rename(from: String, to: String) {
        if (from == to) return
        save(to, urls(from), of(from)?.optLong("made") ?: 0)
        delete(from)
    }
}

/** A raw error turned into what happened and what to do; anything not recognised is left as it is. */
fun friendly(raw: String): String {
    val t = raw.lowercase()
    return when {
        "no space left" in t -> "พื้นที่จัดเก็บเต็ม"
        "no server gave" in t || "stopped early" in t || "piece " in t || "separate stream" in t || "byte ranges" in t -> "ไม่พบลิงก์ที่ดาวน์โหลดได้ โปรดลองอีกครั้งหรือเลือกแหล่งอื่น"
        "no server could be resolved" in t -> "วิดีโอของตอนนี้ไม่พร้อมใช้งาน"
        "is 18+ and" in t -> "ไม่สามารถแสดงเนื้อหา 18+ จากแหล่งนี้ได้"
        "cf-cancelled" in t -> "ต้องยืนยันตัวตนกับเว็บไซต์นี้ก่อน กดลองใหม่เพื่อดำเนินการต่อ"
        "cf-timeout" in t || "cf-background" in t -> "ยืนยันตัวตนไม่สำเร็จ โปรดลองอีกครั้งหรือเลือกแหล่งอื่น"
        "unable to resolve" in t || "no address" in t || "dns" in t || "err_internet_disconnected" in t || "err_name_not_resolved" in t || "network is unreachable" in t -> "ไม่มีการเชื่อมต่ออินเทอร์เน็ต"
        "timed out" in t || "timeout" in t || "error sending request" in t -> "เว็บไซต์ไม่ตอบสนอง โปรดลองอีกครั้งหรือเลือกแหล่งอื่น"
        "404" in t -> "ไม่พบหน้านี้ โปรดเลือกแหล่งอื่น"
        "403" in t || "cloudflare" in t || "challenge" in t -> "เว็บไซต์ปฏิเสธการเข้าถึง โปรดเลือกแหล่งอื่น"
        "429" in t || "too many" in t -> "มีการใช้งานมากเกินไป โปรดลองอีกครั้งในอีกสักครู่"
        "50" in t && ("status" in t || "http" in t) -> "เว็บไซต์ขัดข้องชั่วคราว โปรดลองอีกครั้งภายหลัง"
        else -> raw
    }
}

@Composable
fun Message(text: String, retry: (() -> Unit)? = null) =
    Empty(Icons.Outlined.CloudOff, "โหลดไม่สำเร็จ", friendly(text), if (retry != null) "ลองใหม่" else null) { Verify.retry(); retry?.invoke() }

/** The result of a background call: loading (null), a value or an error; `retry` runs it again. */
class Load<T>(val value: Result<T>?, val retry: () -> Unit)

private val cache = HashMap<String, Any>() // answers fetched in this run

fun clearCache() = cache.clear()

private val running = HashMap<String, Deferred<Result<Any>>>()

/** One request per key, however many screens ask; it goes on when the screen that asked is left. Main thread only. */
private fun fetch(key: String, block: suspend () -> Any): Deferred<Result<Any>> = running.getOrPut(key) {
    CoroutineScope(Dispatchers.Main).async {
        val r = runCatching { block() }
        r.getOrNull()?.let {
            cache[key] = it
            launch(Dispatchers.IO) { DataCache.write(key, it) } // not on the main thread: screens are often still sliding in
        }
        running.remove(key)
        r
    }
}

/** Get a screen's answer ready before it is opened. */
fun prefetch(key: String, block: suspend () -> Any) {
    if (!cache.containsKey(key)) fetch(key, block)
}

/** Shows the saved answer at once (if any) and fetches a fresh one, once per run. */
@Composable
fun <T : Any> load(key: String, block: suspend () -> T): Load<T> {
    var attempt by remember(key) { mutableIntStateOf(0) }
    @Suppress("UNCHECKED_CAST")
    var value by remember(key) { mutableStateOf((cache[key] as T?)?.let { Result.success(it) }) }
    LaunchedEffect(key, attempt) {
        val fresh = if (cache[key] == null) fetch(key, block) else null
        // the saved copy meanwhile; read off the main thread, or the screen stutters as it opens
        @Suppress("UNCHECKED_CAST")
        if (value == null) (withContext(Dispatchers.IO) { DataCache.read(key) } as T?)?.let { value = Result.success(it) }
        @Suppress("UNCHECKED_CAST")
        val r = (cache[key]?.let { Result.success(it) } ?: (fresh ?: fetch(key, block)).await()) as Result<T>
        // offline: keep showing the saved one
        if (r.isSuccess || value == null) value = r
    }
    return Load(value) { cache.remove(key); value = null; attempt++ }
}
