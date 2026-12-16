package dev.waku.app

import android.app.Activity
import android.content.Context
import android.widget.Toast
import android.os.Build
import android.util.Log
import android.util.Rational
import android.content.pm.ActivityInfo
import android.view.WindowManager
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.core.*
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import org.json.JSONObject

/** Picture-in-picture: whether the player screen is up, and whether the window is the small one. */
object Pip {
    var active by mutableStateOf(false)
    var inPip by mutableStateOf(false)
}

fun pipParams(): android.app.PictureInPictureParams = android.app.PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9)).build()

/** ExoPlayer plus what one link needs: its headers, and ready / error / ended as events. */
@OptIn(UnstableApi::class)
class Engine(context: Context) {
    private val http = OkHttpDataSource.Factory(Net)
    val events = Channel<String>(Channel.UNLIMITED)
    val player: ExoPlayer = ExoPlayer.Builder(context)
        .setMediaSourceFactory(
            DefaultMediaSourceFactory(context).setDataSourceFactory(http)
                // one retry: a dead link should give way to the next one quickly
                .setLoadErrorHandlingPolicy(DefaultLoadErrorHandlingPolicy(1)),
        )
        .setSeekBackIncrementMs(10_000).setSeekForwardIncrementMs(10_000)
        .build()

    init {
        player.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_READY) events.trySend("ready")
                if (playbackState == Player.STATE_ENDED) events.trySend("ended")
            }

            override fun onPlayerError(error: PlaybackException) { events.trySend("error ${error.errorCodeName}") }
        })
    }

    /** Opens one link (player::candidates on the Rust side): "ready", "ended", "error …" or "timeout". */
    suspend fun open(c: JSONObject, startMs: Long): String {
        while (events.tryReceive().isSuccess) Unit
        val url = c.getString("url")
        val headers = c.getJSONArray("headers").strings()
        val hls = c.getBoolean("forceHls") || url.lowercase().substringBefore('?').endsWith(".m3u8")
        // HLS goes through the loopback proxy (adds the headers, cleans disguised segments)
        val play = if (hls) Core.ask("proxy", "url" to url, "referrer" to c.getString("referrer"), "userAgent" to c.getString("userAgent"), "headers" to c.getJSONArray("headers")) as String else url
        http.setUserAgent(c.getString("userAgent"))
        http.setDefaultRequestProperties(
            if (hls) emptyMap()
            else headers.associate { it.substringBefore(':').trim() to it.substringAfter(':').trim() } + ("Referer" to c.getString("referrer")),
        )
        player.setMediaItem(MediaItem.Builder().setUri(play).apply { if (hls) setMimeType(MimeTypes.APPLICATION_M3U8) }.build(), startMs)
        player.prepare()
        val event = withTimeoutOrNull(20_000) { events.receive() } ?: "timeout"
        Log.i("waku", "play ${c.getString("source")} ${c.getString("server")} hls=$hls ${url.take(120)} -> $event ${player.playerError?.cause?.message ?: ""}")
        return event
    }
}

