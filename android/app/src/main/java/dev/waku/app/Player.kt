package dev.waku.app

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import android.os.Build
import android.net.Uri
import android.os.PowerManager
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.Bedtime
import androidx.compose.material.icons.outlined.Groups
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collectLatest
import org.json.JSONObject

/** Picture-in-picture: whether the player screen is up, and whether the window is the small one. */
object Pip {
    var active by mutableStateOf(false)
    var inPip by mutableStateOf(false)
    var leftAt = 0L // when the small window last went away
}

fun pipParams(): android.app.PictureInPictureParams = android.app.PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9)).build()

@OptIn(UnstableApi::class)
@kotlin.OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun PlayerScreen(nav: Nav, route: Route.Play) {
    val context = LocalContext.current
    val activity = context as Activity
    val detail = route.detail
    var index by remember { mutableIntStateOf(route.index) }
    val episode = route.episodes[index]
    var status by remember { mutableStateOf<String?>("กำลังเตรียม…") }
    var failed by remember { mutableStateOf(false) }
    var cause by remember { mutableStateOf("") } // the raw error of the last try, for a report
    var servers by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var server by remember { mutableStateOf<JSONObject?>(null) }
    var links by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var forced by remember { mutableStateOf<JSONObject?>(null) } // the server or quality the user picked
    var forcedHeight by remember { mutableStateOf<Int?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var controls by remember { mutableStateOf(true) }
    var menus by remember { mutableIntStateOf(0) } // an open menu keeps the bar it hangs from
    var skip by remember { mutableStateOf<JSONObject?>(null) }
    var position by remember { mutableLongStateOf(route.from) } // where to go on with the same episode

    var playing by remember { mutableStateOf(false) }
    var buffering by remember { mutableStateOf(false) }
    var time by remember { mutableStateOf(Triple(0L, 0L, 0L)) } // position, buffered, duration
    var scrubbing by remember { mutableStateOf(false) }
    var touched by remember { mutableIntStateOf(0) } // restarts the auto-hide
    var notified by remember { mutableStateOf("") }
    val engine = remember { Engine(context) }
    val player = engine.player
    var info by remember { mutableStateOf(false) }
    var together by remember { mutableStateOf(false) } // the watch party's panel
    var sleep by remember { mutableIntStateOf(0) } // sleep timer: minutes, or SLEEP_EPISODE
    var slept by remember { mutableStateOf(false) } // it ran out while an episode was opening

    fun save(ended: Boolean = false) {
        if (Incognito.on || status != null) return // still opening: the player holds the previous episode's position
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
        if (to !in route.episodes.indices) return
        save()
        player.stop()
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
        PlaybackService.start(activity.applicationContext, player) { go(index + it) }
        onDispose {
            Pip.active = false
            if (Build.VERSION.SDK_INT >= 31) activity.setPictureInPictureParams(android.app.PictureInPictureParams.Builder().setAutoEnterEnabled(false).build())
            save()
            PlaybackService.stop(activity.applicationContext)
            engine.release()
            bars.show(WindowInsetsCompat.Type.systemBars())
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }
    LaunchedEffect(Pip.inPip) { if (Pip.inPip) controls = false }
    LaunchedEffect(sleep) {
        if (sleep <= 0) return@LaunchedEffect
        delay(sleep * 60_000L)
        if (status != null) slept = true
        player.pause()
        sleep = 0
    }
    // paused (by hand or by the sleep timer): the phone may turn its screen off
    LaunchedEffect(playing, status != null, failed) {
        val on = playing || status != null && !failed
        if (on) activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
        // the small window closed by hand means stop; a locked screen or another app keeps the sound when allowed
        val locked = !(context.getSystemService(Context.POWER_SERVICE) as PowerManager).isInteractive
        val closed = !locked && (Pip.inPip || System.currentTimeMillis() - Pip.leftAt < 1_000)
        if (closed || !Background.on(context)) player.pause()
        save()
    }

    // find a link that plays: every server of this source, then the same episode on other sources
    // (from a flow, not as the effect's key: the screen does not recompose while it is off, the next episode must start all the same)
    LaunchedEffect(Unit) { var tried = 0; snapshotFlow { index to attempt }.collectLatest {
        val asked = attempt != tried // the user pressed retry or picked a server: do as told
        tried = attempt
        val ep = route.episodes[index]
        val source = detail.getString("source")
        failed = false
        cause = ""
        if (position < 0) position = runCatching { ((Core.ask("resume", "url" to ep.getString("url")) as Number).toDouble() * 1000).toLong() }.getOrDefault(0)
        var lastError = ""
        var recorded = false
        var dropped = false
        val dead = HashSet<String>() // servers often share one address
        val meta = MediaMetadata.Builder().setTitle("${detail.getString("title")} · ${ep.epName()}").setArtist("Waku")
            .setArtworkUri(detail.str("poster")?.let(Uri::parse)).build()

        /** Plays the stream until the episode ends (true) or none of its links work (false). */
        suspend fun tryStream(st: JSONObject, file: String? = null): Boolean {
            val name = "${st.getString("source")} · ${st.getString("server")}"
            status = "กำลังเปิด $name"
            val all = if (file != null) listOf(JSONObject(st.toString()).put("url", Uri.fromFile(java.io.File(file)).toString()).put("referrer", "").put("userAgent", "").put("headers", org.json.JSONArray()).put("forceHls", false))
            else runCatching { Core.list("candidates", "stream" to st, "title" to detail.getString("title")) }
                .getOrElse { if (it is CancellationException) throw it; lastError = it.message ?: ""; return false }
            server = st
            links = all
            val wanted = forcedHeight
            // the same address comes with a few header sets: two tries, then move on (a dead link costs ~5 s each)
            val tries = all.groupBy { it.getString("url") }.values.flatMap { it.take(2) }
            for (c in if (wanted == null) tries else tries.sortedByDescending { it.optInt("height") == wanted }) {
                if (c.getString("url") in dead) continue
                player.playWhenReady = !slept
                var event = runCatching { engine.open(c, position, meta) { status = "ไม่มีอินเทอร์เน็ต กำลังเชื่อมต่อใหม่…" } }.getOrElse { if (it is CancellationException) throw it; it.message ?: "error" }
                val ok = event == "ready" || event == "ended"
                runCatching { Core.ask("report", "url" to c.getString("url"), "ok" to ok) }
                if (!ok) {
                    lastError = event
                    if (engine.fault.hostDown) dead.add(c.getString("url"))
                    player.stop()
                    continue
                }
                status = null
                slept = false
                val used = st.getString("source")
                if (file == null) runCatching { Core.ask("reportSource", "source" to used, "ok" to true) }
                if (used != source && notified != "$index $used") {
                    notified = "$index $used"
                    Toast.makeText(context, "เปลี่ยนไปใช้ $used", Toast.LENGTH_LONG).show()
                }
                if (!recorded) {
                    recorded = true
                    val card = JSONObject().put("source", source).put("url", detail.getString("url")).put("title", detail.getString("title")).put("poster", detail.opt("poster") ?: JSONObject.NULL)
                    if (!Incognito.on) runCatching { Core.ask("watched", "card" to card, "ep" to ep); Lib.refresh() }
                }
                if (event != "ended") event = engine.watch()
                if (event == "ended") return true
                // dropped mid-way: keep the place and try the next link
                lastError = event
                dropped = true
                position = player.currentPosition
                status = "การเชื่อมต่อขัดข้อง กำลังลองใหม่…"
            }
            return false
        }

        status = "กำลังโหลด ${ep.epName()}…"
        var done = false
        forced?.let { done = tryStream(it) }
        // on the phone already; the sites only when the file does not play
        if (forced == null) Downloads.file(ep.getString("url"))?.let { done = tryStream(JSONObject().put("source", source).put("server", "ดาวน์โหลดแล้ว"), it.getString("path")) }
        // links read from the page first; the hidden browser takes up to 25 s a server, so only two of those
        suspend fun tryAll(list: List<JSONObject>): Boolean {
            val (direct, slow) = list.partition { it.optString("rank") == "Direct" }
            return (direct + slow.take(2)).any { tryStream(it) }
        }
        suspend fun own(): Boolean = runCatching { dead.clear(); Core.list("streams", "source" to source, "url" to ep.getString("url")) }
            .onFailure { if (it is CancellationException) throw it; lastError = it.message ?: "" }
            .getOrNull()?.let { servers = it; tryAll(it) } ?: false
        // no server of this site worked: remembered for a while, unless the fault is on our side
        suspend fun gone(id: String) {
            if (!recorded && engine.online() && "cf-" !in lastError) runCatching { Core.ask("reportSource", "source" to id, "ok" to false) }
        }
        suspend fun others(): Boolean {
            val others = runCatching { Core.list("alternatives", "detail" to detail, "ep" to ep) }.getOrElse { if (it is CancellationException) throw it; emptyList() }
            for (o in others) {
                val list = runCatching { Core.list("streams", "source" to o.getString("source"), "url" to o.getString("url")) }.getOrElse { if (it is CancellationException) throw it; emptyList() }
                if (list.isNotEmpty()) servers = list
                if (tryAll(list)) return true
                gone(o.getString("source"))
            }
            return false
        }
        // it failed a moment ago: another site first, this one only when nobody else has the episode
        val avoid = !done && !asked && runCatching { Core.ask("isDown", "source" to source) == true }.getOrDefault(false)
        if (avoid) {
            status = "กำลังค้นหาแหล่งอื่น…"
            done = others()
        }
        if (!done) done = own()
        // it was playing: links expire, so ask the site for new ones and go on from the same place
        if (!done && dropped) done = own()
        if (!done && engine.waitForNetwork { status = "ไม่มีอินเทอร์เน็ต กำลังเชื่อมต่อใหม่…" }) done = own()
        if (!done) gone(source)
        if (!done && !avoid) {
            status = "กำลังค้นหาแหล่งอื่น…"
            done = others()
        }
        if (!done) {
            failed = true
            cause = lastError
            status = "ไม่สามารถเล่นวิดีโอนี้ได้\n${friendly(lastError.lineSequence().first())}"
        } else {
            save(ended = true)
            if (sleep != SLEEP_EPISODE && Prefs.autoNext && index + 1 < route.episodes.size) go(index + 1)
            else player.pause() // nothing follows: lets the screen turn off
            if (sleep == SLEEP_EPISODE) sleep = 0
        }
    } }

    // skip openings / endings by themselves (AniSkip), once each
    LaunchedEffect(Unit) { snapshotFlow { index }.collectLatest {
        skip = null
        val num = route.episodes[index].optDouble("num")
        if (num % 1.0 != 0.0) return@collectLatest
        delay(1000) // the previous episode's length stays until the new one opens
        while (status != null || player.duration <= 0) delay(500)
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
    } }
    LaunchedEffect(Unit) { while (true) { delay(5000); if (player.isPlaying) save() } }
    // friends see what is on, when the user wants that
    var told by remember { mutableStateOf(false) }
    val telling = playing && status == null && Me.json != null && Prefs.json.optBoolean("share_watching") && !Incognito.on
    LaunchedEffect(telling, index) {
        if (telling) {
            delay(15_000) // not what is only skipped over
            while (true) { Pals.tell(detail, route.episodes[index]); told = true; delay(10 * 60_000) }
        } else if (told) { delay(60_000); Pals.tell(); told = false }
    }
    DisposableEffect(Unit) { onDispose { if (told) Pals.tell() } }
    // the watch party sees this player and moves it
    DisposableEffect(Unit) {
        val seat = object : Party.Seat {
            override fun now() = Party.item(detail, route.episodes[index]).put("pos", if (status == null) player.currentPosition / 1000.0 else maxOf(position, 0) / 1000.0)
                .put("paused", !player.playWhenReady).put("loaded", status == null)
            override fun seek(to: Double) { if (status == null) player.seekTo((to * 1000).toLong().coerceIn(0, player.duration.coerceAtLeast(0))) }
            override fun pause(on: Boolean) { player.playWhenReady = !on }
            override fun rate(x: Float) { if (kotlin.math.abs(player.playbackParameters.speed - x) > 0.015f) player.setPlaybackSpeed(x) }
            override fun open(series: String, ep: String, pos: Double): Boolean {
                val i = route.episodes.indexOfFirst { it.getString("url") == ep }
                if (series != detail.getString("url") || i < 0) return false
                if (i == index) seek(pos) else { go(i); position = (pos * 1000).toLong() }
                return true
            }
        }
        Party.seat = seat
        onDispose { if (Party.seat === seat) Party.seat = null }
    }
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

    fun report() = Report.send(
        context,
        listOf(
            "เรื่อง" to detail.getString("title"), "ตอน" to episode.getString("label"), "แหล่ง" to detail.getString("source"),
            "เซิร์ฟเวอร์" to server?.let { "${it.getString("source")} · ${it.getString("server")}" }, "หน้าเว็บ" to episode.getString("url"),
        ),
        cause, if (engine.diag.source == "") "" else engine.diag.text(player), // empty until a link was tried
    )

    fun jump(seconds: Int) {
        if (status != null) return
        player.seekTo((player.currentPosition + seconds * 1000).coerceIn(0, player.duration.coerceAtLeast(0)))
        time = time.copy(first = player.currentPosition)
        touched++
    }
    fun pause() {
        if (status != null) return
        // at the end: once more from the start
        if (player.playbackState == Player.STATE_ENDED) { position = 0; attempt++; return }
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
            onFast = { if (Party.room == null) player.setPlaybackSpeed(if (it) 2f else 1f) },
        )

        val bars = (controls || status != null || menus > 0) && !Pip.inPip
        AnimatedVisibility(controls && status == null && !scrubbing, enter = fadeIn(), exit = fadeOut()) {
            Box(Modifier.fillMaxSize().background(Color(0x66000000)))
        }
        AnimatedVisibility(
            controls && status == null && !scrubbing, Modifier.align(Alignment.Center),
            enter = fadeIn() + scaleIn(initialScale = 0.9f), exit = fadeOut() + scaleOut(targetScale = 0.9f),
        ) {
            CenterButtons(
                playing, buffering, ::jump, { pause(); touched++ }, Modifier,
                if (index > 0) ({ go(index - 1) }) else null, if (index + 1 < route.episodes.size) ({ go(index + 1) }) else null,
            )
        }
        if (status == null && buffering && !controls) LoadingIndicator(Modifier.align(Alignment.Center))

        status?.let {
            Column(Modifier.align(Alignment.Center).padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                if (!failed) ContainedLoadingIndicator()
                Text(if (failed) it else Verify.note ?: it, color = Color.White, modifier = Modifier.padding(top = 12.dp), maxLines = 4, overflow = TextOverflow.Ellipsis)
                if (failed) Row {
                    TextButton({ Verify.retry(); retry(null, null) }) { Text("ลองใหม่") }
                    if (index + 1 < route.episodes.size) TextButton({ go(index + 1) }) { Text("ตอนถัดไป") }
                    TextButton({ info = true }) { Text("รายละเอียด") }
                    TextButton(::report) { Text("รายงานปัญหา") }
                }
            }
        }

        AnimatedVisibility(
            bars, Modifier.align(Alignment.TopCenter),
            enter = slideInVertically { -it } + fadeIn(), exit = slideOutVertically { -it } + fadeOut(),
        ) {
            CompositionLocalProvider(LocalContentColor provides Color.White) {
            // the phone's own bar (and its pull handle) comes over the top edge: the buttons start below where it would be
            Row(Modifier.fillMaxWidth().background(scrim(top = true)).displayCutoutPadding().windowInsetsPadding(WindowInsets.statusBarsIgnoringVisibility.only(WindowInsetsSides.Top)).padding(start = 8.dp, end = 8.dp, top = 4.dp, bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ", tint = Color.White) }
                Column(Modifier.weight(1f)) {
                    Text(detail.getString("title"), color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(listOfNotNull(episode.epName(), server?.str("source"), server?.str("server")).joinToString(" · "), color = Muted, fontSize = 12.sp)
                }
                IconButton({ together = true; controls = false }) { Icon(Icons.Outlined.Groups, "ดูด้วยกัน", tint = if (Party.room != null) Accent else Color.White) }
                IconButton({ activity.enterPictureInPictureMode(pipParams()) }) { Icon(Icons.Default.PictureInPictureAlt, "ภาพซ้อนภาพ") }
                Menu(Icons.Default.Dns, "เซิร์ฟเวอร์", { menus += it }, servers.map { it.getString("server") to { retry(it, null) } } + ("ข้อมูลการเล่น" to { info = true }))
                Menu(if (sleep == 0) Icons.Outlined.Bedtime else Icons.Default.Bedtime, "ตั้งเวลาปิด", { menus += it }, SLEEP.map { (m, name) ->
                    (if (m == sleep && m != 0) "✓ $name" else name) to { sleep = m }
                }, if (sleep != 0) Accent else Color.White)
                val heights = links.mapNotNull { it.optInt("height").takeIf { h -> h > 0 } }.distinct()
                if (heights.size > 1) Menu(Icons.Default.HighQuality, "คุณภาพ", { menus += it }, heights.map { h -> "${h}p" to { retry(server, h) } })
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

        PartyPanel(together && !Pip.inPip) { together = false }
        if (info) InfoDialog(engine, ::report) { info = false }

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

/** What the player knows about the link; can be copied into a bug report. */
@Composable
private fun InfoDialog(engine: Engine, report: () -> Unit, close: () -> Unit) {
    val clipboard = LocalContext.current.getSystemService(ClipboardManager::class.java)
    var text by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { while (true) { text = engine.diag.text(engine.player); delay(1000) } }
    AlertDialog(
        close, title = { Text("ข้อมูลการเล่น") },
        text = { Text(text, fontFamily = FontFamily.Monospace, fontSize = 12.sp, modifier = Modifier.verticalScroll(rememberScrollState())) },
        confirmButton = { TextButton({ clipboard.setPrimaryClip(ClipData.newPlainText("Waku", text)); close() }) { Text("คัดลอก") } },
        dismissButton = {
            TextButton({ close(); report() }) { Text("รายงานปัญหา") }
            TextButton(close) { Text("ปิด") }
        },
    )
}

/** Whether the sound goes on when the screen is locked or another app is opened. */
object Background {
    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun on(c: Context) = prefs(c).getBoolean("background", true)
    fun set(c: Context, on: Boolean) = prefs(c).edit().putBoolean("background", on).apply()
}

private const val SLEEP_EPISODE = -1
private val SLEEP = listOf(0 to "ปิด", SLEEP_EPISODE to "เมื่อจบตอน", 15 to "15 นาที", 30 to "30 นาที", 60 to "1 ชั่วโมง")

@Composable
private fun Menu(icon: ImageVector, label: String, opened: (Int) -> Unit, items: List<Pair<String, () -> Unit>>, tint: Color = Color.White) {
    var open by remember { mutableStateOf(false) }
    if (open) DisposableEffect(Unit) {
        opened(1)
        onDispose { opened(-1) }
    }
    Box {
        IconButton({ open = true }, enabled = items.isNotEmpty()) { Icon(icon, label, tint = if (items.isEmpty()) Color.White.copy(alpha = 0.3f) else tint) }
        DropdownMenu(open, { open = false }) {
            items.forEach { (name, pick) -> DropdownMenuItem({ Text(name) }, { open = false; pick() }) }
        }
    }
}
