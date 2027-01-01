package dev.waku.app

import android.util.Log
import android.webkit.CookieManager
import android.widget.Toast
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.outlined.*
import androidx.compose.foundation.background
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.*
import org.json.JSONObject

/** waku-core's settings.json. */
object Prefs {
    var json by mutableStateOf(JSONObject())
    val adult get() = json.optBoolean("adult_sources")
    val autoSkip get() = json.optBoolean("auto_skip", true)
    val autoNext get() = json.optBoolean("autoplay_next", true)

    suspend fun refresh() { json = Core.obj("settings") }
    suspend fun set(key: String, value: Boolean) { json = Core.obj("set", "key" to key, "value" to value) }
}

/**
 * Goes through a source the way a viewer would (newest list, series, episode, link, player) without showing
 * the video. Up to three titles: one dead episode does not mean a dead site.
 */
private suspend fun check(engine: Engine, source: String): String {
    var why = "ไม่มีรายการ"
    val dead = HashSet<String>()
    val cards = Core.list("latest", "source" to source, "page" to 1)
    for (card in cards.take(3)) {
        try {
            val detail = Core.obj("detail", "source" to source, "url" to card.getString("url"))
            val episode = detail.getJSONArray("episodes").objects().lastOrNull() ?: continue
            for (stream in Core.list("streams", "source" to source, "url" to episode.getString("url"))) {
                val links = runCatching { Core.list("candidates", "stream" to stream, "title" to "") }
                    .getOrElse { if (it is CancellationException) throw it; why = it.message ?: why; emptyList() }
                for (link in links) {
                    if (link.getString("url") in dead) continue
                    val event = engine.open(link, 0)
                    engine.player.stop()
                    if (event == "ready") return "เล่นได้ (${stream.getString("server")})"
                    why = event
                    if (engine.fault.hostDown) dead.add(link.getString("url"))
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            why = e.message ?: why
        }
    }
    return "เล่นไม่ได้: ${why.lineSequence().first().take(90)}"
}

@Composable
fun SettingsScreen(nav: Nav) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var confirm by remember { mutableStateOf(false) }
    var size by remember { mutableStateOf<Long?>(null) }
    var cleared by remember { mutableIntStateOf(0) }
    var checking by remember { mutableStateOf(false) }
    val results = remember { mutableStateListOf<Pair<String, String>>() }
    LaunchedEffect(cleared) { size = withContext(Dispatchers.IO) { cacheSize(context) } }

    fun setAdult(on: Boolean) = scope.launch {
        Prefs.set("adult_sources", on)
        // lists saved with (or without) those sources
        clearCache()
        DataCache.clear()
        Lib.refresh()
    }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("ตั้งค่า", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 32.dp).animateContentSize()) {
            var background by remember { mutableStateOf(Background.on(context)) }
            Group("การเล่น") {
                Toggle(Icons.Outlined.FastForward, "ข้ามเพลงเปิดและเพลงปิดอัตโนมัติ", null, Prefs.autoSkip) { scope.launch { Prefs.set("auto_skip", it) } }
                Toggle(Icons.Outlined.SkipNext, "เล่นตอนถัดไปอัตโนมัติ", null, Prefs.autoNext) { scope.launch { Prefs.set("autoplay_next", it) } }
                Toggle(Icons.Outlined.Headphones, "เล่นเสียงในพื้นหลัง", "เมื่อสลับแอปหรือล็อกหน้าจอ", background) { background = it; Background.set(context, it) }
            }

            Group("ความเป็นส่วนตัว") {
                Toggle(Icons.Outlined.VisibilityOff, "หยุดบันทึกประวัติ", "ไม่เก็บประวัติการดูและการค้นหา", Incognito.on) { Incognito.set(context, it) }
            }

            var notify by remember { mutableStateOf(NewEps.enabled(context)) }
            Group("การแจ้งเตือน") {
                Toggle(Icons.Outlined.NotificationsActive, "ตอนใหม่ของเรื่องในรายการ", null, notify) { notify = it; NewEps.enable(context, it) }
                var friends by remember { mutableStateOf(Pals.enabled(context)) }
                if (Me.json != null) Toggle(Icons.Outlined.Group, "ข้อความและคำขอจากเพื่อน", null, friends) { friends = it; Pals.enable(context, it) }
            }

            Group("แหล่งที่มา") {
                Toggle(Icons.Outlined.Explicit, "เนื้อหา 18+", null, Prefs.adult) { if (it) confirm = true else setAdult(false) }
                Item(Icons.Outlined.PlayCircle, "ทดสอบแหล่งที่มา", if (checking) "กำลังทดสอบ… โปรดเปิดหน้านี้ไว้" else "อาจใช้เวลาหลายนาที", !checking) {
                    scope.launch {
                        checking = true
                        results.clear()
                        val engine = Engine(context)
                        engine.player.volume = 0f
                        try {
                            for (s in Core.list("sources")) {
                                val name = s.getString("name")
                                results.add(name to "กำลังทดสอบ…")
                                val r = runCatching { check(engine, s.getString("id")) }
                                    .getOrElse { if (it is CancellationException) throw it; "เล่นไม่ได้: ${it.message?.take(90)}" }
                                Log.i("waku", "check ${s.getString("id")}: $r")
                                if (engine.online()) runCatching { Core.ask("reportSource", "source" to s.getString("id"), "ok" to r.startsWith("เล่นได้")) }
                                results[results.lastIndex] = name to r
                            }
                        } finally {
                            engine.release()
                            checking = false
                        }
                    }
                }
                results.forEach { (name, result) ->
                    Row(Modifier.fillMaxWidth().padding(start = 56.dp, end = 16.dp, top = 4.dp, bottom = 8.dp)) {
                        Text(name, Modifier.width(110.dp), fontSize = 14.sp)
                        Text(result, color = if (result.startsWith("เล่นได้")) Color(0xFF6FD69A) else Muted, fontSize = 13.sp)
                    }
                }
            }

            var wifi by remember { mutableStateOf(Downloads.wifiOnly(context)) }
            Group("ดาวน์โหลด") {
                Item(Icons.Outlined.DownloadForOffline, "รายการดาวน์โหลด", null) { nav.go(Route.Downloads) }
                Toggle(Icons.Outlined.Wifi, "ดาวน์โหลดผ่าน Wi-Fi เท่านั้น", null, wifi) { wifi = it; Downloads.setWifiOnly(context, it) }
            }

            Group("พื้นที่จัดเก็บ") {
                Item(Icons.Outlined.CleaningServices, "ล้างแคช", size?.let { "%.1f MB".format(it / 1048576.0) } ?: "กำลังคำนวณ…") { clearAllCaches(context); cleared++ }
                Item(Icons.Outlined.Cookie, "ล้างคุกกี้", null) {
                    CookieManager.getInstance().removeAllCookies(null)
                    scope.launch { Core.ask("clearSessions"); Toast.makeText(context, "ล้างคุกกี้แล้ว", Toast.LENGTH_SHORT).show() }
                }
            }

            var status by remember { mutableStateOf<String?>(null) }
            var busy by remember { mutableStateOf(false) }
            Group("เกี่ยวกับ") {
                Item(Icons.Outlined.SystemUpdate, "ตรวจสอบอัปเดต", Updates.progress?.let { "กำลังดาวน์โหลด ${(it * 100).toInt()}%" } ?: if (busy) "กำลังตรวจสอบ…" else status ?: "เวอร์ชัน ${Updates.current(context)}", !busy) {
                    if (Updates.progress != null) { Updates.dismissed = false; return@Item }
                    scope.launch {
                        busy = true
                        status = runCatching { Updates.run(context) }
                            .map { if (it == null) "เป็นเวอร์ชันล่าสุดแล้ว (${Updates.current(context)})" else "มีเวอร์ชัน ${it.getString("version")} ให้อัปเดต" }
                            .getOrElse { if (it is CancellationException) throw it; "ตรวจสอบอัปเดตไม่ได้ โปรดลองอีกครั้ง" }
                        busy = false
                    }
                }
                Item(Icons.Outlined.BugReport, "รายงานปัญหา", null) { Report.send(context) }
            }
        }
    }

    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false },
        title = { Text("ยืนยันอายุ") },
        text = { Text("เนื้อหาในหมวดนี้มีภาพทางเพศ เหมาะสำหรับผู้ที่มีอายุ 18 ปีขึ้นไปเท่านั้น\n\nรายการและประวัติของเนื้อหา 18+ จะไม่ถูกซิงก์ไปยังบัญชี") },
        confirmButton = { TextButton({ confirm = false; setAdult(true) }) { Text("อายุ 18 ปีขึ้นไป") } },
        dismissButton = { TextButton({ confirm = false }) { Text("ยกเลิก") } },
    )
}

