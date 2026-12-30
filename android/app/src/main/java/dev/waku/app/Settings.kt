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
import androidx.compose.foundation.shape.CircleShape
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
            Group("การดู") {
                Toggle(Icons.Outlined.FastForward, "ข้ามเพลงเปิดและเพลงปิด", "ข้ามให้เองเมื่อรู้ช่วงเวลา ปิดแล้วยังกดปุ่มข้ามได้", Prefs.autoSkip) { scope.launch { Prefs.set("auto_skip", it) } }
                Toggle(Icons.Outlined.SkipNext, "เล่นตอนถัดไปต่อเลย", "เริ่มตอนใหม่ทันทีที่ตอนนี้จบ", Prefs.autoNext) { scope.launch { Prefs.set("autoplay_next", it) } }
                Toggle(Icons.Outlined.Headphones, "เล่นเสียงต่อเมื่อออกจากแอป", "รวมถึงตอนล็อกจอ ควบคุมได้จากการแจ้งเตือนและหูฟัง", background) { background = it; Background.set(context, it) }
            }

            Group("ความเป็นส่วนตัว") {
                Toggle(Icons.Outlined.VisibilityOff, "โหมดไม่บันทึกประวัติ", "ระหว่างเปิดอยู่จะไม่เก็บประวัติ จุดที่ดูค้าง และคำค้น ของเดิมไม่ถูกลบ", Incognito.on) { Incognito.set(context, it) }
            }

            var notify by remember { mutableStateOf(NewEps.enabled(context)) }
            Group("แจ้งเตือน") {
                Toggle(Icons.Outlined.NotificationsActive, "ตอนใหม่ของเรื่องที่บันทึก", "เช็กให้ทุก 6 ชั่วโมงเมื่อมีอินเทอร์เน็ต", notify) { notify = it; NewEps.enable(context, it) }
            }

            Group("แหล่งวิดีโอ") {
                Toggle(Icons.Outlined.Explicit, "แหล่ง 18+", "สำหรับผู้ใหญ่อายุ 18 ปีขึ้นไปเท่านั้น", Prefs.adult) { if (it) confirm = true else setAdult(false) }
                Item(Icons.Outlined.PlayCircle, "ตรวจว่าแหล่งไหนเล่นได้", if (checking) "กำลังตรวจ… อย่าเพิ่งออกจากหน้านี้" else "ลองเปิดวิดีโอจริงจากทุกแหล่งโดยไม่แสดงภาพ ใช้เวลาหลายนาที", !checking) {
                    scope.launch {
                        checking = true
                        results.clear()
                        val engine = Engine(context)
                        engine.player.volume = 0f
                        try {
                            for (s in Core.list("sources")) {
                                val name = s.getString("name")
                                results.add(name to "กำลังตรวจ…")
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
                    Row(Modifier.fillMaxWidth().padding(start = 72.dp, end = 16.dp, top = 4.dp, bottom = 8.dp)) {
                        Text(name, Modifier.width(110.dp), fontSize = 14.sp)
                        Text(result, color = if (result.startsWith("เล่นได้")) Color(0xFF6FD69A) else Muted, fontSize = 13.sp)
                    }
                }
            }

            Group("ข้อมูลในเครื่อง") {
                Item(Icons.Outlined.CleaningServices, "ล้างแคช · ${size?.let { "%.1f MB".format(it / 1048576.0) } ?: "กำลังนับ…"}", "รูปและข้อมูลที่โหลดซ้ำได้ ประวัติและรายการของคุณไม่ถูกลบ") { clearAllCaches(context); cleared++ }
                Item(Icons.Outlined.Cookie, "ล้างเซสชันเว็บ", "คุกกี้และผลตรวจ Cloudflare ซึ่งอยู่ในเครื่องนี้เท่านั้น ล้างแล้วอาจต้องยืนยันใหม่") {
                    CookieManager.getInstance().removeAllCookies(null)
                    scope.launch { Core.ask("clearSessions"); Toast.makeText(context, "ล้างเซสชันแล้ว", Toast.LENGTH_SHORT).show() }
                }
            }

            var status by remember { mutableStateOf<String?>(null) }
            var busy by remember { mutableStateOf(false) }
            Group("เกี่ยวกับแอป") {
                Item(Icons.Outlined.SystemUpdate, "ตรวจสอบอัปเดต", if (busy) "กำลังตรวจสอบ…" else status ?: "เวอร์ชันที่ใช้ ${Updates.current(context)}", !busy) {
                    scope.launch {
                        busy = true
                        status = runCatching { Updates.run(context) }
                            .map { if (it == null) "${Updates.current(context)} เป็นเวอร์ชันล่าสุดแล้ว" else "มีเวอร์ชันใหม่ ${it.version}" }
                            .getOrElse { if (it is CancellationException) throw it; "ตรวจสอบไม่ได้: ${friendly(it.message ?: "")}" }
                        busy = false
                    }
                }
                Item(Icons.Outlined.BugReport, "รายงานปัญหา", "สร้างข้อความพร้อมรุ่นแอปและรุ่นเครื่อง แล้วเลือกเองว่าจะส่งไปที่ไหน") { Report.send(context) }
            }
        }
    }

    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false },
        title = { Text("คุณอายุ 18 ปีขึ้นไปหรือไม่?") },
        text = { Text("แหล่ง 18+ มีเนื้อหาทางเพศ และจะแสดงรวมในหน้า Home และการค้นหา") },
        confirmButton = { TextButton({ confirm = false; setAdult(true) }) { Text("ฉันอายุ 18 ปีขึ้นไป") } },
        dismissButton = { TextButton({ confirm = false }) { Text("ยกเลิก") } },
    )
}

/** Settings that belong together, on one card. */
@Composable
private fun Group(title: String, content: @Composable ColumnScope.() -> Unit) {
    Text(title, color = Accent, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 8.dp, top = 20.dp, bottom = 8.dp))
    Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer), content = content)
}

@Composable
private fun Label(icon: ImageVector, title: String, detail: String, modifier: Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(40.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHighest), contentAlignment = Alignment.Center) { Icon(icon, null, Modifier.size(22.dp), Accent) }
        Column(Modifier.padding(start = 16.dp)) {
            Text(title, fontSize = 16.sp)
            Text(detail, color = Muted, fontSize = 13.sp, lineHeight = 19.sp)
        }
    }
}

@Composable
private fun Item(icon: ImageVector, title: String, detail: String, enabled: Boolean = true, onClick: () -> Unit) =
    Label(icon, title, detail, Modifier.fillMaxWidth().clickable(enabled, onClick = onClick).padding(16.dp, 12.dp))

@Composable
private fun Toggle(icon: ImageVector, title: String, detail: String, on: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().toggleable(on, role = Role.Switch, onValueChange = set).padding(16.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Label(icon, title, detail, Modifier.weight(1f).padding(end = 12.dp))
        Switch(on, null, thumbContent = if (on) ({ Icon(Icons.Default.Check, null, Modifier.size(16.dp)) }) else null)
    }
}
