package dev.waku.app

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject

/** Episodes kept on the phone (waku-core's `download`); they are fetched only while [DownloadService] runs. */
object Downloads {
    const val OPEN = "downloads" // the notification's extra

    /** Waiting, under way or failed. */
    var jobs by mutableStateOf<List<JSONObject>>(emptyList())
        private set
    /** What is on the phone: {dir, card, picture, episodes}. */
    var series by mutableStateOf<List<JSONObject>>(emptyList())
        private set
    /** Why nothing is fetched at the moment. */
    var waiting by mutableStateOf<String?>(null)
    /** The notification was tapped. */
    var opened by mutableStateOf(false)
    private var files by mutableStateOf<Map<String, JSONObject>>(emptyMap())
    private var generation = -1L
    private val scope = CoroutineScope(Dispatchers.Main)

    fun failed(job: JSONObject) = job.getString("status") == "Failed"
    val active get() = jobs.filterNot(::failed)
    fun job(ep: String) = jobs.firstOrNull { it.getJSONObject("ep").getString("url") == ep }
    /** The downloaded episode of this page. */
    fun file(ep: String): JSONObject? = files[ep]

    /** 0..1; null while it is not known. */
    fun part(job: JSONObject): Float? = job.getLong("total").takeIf { it > 0 && job.getString("status") == "Downloading" }?.let { (job.getLong("done").toFloat() / it).coerceIn(0f, 1f) }

    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun wifiOnly(c: Context) = prefs(c).getBoolean("dl_wifi", true)
    fun setWifiOnly(c: Context, on: Boolean) = prefs(c).edit().putBoolean("dl_wifi", on).apply()

    /** Looks at the downloads; `hold` stops or starts them. Answers how many were completed since the last look. */
    suspend fun refresh(hold: Boolean? = null, reload: Boolean = false): Int {
        val r = Core.obj("dl", "hold" to hold)
        jobs = r.getJSONArray("jobs").objects()
        if (reload || r.getLong("generation") != generation) {
            generation = r.getLong("generation")
            series = Core.list("dlSeries")
            files = series.flatMap { it.getJSONArray("episodes").objects() }.associateBy { it.getString("url") }
        }
        return r.getInt("finished")
    }

    /** At the start, and whenever the app is opened: goes on with what is left. */
    suspend fun resume(c: Context) {
        refresh(reload = true)
        if (active.isNotEmpty()) start(c)
    }

    private fun start(c: Context) {
        runCatching { ContextCompat.startForegroundService(c, Intent(c, DownloadService::class.java)) }.onFailure { Log.w("waku", "downloads: $it") }
    }

    fun add(c: Context, card: JSONObject, eps: List<JSONObject>) {
        scope.launch {
            Core.ask("dlAdd", "card" to card, "eps" to JSONArray(eps))
            refresh()
            start(c)
        }
    }

    fun cancel(vararg jobs: JSONObject) { scope.launch { Core.ask("dlCancel", "ids" to JSONArray(jobs.map { it.getLong("id") })); refresh() } }

    fun delete(series: JSONObject, eps: List<JSONObject>) {
        scope.launch {
            Core.ask("dlDelete", "dir" to series.getString("dir"), "files" to JSONArray(eps.map { it.getString("file") }))
            refresh(reload = true)
        }
    }

    /** What keeps the downloads from going on now; null: nothing. */
    fun obstacle(c: Context): String? {
        val cm = c.getSystemService(ConnectivityManager::class.java)
        val net = cm.getNetworkCapabilities(cm.activeNetwork)
        return when {
            net?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) != true -> "รออินเทอร์เน็ต"
            wifiOnly(c) && !net.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) -> WIFI
            // never fills the phone up
            c.filesDir.usableSpace < 500L shl 20 -> "พื้นที่จัดเก็บเหลือน้อย"
            else -> null
        }
    }

    const val WIFI = "รอ Wi-Fi"
}

fun fileSize(bytes: Long): String = if (bytes >= 1L shl 30) "%.1f GB".format(bytes / (1L shl 30).toDouble()) else "${bytes shr 20} MB"

