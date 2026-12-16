package dev.waku.app

import android.util.Log
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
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
    val cards = Core.list("latest", "source" to source, "page" to 1)
    for (card in cards.take(3)) {
        try {
            val detail = Core.obj("detail", "source" to source, "url" to card.getString("url"))
            val episode = detail.getJSONArray("episodes").objects().lastOrNull() ?: continue
            for (stream in Core.list("streams", "source" to source, "url" to episode.getString("url"))) {
                val links = runCatching { Core.list("candidates", "stream" to stream, "title" to "") }
                    .getOrElse { if (it is CancellationException) throw it; why = it.message ?: why; emptyList() }
                for (link in links) {
                    val event = engine.open(link, 0)
                    engine.player.stop()
                    if (event == "ready") return "เล่นได้ (${stream.getString("server")})"
                    why = event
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
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("ตั้งค่า", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).animateContentSize()) {
            Head("การดู")
            Toggle("ข้ามเพลงเปิด/ปิดอัตโนมัติ", "ปิดแล้วยังกดปุ่มข้ามเองได้", Prefs.autoSkip) { scope.launch { Prefs.set("auto_skip", it) } }
            Toggle("เล่นตอนถัดไปอัตโนมัติ", null, Prefs.autoNext) { scope.launch { Prefs.set("autoplay_next", it) } }

            Head("แหล่ง")
            Toggle("แหล่ง 18+", "เนื้อหาสำหรับผู้ใหญ่ อายุ 18 ปีขึ้นไปเท่านั้น", Prefs.adult) { if (it) confirm = true else setAdult(false) }
            Head("แจ้งเตือน")
            var notify by remember { mutableStateOf(NewEps.enabled(context)) }
            Toggle("แจ้งเตือนตอนใหม่", "เช็กเรื่องใน My List ทุก 6 ชั่วโมง", notify) { notify = it; NewEps.enable(context, it) }

            Head("ตรวจสอบ")
            Text("ลองเปิดวิดีโอจากทุกแหล่งโดยไม่แสดงภาพ ใช้เวลาหลายนาที", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(bottom = 8.dp))
            OutlinedButton({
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
                            results[results.lastIndex] = name to r
                        }
                    } finally {
                        engine.player.release()
                        checking = false
                    }
                }
            }, enabled = !checking) { Text(if (checking) "กำลังตรวจ…" else "ตรวจว่าทุกแหล่งเล่นได้") }
            results.forEach { (name, result) ->
                Row(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                    Text(name, Modifier.width(110.dp))
                    Text(result, color = if (result.startsWith("เล่นได้")) Color(0xFF2ABD6C) else Muted, fontSize = 13.sp)
                }
            }

            Head("พื้นที่เก็บข้อมูล")
            Text("แคชตอนนี้ ${size?.let { "%.1f MB".format(it / 1048576.0) } ?: "…"}")
            Text("รูปเก็บไม่เกิน 200 MB ของเก่าถูกลบเอง ประวัติและ My List ไม่ถูกลบ", color = Muted, fontSize = 12.sp)
            OutlinedButton({ clearAllCaches(context); cleared++ }, Modifier.padding(top = 8.dp)) { Text("ล้างแคช") }

            Head("อัปเดต")
            var status by remember { mutableStateOf<String?>(null) }
            var busy by remember { mutableStateOf(false) }
            Text("เวอร์ชันที่ใช้ ${Updates.current(context)}")
            status?.let { Text(it, color = Muted, fontSize = 12.sp) }
            OutlinedButton({
                scope.launch {
                    busy = true
                    status = runCatching { Updates.run(context) }
                        .map { if (it == null) "เป็นเวอร์ชันล่าสุดแล้ว" else "มีเวอร์ชันใหม่ ${it.version}" }
                        .getOrElse { if (it is CancellationException) throw it; "ตรวจสอบไม่ได้: ${it.message}" }
                    busy = false
                }
            }, Modifier.padding(top = 8.dp), enabled = !busy) { Text(if (busy) "กำลังตรวจสอบ…" else "ตรวจสอบอัปเดต") }
            Spacer(Modifier.height(24.dp))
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

@Composable
private fun Head(text: String) = Text(text, color = Accent, fontWeight = FontWeight.Bold, modifier = Modifier.padding(top = 20.dp, bottom = 4.dp))

@Composable
private fun Toggle(title: String, detail: String?, on: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { set(!on) }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(end = 12.dp)) {
            Text(title)
            detail?.let { Text(it, color = Muted, fontSize = 12.sp) }
        }
        Switch(on, set)
    }
}
