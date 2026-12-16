package dev.waku.app

import android.content.Context
import kotlinx.coroutines.async
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.CoroutineScope
import androidx.compose.animation.core.Animatable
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.ImageRequest
import kotlinx.coroutines.CancellationException

val Accent = Color(0xFFEE5524)
val Bg = Color(0xFF0C0C0E)
val Panel = Color(0xFF1B1C20)
val Muted = Color(0xFFA0A1A8)

@Composable
fun WakuTheme(content: @Composable () -> Unit) = MaterialTheme(
    colorScheme = darkColorScheme(
        primary = Accent, onPrimary = Color.White, background = Bg, surface = Bg, surfaceContainer = Color(0xFF141416),
        surfaceContainerHigh = Panel, secondaryContainer = Color(0xFF3D1F17), onSecondaryContainer = Color.White,
        onBackground = Color(0xFFF2F2F2), onSurface = Color(0xFFF2F2F2), onSurfaceVariant = Muted,
    ),
) { Surface(Modifier.fillMaxSize(), content = content) }

/** Press: shrink a little and spring back. */
fun Modifier.bounceClick(onClick: () -> Unit): Modifier = composed {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.94f else 1f, spring(dampingRatio = 0.5f, stiffness = 600f), label = "press")
    graphicsLayer { scaleX = scale; scaleY = scale }.clickable(source, null, onClick = onClick)
}

/** Fade and slide up, for the first screenful only: further down it would leave gaps while scrolling. */
fun Modifier.appear(index: Int): Modifier = composed {
    val a = remember { Animatable(if (index < 9) 0f else 1f) }
    LaunchedEffect(Unit) { a.animateTo(1f, tween(250, delayMillis = if (index < 9) index * 25 else 0)) }
    graphicsLayer { alpha = a.value; translationY = (1f - a.value) * 40f }
}

fun Modifier.shimmer(): Modifier = composed {
    val t = rememberInfiniteTransition(label = "shimmer")
    val a by t.animateFloat(0.35f, 0.8f, infiniteRepeatable(tween(800), RepeatMode.Reverse), label = "a")
    background(Panel.copy(alpha = a))
}

/** A picture from an anime site (some refuse requests without their own Referer). */
@Composable
fun Poster(url: String?, modifier: Modifier, scale: ContentScale = ContentScale.Crop) {
    val context = LocalContext.current
    val request = remember(url) {
        ImageRequest.Builder(context).data(url).apply {
            if (url != null) httpHeaders(NetworkHeaders.Builder().set("Referer", url.split('/').take(3).joinToString("/") + "/").build())
        }.build()
    }
    AsyncImage(request, null, modifier.background(Panel), contentScale = scale)
}

@Composable
fun PosterCard(title: String, poster: String?, modifier: Modifier = Modifier, badge: String? = null, progress: Float? = null, onClick: () -> Unit) {
    Column(modifier.bounceClick(onClick)) {
        Box(Modifier.fillMaxWidth().aspectRatio(0.7f).clip(RoundedCornerShape(10.dp))) {
            Poster(poster, Modifier.fillMaxSize())
            if (!badge.isNullOrBlank()) Text(
                badge, fontSize = 10.sp, color = Color.White, fontWeight = FontWeight.Bold, maxLines = 1,
                modifier = Modifier.padding(6.dp).clip(RoundedCornerShape(4.dp)).background(Accent).padding(horizontal = 6.dp),
            )
            if (progress != null) LinearProgressIndicator({ progress }, Modifier.fillMaxWidth().height(4.dp).align(Alignment.BottomCenter))
        }
        Text(title, fontSize = 12.sp, lineHeight = 16.sp, minLines = 2, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp))
    }
}

/** The last searches, newest first. */
object SearchHistory {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun all(c: Context): List<String> = prefs(c).getString("search_history", "")!!.split('\n').filter { it.isNotBlank() }
    fun add(c: Context, q: String) = prefs(c).edit().putString("search_history", (listOf(q) + all(c).filter { !it.equals(q, true) }).take(12).joinToString("\n")).apply()
    fun clear(c: Context) = prefs(c).edit().remove("search_history").apply()
}

/** The sub / dub track picked last, for shows never watched before. */
object TrackPref {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun dub(c: Context) = prefs(c).getBoolean("dub", false)
    fun set(c: Context, dub: Boolean) = prefs(c).edit().putBoolean("dub", dub).apply()
}

/** Where a My List show stands; until one is picked it follows History. */
object ListStatus {
    val all = listOf("watching" to "กำลังดู", "plan" to "อยากดู", "done" to "ดูจบ", "hold" to "พักไว้")
    private var changes by mutableIntStateOf(0) // recomposes whoever read a status
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun get(c: Context, url: String): String {
        changes
        return prefs(c).getString("status_$url", null) ?: if (Lib.history.any { it.getJSONObject("card").getString("url") == url }) "watching" else "plan"
    }
    fun set(c: Context, url: String, status: String) {
        prefs(c).edit().putString("status_$url", status).apply()
        changes++
    }
}

/** A raw error turned into what happened and what to do; anything not recognised is left as it is. */
fun friendly(raw: String): String {
    val t = raw.lowercase()
    return when {
        "unable to resolve" in t || "no address" in t || "dns" in t || "network is unreachable" in t -> "ไม่มีอินเทอร์เน็ต ตรวจสอบการเชื่อมต่อแล้วลองใหม่"
        "timed out" in t || "timeout" in t || "error sending request" in t -> "เว็บตอบช้าหรือเชื่อมต่อไม่ได้ ลองใหม่อีกครั้ง หรือลองแหล่งอื่น"
        "404" in t -> "ไม่พบหน้านี้ เว็บอาจลบหรือย้ายไปแล้ว ลองแหล่งอื่น"
        "403" in t || "cloudflare" in t || "challenge" in t -> "เว็บกันการเข้าถึงอยู่ ลองใหม่ภายหลัง หรือลองแหล่งอื่น"
        "429" in t || "too many" in t -> "ขอข้อมูลถี่เกินไป รอสักครู่แล้วลองใหม่"
        "50" in t && ("status" in t || "http" in t) -> "เว็บมีปัญหาชั่วคราว ลองใหม่ภายหลัง"
        else -> raw
    }
}

@Composable
fun Message(text: String, retry: (() -> Unit)? = null) {
    Column(Modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(friendly(text), color = Muted, textAlign = TextAlign.Center, maxLines = 6, overflow = TextOverflow.Ellipsis)
        if (retry != null) TextButton(retry) { Text("ลองใหม่") }
    }
}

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
            DataCache.write(key, it)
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
    var value by remember(key) { mutableStateOf(((cache[key] ?: DataCache.read(key)) as T?)?.let { Result.success(it) }) }
    LaunchedEffect(key, attempt) {
        @Suppress("UNCHECKED_CAST")
        val r = (cache[key]?.let { Result.success(it) } ?: fetch(key, block).await()) as Result<T>
        // offline: keep showing the saved one
        if (r.isSuccess || value == null) value = r
    }
    return Load(value) { cache.remove(key); value = null; attempt++ }
}
