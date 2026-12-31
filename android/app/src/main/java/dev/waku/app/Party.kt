package dev.waku.app

import android.content.ClipData
import android.content.ClipboardManager
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.automirrored.outlined.Logout
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.*
import org.json.JSONObject
import kotlin.math.abs

/** Watching together: the room this phone is in. What the members say and staying in step is waku-core's `party`. */
object Party {
    /** The player, as the room needs it; times in seconds. */
    interface Seat {
        fun now(): JSONObject
        fun seek(to: Double)
        fun pause(on: Boolean)
        fun rate(x: Float)
        /** False: not one of this player's episodes. */
        fun open(series: String, ep: String, pos: Double): Boolean
    }

    var seat: Seat? = null
    var room by mutableStateOf<JSONObject?>(null)
        private set
    var chat by mutableStateOf<List<Pair<String, String>>>(emptyList())
        private set
    var busy by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    /** Another show to open. */
    var pending by mutableStateOf<JSONObject?>(null)
    var watched = 0 // panels showing the chat: no notices then
    private var said = -1L
    private val scope = CoroutineScope(Dispatchers.Main)
    private var loop: Job? = null

    fun item(detail: JSONObject, ep: JSONObject): JSONObject = JSONObject().put("source", detail.getString("source")).put("series_url", detail.getString("url"))
        .put("title", detail.getString("title")).put("poster", detail.opt("poster") ?: JSONObject.NULL).put("ep", ep)

    /** No code: a new room. */
    fun start(code: String?) = scope.launch {
        if (busy) return@launch
        busy = true
        error = null
        try {
            val name = Prefs.json.str("party_name") ?: Me.json?.str("name") ?: "ผู้ชม"
            Core.ask("partyStart", "code" to code, "name" to name)
            loop?.cancel()
            said = -1
            chat = emptyList()
            loop = scope.launch { while (step()) delay(if (seat != null) 250 else 1000) }
        } catch (e: Exception) { error = e.message }
        busy = false
    }

    fun leave() = scope.launch {
        loop?.cancel()
        room = null
        seat?.rate(1f)
        runCatching { Core.ask("partyLeave") }
    }

    fun say(text: String) = scope.launch { step("say" to text) }
    fun rejoin() = scope.launch { step("rejoin" to true) }

    /** False: there is no room any more. */
    private suspend fun step(vararg more: Pair<String, Any?>): Boolean {
        val r = try { Core.ask("party", "now" to seat?.now(), "seen" to said, *more) as JSONObject? ?: return false }
        catch (e: CancellationException) { throw e } catch (e: Exception) { return true }
        r.optJSONArray("chat")?.let { c -> chat = List(c.length()) { c.getJSONArray(it).run { getString(0) to getString(1) } } }
        said = r.getLong("said")
        room = r
        for (a in r.getJSONArray("acts").objects()) when (a.getString("a")) {
            "seek" -> seat?.seek(a.getDouble("to"))
            "paused" -> seat?.pause(a.getBoolean("on"))
            "rate" -> seat?.rate(a.getDouble("x").toFloat())
            "open" -> {
                val i = a.getJSONObject("item")
                if (seat?.open(i.getString("series_url"), i.getJSONObject("ep").getString("url"), a.getDouble("pos")) != true) pending = a
            }
            "notice" -> if (watched == 0) Toast.makeText(App.context, a.getString("text"), Toast.LENGTH_SHORT).show()
        }
        return true
    }

    /** The player's page for what the room is on. */
    suspend fun route(act: JSONObject): Route.Play? {
        val item = act.getJSONObject("item")
        val ep = item.getJSONObject("ep")
        val since = System.currentTimeMillis()
        val detail = try { Core.obj("detail", "source" to item.getString("source"), "url" to item.getString("series_url")) }
        catch (e: CancellationException) { throw e }
        catch (e: Exception) { Toast.makeText(App.context, "ไม่สามารถเปิดเรื่องนี้ได้", Toast.LENGTH_LONG).show(); return null }
        val eps = detail.getJSONArray("episodes").objects().filter { it.optBoolean("dub") == ep.optBoolean("dub") }
        val at = eps.indexOfFirst { it.getString("url") == ep.getString("url") }
        val pos = (act.getDouble("pos") * 1000).toLong() + System.currentTimeMillis() - since
        return if (at >= 0) Route.Play(detail, eps, at, pos) else Route.Play(detail, listOf(ep), 0, pos)
    }
}

@Composable
fun PartyScreen(nav: Nav) {
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("ดูด้วยกัน", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        PartyRoom(Modifier.padding(horizontal = 16.dp), true)
    }
}

/** Over the video, at the right edge. */
@Composable
fun BoxScope.PartyPanel(open: Boolean, close: () -> Unit) {
    if (open) {
        BackHandler(onBack = close)
        Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, null, onClickLabel = "ปิด", onClick = close))
    }
    AnimatedVisibility(open, Modifier.align(Alignment.CenterEnd), enter = slideInHorizontally { it } + fadeIn(), exit = slideOutHorizontally { it } + fadeOut()) {
        Surface(Modifier.width(340.dp).fillMaxHeight(), RoundedCornerShape(topStart = 20.dp, bottomStart = 20.dp), MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.95f)) {
            Column(Modifier.displayCutoutPadding().imePadding().padding(start = 16.dp, end = 16.dp, top = 12.dp)) { PartyRoom(Modifier, false) }
        }
    }
}