/** Keeps the app running, with a notification, while episodes are being downloaded. */
class DownloadService : Service() {
    private val scope = MainScope()
    private var work: Job? = null
    private var started = 0

    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        started = startId
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel("downloads", "ดาวน์โหลด", NotificationManager.IMPORTANCE_LOW))
        // refused when Android's daily time for downloads is used up: the rest waits until the app is opened again
        val ok = runCatching { ServiceCompat.startForeground(this, RUNNING, notification(), if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0) }
        if (ok.isFailure) { Log.w("waku", "downloads: ${ok.exceptionOrNull()}"); stopSelf() }
        else if (work == null) work = scope.launch { run() }
        return START_NOT_STICKY
    }

    private suspend fun run() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.cancel(FINISHED)
        val awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "waku:downloads").apply { setReferenceCounted(false) }
        var finished = 0
        var shown = ""
        try {
            while (true) {
                val waiting = Downloads.obstacle(this)
                Downloads.waiting = waiting
                finished += Downloads.refresh(hold = waiting != null)
                if (Downloads.active.isEmpty()) break
                if (waiting == null) awake.acquire(60_000) else awake.release()
                val n = notification()
                val text = n.extras.run { "${getCharSequence(Notification.EXTRA_TITLE)}${getCharSequence(Notification.EXTRA_TEXT)}${getInt(Notification.EXTRA_PROGRESS)}" }
                if (text != shown) nm.notify(RUNNING, n)
                shown = text
                delay(1000)
            }
        } finally {
            awake.release()
        }
        val failed = Downloads.jobs.size
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        if (finished + failed > 0 && (Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)) {
            val text = listOfNotNull(if (finished > 0) "สำเร็จ $finished ตอน" else null, if (failed > 0) "ไม่สำเร็จ $failed ตอน" else null).joinToString(" · ")
            nm.notify(FINISHED, builder().setSmallIcon(android.R.drawable.stat_sys_download_done).setContentTitle(if (finished > 0) "ดาวน์โหลดเสร็จแล้ว" else "ดาวน์โหลดไม่สำเร็จ").setContentText(text).setAutoCancel(true).build())
        }
        work = null
        stopSelf(started) // not when another download was asked for meanwhile
    }

    private fun builder(): NotificationCompat.Builder {
        val open = PendingIntent.getActivity(this, RUNNING, Intent(this, MainActivity::class.java).putExtra(Downloads.OPEN, true), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return NotificationCompat.Builder(this, "downloads").setContentIntent(open)
    }

    private fun notification(): Notification {
        val list = Downloads.active
        val now = list.firstOrNull { it.getString("status") != "Queued" } ?: list.firstOrNull()
        val part = now?.let(Downloads::part)
        val text = listOfNotNull(now?.getJSONObject("ep")?.epName(), Downloads.waiting ?: part?.let { "${(it * 100).toInt()}%" }, if (list.size > 1) "เหลือ ${list.size} ตอน" else null)
        return builder().setSmallIcon(android.R.drawable.stat_sys_download).setContentTitle(now?.getJSONObject("card")?.getString("title") ?: "กำลังเตรียมดาวน์โหลด").setContentText(text.joinToString(" · "))
            .setProgress(100, ((part ?: 0f) * 100).toInt(), part == null && Downloads.waiting == null).setOngoing(true).setOnlyAlertOnce(true).setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE).build()
    }

    /** Android 15 and newer: six hours a day is all a download may run unseen. */
    override fun onTimeout(startId: Int, fgsType: Int) = stopSelf()

    override fun onDestroy() {
        scope.cancel()
        // without the service nothing is fetched; what is left goes on when the app is opened
        CoroutineScope(Dispatchers.Main).launch { runCatching { Downloads.refresh(hold = true) } }
    }

    private companion object { const val RUNNING = 20; const val FINISHED = 21 }
}

/** "ตอนที่ 3 · พากย์ไทย", with its season where a page has several. */
private fun name(ep: JSONObject, seasons: Boolean) =
    listOfNotNull(if (seasons) "ซีซั่น ${ep.optInt("season")}" else null, ep.epName().replace(" (พากย์)", ""), if (ep.optBoolean("dub")) "พากย์ไทย" else null).joinToString(" · ")