/** Settings that belong together, on one card. */
@Composable
fun Group(title: String?, content: @Composable ColumnScope.() -> Unit) {
    if (title == null) Spacer(Modifier.height(16.dp))
    else Text(title, color = Muted, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.fillMaxWidth().padding(start = 8.dp, top = 24.dp, bottom = 8.dp))
    Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer), content = content)
}

@Composable
private fun Label(icon: ImageVector, title: String, detail: String?, modifier: Modifier, color: Color = Color.Unspecified) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(24.dp), if (color == Color.Unspecified) Muted else color)
        Column(Modifier.padding(start = 16.dp)) {
            Text(title, fontSize = 16.sp, color = color)
            if (detail != null) Text(detail, color = Muted, fontSize = 13.sp, lineHeight = 19.sp)
        }
    }
}

@Composable
fun Item(icon: ImageVector, title: String, detail: String?, enabled: Boolean = true, color: Color = Color.Unspecified, onClick: () -> Unit) =
    Label(icon, title, detail, Modifier.fillMaxWidth().clickable(enabled, onClick = onClick).heightIn(min = 56.dp).padding(16.dp, 10.dp), color)

@Composable
fun Toggle(icon: ImageVector, title: String, detail: String?, on: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = set).heightIn(min = 56.dp).padding(16.dp, 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(icon, title, detail, Modifier.weight(1f).padding(end = 12.dp))
        Switch(on, null, thumbContent = if (on) ({ Icon(Icons.Default.Check, null, Modifier.size(16.dp)) }) else null)
    }
}