/** Outside a room: ways into one. Inside: its code, who is there and the chat. `rejoin`: may offer to open what is on. */
@Composable
private fun PartyRoom(modifier: Modifier, rejoin: Boolean) {
    val room = Party.room
    if (room != null) InRoom(room, modifier, rejoin) else Column(modifier) {
        var code by remember { mutableStateOf("") }
        val ready = code.count { it.isLetterOrDigit() } == 8 && !Party.busy
        fun join() { if (ready) Party.start(code) }
        Button({ Party.start(null) }, Modifier.fillMaxWidth().height(52.dp), enabled = !Party.busy) { Text("สร้างห้อง") }
        Text("หรือเข้าร่วมด้วยรหัสห้อง", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(top = 20.dp, bottom = 6.dp))
        OutlinedTextField(
            code, { code = it.uppercase().filter { c -> c.isLetterOrDigit() || c == '-' }.take(9) }, Modifier.fillMaxWidth(), singleLine = true, placeholder = { Text("K7F3-9QMX", color = Muted) },
            isError = Party.error != null, supportingText = Party.error?.let { { Text(it) } },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false, imeAction = ImeAction.Go), keyboardActions = KeyboardActions { join() },
            trailingIcon = { TextButton(::join, enabled = ready) { Text("เข้าร่วม") } },
        )
        Text("ข้อความถูกเข้ารหัสและส่งผ่าน ntfy.sh ผู้ที่มีรหัสห้องสามารถเข้าร่วมได้", color = Muted, fontSize = 13.sp, lineHeight = 19.sp, modifier = Modifier.padding(top = 12.dp))
    }
}

@Composable
private fun InRoom(room: JSONObject, modifier: Modifier, rejoin: Boolean) {
    val context = LocalContext.current
    var invite by remember { mutableStateOf(false) }
    val code = room.getString("code")
    val chat = Party.chat
    val list = rememberLazyListState()
    DisposableEffect(Unit) { Party.watched++; onDispose { Party.watched-- } }
    LaunchedEffect(chat.size, chat.lastOrNull()) { if (chat.isNotEmpty()) list.animateScrollToItem(chat.size - 1) }
    Column(modifier) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).clickable(onClickLabel = "คัดลอกรหัสห้อง") {
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Waku", code))
            }) {
                Text("รหัสห้อง", color = Muted, fontSize = 12.sp)
                Text(code, fontSize = 22.sp, fontWeight = FontWeight.SemiBold, fontFamily = FontFamily.Monospace, maxLines = 1)
            }
            if (Pals.of("friends").isNotEmpty()) IconButton({ invite = true }) { Icon(Icons.Outlined.PersonAdd, "ชวนเพื่อน") }
            IconButton({ Party.leave() }) { Icon(Icons.AutoMirrored.Outlined.Logout, "ออกจากห้อง", tint = MaterialTheme.colorScheme.error) }
        }
        Text(room.getJSONArray("members").strings().joinToString(", ").ifEmpty { "กำลังเข้าร่วม…" }, color = Muted, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp))
        if (!room.isNull("gap")) room.getDouble("gap").let { g ->
            val near = abs(g) <= 0.15
            Text(if (near) "ตรงกันแล้ว" else "%s %.1f วินาที".format(if (g > 0) "ช้ากว่า" else "เร็วกว่า", abs(g)), color = if (near) Color(0xFF7BD88F) else Accent, fontSize = 13.sp)
        }
        val on = room.str("on")
        if (rejoin) {
            if (on != null) FilledTonalButton({ Party.rejoin() }, Modifier.fillMaxWidth().padding(top = 10.dp)) {
                Icon(Icons.Default.PlayArrow, null)
                Text("ดู $on", Modifier.padding(start = 6.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            } else Text("เลือกตอนที่ต้องการเพื่อเริ่มดูพร้อมกัน", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(top = 10.dp))
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(vertical = 10.dp), list, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            itemsIndexed(chat) { _, (who, text) ->
                if (who.isEmpty()) Text(text, color = Muted, fontSize = 13.sp)
                else Column(Modifier.clip(RoundedCornerShape(14.dp)).background(Color.White.copy(alpha = 0.07f)).padding(horizontal = 12.dp, vertical = 6.dp)) {
                    Text(who, color = Accent, fontSize = 12.sp)
                    Text(text, fontSize = 15.sp)
                }
            }
        }
        var draft by remember { mutableStateOf("") }
        fun send() { if (draft.isNotBlank()) { Party.say(draft); draft = "" } }
        OutlinedTextField(
            draft, { draft = it.take(300) }, Modifier.fillMaxWidth().padding(bottom = 10.dp), singleLine = true, placeholder = { Text("พิมพ์ข้อความ", color = Muted) }, shape = RoundedCornerShape(28.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send), keyboardActions = KeyboardActions { send() },
            trailingIcon = { IconButton(::send, enabled = draft.isNotBlank()) { Icon(Icons.AutoMirrored.Filled.Send, "ส่ง") } },
        )
        if (invite) SendDialog("ชวนเพื่อน", JSONObject().put("k", "party").put("code", code).put("title", on ?: ""), null) { invite = false }
    }
}