@Composable
fun DownloadsScreen(nav: Nav) {
    val context = LocalContext.current
    var deleting by remember { mutableStateOf<Pair<JSONObject, List<JSONObject>>?>(null) }
    var waiting by rememberSaveable { mutableStateOf(false) } // the queue is unfolded
    val used = Downloads.series.sumOf { s -> s.getJSONArray("episodes").objects().sumOf { it.getLong("bytes") } }
    val free = remember(Downloads.series) { context.filesDir.usableSpace }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(top = 6.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Column {
                Text("ดาวน์โหลด", fontSize = 22.sp, fontWeight = FontWeight.Bold)
                Text("ใช้ไป ${fileSize(used)} · ว่าง ${fileSize(free)}", color = Muted, fontSize = 13.sp)
            }
        }
        if (Downloads.jobs.isEmpty() && Downloads.series.isEmpty()) return@Column Empty(Icons.Outlined.DownloadForOffline, "ยังไม่มีรายการดาวน์โหลด", "ดาวน์โหลดได้จากรายการตอนในหน้าอนิเมะ")
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (Downloads.waiting == Downloads.WIFI && Downloads.active.isNotEmpty()) item("wifi") {
                Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium).background(MaterialTheme.colorScheme.secondaryContainer).padding(start = 14.dp, end = 6.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("รอ Wi-Fi", Modifier.weight(1f), fontSize = 14.sp)
                    TextButton({ Downloads.setWifiOnly(context, false) }) { Text("ใช้เน็ตมือถือ") }
                }
            }
            val (queued, rest) = Downloads.jobs.partition { it.getString("status") == "Queued" }
            items(rest, key = { "job ${it.getLong("id")}" }) { j -> JobRow(j, Modifier.animateItem()) }
            if (queued.isNotEmpty()) item("queue") {
                Row(Modifier.fillMaxWidth().animateItem().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).clickable(onClickLabel = if (waiting) "ย่อ" else "แสดงตอน") { waiting = !waiting }.padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("รอคิว ${queued.size} ตอน", Modifier.weight(1f), fontSize = 15.sp, fontWeight = FontWeight.Medium)
                    TextButton({ Downloads.cancel(*queued.toTypedArray()) }) { Text("ยกเลิกทั้งหมด") }
                    Icon(if (waiting) Icons.Default.ExpandLess else Icons.Default.ExpandMore, null, Modifier.padding(8.dp), Muted)
                }
            }
            if (waiting) items(queued, key = { "job ${it.getLong("id")}" }) { j -> JobRow(j, Modifier.animateItem()) }
            items(Downloads.series, key = { it.getString("dir") }) { s -> SeriesCard(nav, s, Modifier.animateItem()) { deleting = s to it } }
        }
    }
    deleting?.let { (s, eps) ->
        AlertDialog(
            { deleting = null }, title = { Text(if (eps.size == 1) "ลบ ${eps[0].epName()}?" else "ลบทั้ง ${eps.size} ตอน?") },
            text = { Text("${s.getJSONObject("card").getString("title")}\nเพิ่มพื้นที่ว่าง ${fileSize(eps.sumOf { it.getLong("bytes") })}") },
            confirmButton = { TextButton({ Downloads.delete(s, eps); deleting = null }) { Text("ลบ") } },
            dismissButton = { TextButton({ deleting = null }) { Text("ยกเลิก") } },
        )
    }
}