@OptIn(UnstableApi::class)
@Composable
fun PlayerScreen(nav: Nav, route: Route.Play) {
    val context = LocalContext.current
    val activity = context as Activity
    val detail = route.detail
    var index by remember { mutableIntStateOf(route.index) }
    val episode = route.episodes[index]
    var status by remember { mutableStateOf<String?>("กำลังเตรียม…") }
    var failed by remember { mutableStateOf(false) }
    var servers by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var server by remember { mutableStateOf<JSONObject?>(null) }
    var links by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var forced by remember { mutableStateOf<JSONObject?>(null) } // the server or quality the user picked
    var forcedHeight by remember { mutableStateOf<Int?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var controls by remember { mutableStateOf(true) }
    var menus by remember { mutableIntStateOf(0) } // an open menu keeps the bar it hangs from
    var skip by remember { mutableStateOf<JSONObject?>(null) }
    var position by remember { mutableLongStateOf(-1) } // where to go on with the same episode

    var playing by remember { mutableStateOf(false) }
    var buffering by remember { mutableStateOf(false) }
    var time by remember { mutableStateOf(Triple(0L, 0L, 0L)) } // position, buffered, duration
    var scrubbing by remember { mutableStateOf(false) }
    var touched by remember { mutableIntStateOf(0) } // restarts the auto-hide
    var notified by remember { mutableStateOf("") }
    val engine = remember { Engine(context) }
    val player = engine.player
    val events = engine.events

    fun save(ended: Boolean = false) {
        val dur = player.duration
        val pos = player.currentPosition
        if (dur <= 0 || pos <= 0) return
        val url = route.episodes[index].getString("url")
        // its own scope: must finish even when the screen is closing
        CoroutineScope(Dispatchers.Main).launch {
            runCatching {
                Core.ask("progress", "url" to url, "pos" to pos / 1000.0, "dur" to dur / 1000.0, "ended" to ended)
                Lib.refresh()
            }
        }
    }

    /** Stop, remember where we are, and let the user's choice be tried. */
    fun retry(st: JSONObject?, height: Int?) {
        if (player.currentPosition > 0) position = player.currentPosition
        player.stop()
        forced = st
        forcedHeight = height
        attempt++
    }

    fun go(to: Int) {
        save()
        player.stop()
        player.clearMediaItems()
        forced = null
        forcedHeight = null
        position = -1
        servers = emptyList()
        links = emptyList()
        server = null
        index = to
    }

    DisposableEffect(Unit) {
        val window = activity.window
        val bars = WindowInsetsControllerCompat(window, window.decorView)
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        // leaving the app (home) shrinks the video into a small window instead of stopping it
        Pip.active = true
        if (Build.VERSION.SDK_INT >= 31) activity.setPictureInPictureParams(android.app.PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9)).setAutoEnterEnabled(true).build())
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose {
            Pip.active = false
            if (Build.VERSION.SDK_INT >= 31) activity.setPictureInPictureParams(android.app.PictureInPictureParams.Builder().setAutoEnterEnabled(false).build())
            save()
            player.release()
            bars.show(WindowInsetsCompat.Type.systemBars())
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }
    LaunchedEffect(Pip.inPip) { if (Pip.inPip) controls = false }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { player.pause(); save() }

    // find a link that plays: every server of this source, then the same episode on other sources
    LaunchedEffect(index, attempt) {
        val ep = route.episodes[index]
        val source = detail.getString("source")
        failed = false
        if (position < 0) position = runCatching { ((Core.ask("resume", "url" to ep.getString("url")) as Number).toDouble() * 1000).toLong() }.getOrDefault(0)
        var lastError = ""
        var recorded = false

        /** Plays the stream until the episode ends (true) or none of its links work (false). */
        suspend fun tryStream(st: JSONObject): Boolean {
            val name = "${st.getString("source")} · ${st.getString("server")}"
            status = "กำลังเปิด $name"
            val all = runCatching { Core.list("candidates", "stream" to st, "title" to detail.getString("title")) }
                .getOrElse { if (it is CancellationException) throw it; lastError = it.message ?: ""; return false }
            server = st
            links = all
            val wanted = forcedHeight
            // the same address comes with a few header sets: two tries, then move on (a dead link costs ~5 s each)
            val tries = all.groupBy { it.getString("url") }.values.flatMap { it.take(2) }
            for (c in if (wanted == null) tries else tries.sortedByDescending { it.optInt("height") == wanted }) {
                player.playWhenReady = true
                var event = runCatching { engine.open(c, position) }.getOrElse { if (it is CancellationException) throw it; it.message ?: "error" }
                val ok = event == "ready" || event == "ended"
                runCatching { Core.ask("report", "url" to c.getString("url"), "source" to c.getString("source"), "ok" to ok) }
                if (!ok) {
                    lastError = event
                    player.stop()
                    continue
                }
                status = null
                val used = st.getString("source")
                if (used != source && notified != "$index $used") {
                    notified = "$index $used"
                    Toast.makeText(context, "$source เล่นตอนนี้ไม่ได้ สลับไป $used", Toast.LENGTH_LONG).show()
                }
                if (!recorded) {
                    recorded = true
                    val card = JSONObject().put("source", source).put("url", detail.getString("url")).put("title", detail.getString("title")).put("poster", detail.opt("poster") ?: JSONObject.NULL)
                    runCatching { Core.ask("watched", "card" to card, "ep" to ep); Lib.refresh() }
                }
                while (event != "ended") {
                    event = events.receive()
                    if (event.startsWith("error")) break
                }
                if (event == "ended") return true
                // dropped mid-way: keep the place and try the next link
                lastError = event
                position = player.currentPosition
                status = "สตรีมหลุด กำลังลองลิงก์อื่น…"
            }
            return false
        }

        status = "กำลังหาเซิร์ฟเวอร์ของ ${ep.getString("label")}…"
        var done = false
        forced?.let { done = tryStream(it) }
        if (!done) {
            runCatching { Core.list("streams", "source" to source, "url" to ep.getString("url")) }
                .onSuccess { list ->
                    servers = list
                    for (st in list) if (tryStream(st)) { done = true; break }
                }
                .onFailure { if (it is CancellationException) throw it; lastError = it.message ?: "" }
        }
        if (!done) {
            status = "กำลังหาตอนเดียวกันจากเว็บอื่น…"
            val others = runCatching { Core.list("alternatives", "detail" to detail, "ep" to ep) }.getOrElse { if (it is CancellationException) throw it; emptyList() }
            for (o in others) {
                val list = runCatching { Core.list("streams", "source" to o.getString("source"), "url" to o.getString("url")) }.getOrElse { if (it is CancellationException) throw it; emptyList() }
                if (list.isNotEmpty()) servers = list
                for (st in list) if (tryStream(st)) { done = true; break }
                if (done) break
            }
        }
        if (!done) {
            failed = true
            status = "หาลิงก์ที่เล่นได้ไม่เจอ\n${friendly(lastError.lineSequence().first())}\nลองเปลี่ยนเซิร์ฟเวอร์ที่ปุ่มบนขวา หรือกดลองใหม่"
        } else {
            save(ended = true)
            if (Prefs.autoNext && index + 1 < route.episodes.size) go(index + 1)
        }
    }

    // skip openings / endings by themselves (AniSkip), once each
    LaunchedEffect(index) {
        skip = null
        val num = route.episodes[index].optDouble("num")
        if (num % 1.0 != 0.0) return@LaunchedEffect
        while (player.duration <= 0) delay(500)
        val times = runCatching {
            val meta = Core.obj("meta", "title" to detail.getString("title"), "url" to detail.getString("url"), "eps" to route.episodes.size)
            Core.list("skips", "malId" to meta.getLong("mal_id"), "ep" to num.toInt(), "len" to player.duration / 1000.0)
        }.getOrElse { if (it is CancellationException) throw it; emptyList() }
        val done = HashSet<Int>()
        while (times.isNotEmpty()) {
            val at = player.currentPosition / 1000.0
            val i = times.indexOfFirst { at >= it.getDouble("start") && at < it.getDouble("end") - 1 }
            skip = times.getOrNull(i)
            if (i >= 0 && Prefs.autoSkip && done.add(i)) player.seekTo((times[i].getDouble("end") * 1000).toLong())
            delay(500)
        }
    }
    LaunchedEffect(Unit) { while (true) { delay(5000); if (player.isPlaying) save() } }
    LaunchedEffect(Unit) {
        while (true) {
            playing = player.playWhenReady
            buffering = player.playbackState == Player.STATE_BUFFERING
            time = Triple(player.currentPosition, player.bufferedPosition, player.duration.coerceAtLeast(0))
            delay(200)
        }
    }
    // the controls go away by themselves while the video runs
    LaunchedEffect(controls, playing, scrubbing, menus, touched) {
        if (controls && playing && !scrubbing && menus == 0) { delay(3500); controls = false }
    }

    fun jump(seconds: Int) {
        if (status != null) return
        player.seekTo((player.currentPosition + seconds * 1000).coerceIn(0, player.duration.coerceAtLeast(0)))
        time = time.copy(first = player.currentPosition)
        touched++
    }
    fun pause() {
        if (status != null) return
        player.playWhenReady = !player.playWhenReady
        playing = player.playWhenReady
    }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            { ctx -> PlayerView(ctx).apply { this.player = player; useController = false } },
            Modifier.fillMaxSize(),
        )
        PlayerGestures(
            onTap = { controls = !controls }, onSwipe = { controls = false }, onJump = ::jump, onPause = ::pause,
            time = { if (status == null) Triple(player.currentPosition, player.bufferedPosition, player.duration.coerceAtLeast(0)) else Triple(0L, 0L, 0L) },
            onSeek = { player.seekTo(it); time = time.copy(first = it) },
            onFast = { player.setPlaybackSpeed(if (it) 2f else 1f) },
        )

        val bars = (controls || status != null || menus > 0) && !Pip.inPip
        AnimatedVisibility(controls && status == null && !scrubbing, enter = fadeIn(), exit = fadeOut()) {
            Box(Modifier.fillMaxSize().background(Color(0x66000000)))
        }
        AnimatedVisibility(
            controls && status == null && !scrubbing, Modifier.align(Alignment.Center),
            enter = fadeIn() + scaleIn(initialScale = 0.9f), exit = fadeOut() + scaleOut(targetScale = 0.9f),
        ) {
            CenterButtons(playing, buffering, ::jump, { pause(); touched++ }, Modifier)
        }
        if (status == null && buffering && !controls) CircularProgressIndicator(Modifier.align(Alignment.Center), color = Accent)

        status?.let {
            Column(Modifier.align(Alignment.Center).padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                if (!failed) CircularProgressIndicator()
                Text(it, color = Color.White, modifier = Modifier.padding(top = 12.dp), maxLines = 4, overflow = TextOverflow.Ellipsis)
                if (failed) TextButton({ retry(null, null) }) { Text("ลองใหม่") }
            }
        }

        AnimatedVisibility(
            bars, Modifier.align(Alignment.TopCenter),
            enter = slideInVertically { -it } + fadeIn(), exit = slideOutVertically { -it } + fadeOut(),
        ) {
            CompositionLocalProvider(LocalContentColor provides Color.White) {
            Row(Modifier.fillMaxWidth().background(scrim(top = true)).displayCutoutPadding().padding(bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ", tint = Color.White) }
                Column(Modifier.weight(1f)) {
                    Text(detail.getString("title"), color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(listOfNotNull(episode.getString("label"), server?.str("source"), server?.str("server")).joinToString(" · "), color = Muted, fontSize = 12.sp)
                }
                IconButton({ activity.enterPictureInPictureMode(pipParams()) }) { Icon(Icons.Default.PictureInPictureAlt, "ภาพเล็ก") }
                Menu(Icons.Default.Dns, "เซิร์ฟเวอร์", { menus += it }, servers.map { it.getString("server") to { retry(it, null) } })
                val heights = links.mapNotNull { it.optInt("height").takeIf { h -> h > 0 } }.distinct()
                if (heights.size > 1) Menu(Icons.Default.HighQuality, "ความชัด", { menus += it }, heights.map { h -> "${h}p" to { retry(server, h) } })
                IconButton({ go(index - 1) }, enabled = index > 0) { Icon(Icons.Default.SkipPrevious, "ตอนก่อนหน้า") }
                IconButton({ go(index + 1) }, enabled = index + 1 < route.episodes.size) { Icon(Icons.Default.SkipNext, "ตอนถัดไป") }
            }
            }
        }
        AnimatedVisibility(
            controls && status == null, Modifier.align(Alignment.BottomCenter),
            enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut(),
        ) {
            SeekBar(
                time.first, time.second, time.third, { scrubbing = it },
                { player.seekTo(it); time = time.copy(first = it); touched++ },
                Modifier.fillMaxWidth().background(scrim(top = false)).displayCutoutPadding().padding(start = 24.dp, end = 24.dp, top = 24.dp, bottom = 10.dp),
            )
        }

        AnimatedVisibility(
            skip != null && !Pip.inPip, Modifier.align(Alignment.BottomEnd).padding(end = 32.dp, bottom = 88.dp),
            enter = slideInHorizontally(spring(Spring.DampingRatioMediumBouncy)) { it } + fadeIn(), exit = slideOutHorizontally { it } + fadeOut(),
        ) {
            val s = skip
            // a gentle pulse draws the eye without covering the picture
            val pulse by rememberInfiniteTransition(label = "skip").animateFloat(1f, 1.07f, infiniteRepeatable(tween(800), RepeatMode.Reverse), label = "pulse")
            Button({ s?.let { player.seekTo((it.getDouble("end") * 1000).toLong()) } }, Modifier.graphicsLayer { scaleX = pulse; scaleY = pulse }) {
                Text(if (s?.optString("kind")?.contains("ed") == true) "ข้ามเพลงปิด" else "ข้ามเพลงเปิด")
            }
        }
    }
}

@Composable
private fun Menu(icon: ImageVector, label: String, opened: (Int) -> Unit, items: List<Pair<String, () -> Unit>>) {
    var open by remember { mutableStateOf(false) }
    if (open) DisposableEffect(Unit) {
        opened(1)
        onDispose { opened(-1) }
    }
    Box {
        IconButton({ open = true }, enabled = items.isNotEmpty()) { Icon(icon, label) }
        DropdownMenu(open, { open = false }) {
            items.forEach { (name, pick) -> DropdownMenuItem({ Text(name) }, { open = false; pick() }) }
        }
    }
}