@Composable
private fun JobRow(j: JSONObject, modifier: Modifier) {
    val context = LocalContext.current
    val failed = Downloads.failed(j)
    val part = Downloads.part(j)
    val text = when {
        failed -> friendly(j.str("error") ?: "ดาวน์โหลดไม่สำเร็จ")
        j.getString("status") == "Queued" -> "รอคิว"
        Downloads.waiting != null -> Downloads.waiting!!
        part != null -> "${(part * 100).toInt()}% · ${fileSize(j.getLong("bytes"))}"
        else -> "กำลังเตรียม…"
    }
    Column(modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(j.getJSONObject("card").getString("title"), fontSize = 15.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text("${name(j.getJSONObject("ep"), false)} · $text", color = if (failed) MaterialTheme.colorScheme.error else Muted, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (failed) IconButton({ Downloads.add(context, j.getJSONObject("card"), listOf(j.getJSONObject("ep"))) }) { Icon(Icons.Default.Refresh, "ลองใหม่") }
            IconButton({ Downloads.cancel(j) }) { Icon(Icons.Default.Close, if (failed) "นำออก" else "ยกเลิก", tint = Muted) }
        }
        if (!failed && j.getString("status") != "Queued") {
            val bar = Modifier.fillMaxWidth().padding(end = 12.dp, top = 6.dp)
            if (part != null || Downloads.waiting != null) LinearProgressIndicator({ part ?: 0f }, bar) else LinearProgressIndicator(bar)
        }
    }
}

@Composable
private fun SeriesCard(nav: Nav, s: JSONObject, modifier: Modifier, delete: (List<JSONObject>) -> Unit) {
    val card = s.getJSONObject("card")
    val eps = s.getJSONArray("episodes").objects()
    var open by rememberSaveable { mutableStateOf(false) }
    val seasons = eps.map { it.optInt("season") }.distinct().size > 1
    // what the player needs of a page; only the episodes that are on the phone follow each other
    fun play(ep: JSONObject) {
        val track = eps.filter { it.optBoolean("dub") == ep.optBoolean("dub") }
        val detail = JSONObject(card.toString()).put("synopsis", "").put("tags", JSONArray()).put("episodes", JSONArray(track))
        nav.go(Route.Play(detail, track, track.indexOf(ep)))
    }
    Column(modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).animateContentSize()) {
        Row(Modifier.fillMaxWidth().clickable(onClickLabel = if (open) "ย่อ" else "แสดงตอน") { open = !open }.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Poster(s.str("picture") ?: card.str("poster"), Modifier.width(64.dp).aspectRatio(0.7f).clip(RoundedCornerShape(16.dp)))
            Column(Modifier.weight(1f).padding(start = 14.dp)) {
                Text(card.getString("title"), fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text("${eps.size} ตอน · ${fileSize(eps.sumOf { it.getLong("bytes") })}", color = Muted, fontSize = 13.sp)
            }
            Icon(if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore, null, Modifier.padding(8.dp), Muted)
        }
        if (open) {
            eps.forEach { e ->
                val seen = Lib.fraction(e.getString("url"))
                Row(Modifier.fillMaxWidth().clickable(onClickLabel = "เล่น") { play(e) }.padding(start = 20.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Default.PlayArrow, null, tint = Accent)
                    Column(Modifier.weight(1f).padding(start = 14.dp, top = 6.dp, bottom = 6.dp)) {
                        Text(name(e, seasons), fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(listOfNotNull(fileSize(e.getLong("bytes")), if ((seen ?: 0f) >= 0.9f) "ดูจบแล้ว" else null).joinToString(" · "), color = Muted, fontSize = 12.sp)
                        if (seen != null && seen < 0.9f) LinearProgressIndicator({ seen }, Modifier.fillMaxWidth().padding(top = 4.dp).height(3.dp))
                    }
                    IconButton({ delete(listOf(e)) }) { Icon(Icons.Outlined.Delete, "ลบ ${e.epName()}", tint = Muted) }
                }
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)) {
                TextButton({ nav.open(card) }) { Text("เปิดหน้าอนิเมะ") }
                Spacer(Modifier.weight(1f))
                if (eps.size > 1) TextButton({ delete(eps) }) { Text("ลบทั้งหมด") }
            }
        }
    }
}

/** Which episodes to download: those already on the phone (or on their way) are ticked and fixed. */
@Composable
fun DownloadPicker(episodes: List<JSONObject>, close: () -> Unit, done: (List<JSONObject>) -> Unit) {
    val open = episodes.filter { val u = it.getString("url"); Downloads.file(u) == null && Downloads.job(u)?.let(Downloads::failed) != false }
    var picked by remember { mutableStateOf(emptySet<String>()) }
    val chosen = open.filter { it.getString("url") in picked }
    AlertDialog(
        close, title = { Text("ดาวน์โหลด") },
        text = {
            Column {
                @Composable
                fun line(text: String, detail: String?, on: Boolean, enabled: Boolean, set: (Boolean) -> Unit) =
                    Row(Modifier.fillMaxWidth().toggleable(on, enabled, Role.Checkbox, onValueChange = set).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(on, null, enabled = enabled)
                        Column(Modifier.padding(start = 12.dp)) {
                            Text(text, fontSize = 16.sp, color = if (enabled) Color.Unspecified else Muted)
                            if (detail != null) Text(detail, color = Muted, fontSize = 12.sp)
                        }
                    }
                line("เลือกทั้งหมด", null, open.isNotEmpty() && chosen.size == open.size, open.isNotEmpty()) { all -> picked = if (all) open.map { it.getString("url") }.toSet() else emptySet() }
                HorizontalDivider()
                LazyColumn(Modifier.heightIn(max = 380.dp)) {
                    items(episodes, key = { it.getString("url") }) { e ->
                        val url = e.getString("url")
                        val free = e in open
                        val seen = (Lib.fraction(url) ?: 0f) >= 0.9f
                        line(e.epName(), if (Downloads.file(url) != null) "ดาวน์โหลดแล้ว" else if (!free) "กำลังดาวน์โหลด" else if (seen) "ดูจบแล้ว" else null, !free || url in picked, free) { picked = if (it) picked + url else picked - url }
                    }
                }
            }
        },
        confirmButton = { TextButton({ close(); done(chosen) }, enabled = chosen.isNotEmpty()) { Text(if (chosen.isEmpty()) "ดาวน์โหลด" else "ดาวน์โหลด ${chosen.size} ตอน") } },
        dismissButton = { TextButton(close) { Text("ยกเลิก") } },
    )
}
