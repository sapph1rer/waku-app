package dev.waku.app

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import kotlinx.coroutines.*
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.work.*
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import java.io.File

/** The account's friends, and what they sent (waku-core's `Friends`). */
object Pals {
    var json by mutableStateOf<JSONObject?>(null)
        private set
    private val scope = CoroutineScope(Dispatchers.Main)
    const val OPEN = "friends" // the notification's extra
    /** A notification was tapped: the friends page is to be shown. */
    var opened by mutableStateOf(false)
    fun of(kind: String) = json?.optJSONArray(kind).objects()
    /** How much waits for an answer. */
    val news get() = of("asked").size + of("mail").size

    /** `op`: friends, addFriend, removeFriend or removeLetter; each answers all of it. */
    suspend fun ask(op: String, vararg args: Pair<String, Any?>) { json = Core.obj(op, *args) }

    suspend fun poll(context: Context) {
        schedule(context)
        if (Me.json == null) { json = null; return }
        runCatching { ask("friends") }.onFailure { if (it is CancellationException) throw it; return }
        val first = !prefs(context).contains("told_mail")
        news(context, json ?: return).let { (letters, _) ->
            if (!first) letters.firstOrNull { it.getJSONObject("body").getString("k") == "party" }?.let { Toast.makeText(context, "${it.getString("name")} ชวนคุณดูด้วยกัน", Toast.LENGTH_LONG).show() }
        }
    }

    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun enabled(c: Context) = prefs(c).getBoolean("notify_friends", true)
    fun enable(c: Context, on: Boolean) { prefs(c).edit().putBoolean("notify_friends", on).apply(); schedule(c) }

    /** The letters and requests the user has not been told of, on the screen or by a notification; now they are. */
    private fun news(c: Context, all: JSONObject): Pair<List<JSONObject>, List<JSONObject>> {
        val p = prefs(c)
        val (mail, asked) = all.optJSONArray("mail").objects() to all.optJSONArray("asked").objects()
        val (letter, people) = p.getLong("told_mail", 0) to p.getStringSet("told_asked", null).orEmpty()
        p.edit().putLong("told_mail", maxOf(letter, mail.maxOfOrNull { it.getLong("id") } ?: 0)).putStringSet("told_asked", asked.map { it.getString("username") }.toSet()).apply()
        return mail.filter { it.getLong("id") > letter } to asked.filter { it.getString("username") !in people }
    }

    /** Every 15 minutes (the least Android allows) while signed in and switched on. */
    private fun schedule(c: Context) {
        val wm = WorkManager.getInstance(c)
        if (Me.json == null || !enabled(c)) { wm.cancelUniqueWork("friends"); return }
        wm.enqueueUniquePeriodicWork(
            "friends", ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<Check>(15, TimeUnit.MINUTES).setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).build(),
        )
    }

    class Check(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        override suspend fun doWork(): Result {
            val c = applicationContext
            if (Updates.visible || Core.ask("account") == null) return Result.success() // in front it is told there
            val all = runCatching { Core.obj("friends") }.getOrElse { if (it is CancellationException) throw it; return Result.success() }
            val (letters, people) = news(c, all)
            letters.forEach {
                val b = it.getJSONObject("body")
                val party = b.getString("k") == "party"
                notify(c, "letter ${it.getLong("id")}", it.getString("name"), (if (party) "ชวนดูด้วยกัน " else "แนะนำ ") + b.getString("title"), if (party) null else b.getString("link"))
            }
            people.forEach { notify(c, "asked ${it.getString("username")}", it.getString("name"), "ส่งคำขอเป็นเพื่อน", null) }
            return Result.success()
        }
    }

    /** `link`: the show it opens; else the friends page. */
    private fun notify(c: Context, tag: String, title: String, text: String, link: String?) {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val nm = c.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("friends", "เพื่อน", NotificationManager.IMPORTANCE_DEFAULT))
        fun open(id: Int, link: String?) = PendingIntent.getActivity(
            c, id, if (link != null) Intent(Intent.ACTION_VIEW, Uri.parse(link)).setPackage(c.packageName) else Intent(c, MainActivity::class.java).putExtra(OPEN, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val base = NotificationCompat.Builder(c, "friends").setSmallIcon(android.R.drawable.stat_notify_chat).setAutoCancel(true).setGroup("friends")
        nm.notify(tag, 2, base.setContentTitle(title).setContentText(text).setContentIntent(open(tag.hashCode(), link)).build())
        // several together are one group: Android's own would only open the app
        nm.notify(3, base.setContentTitle("เพื่อน").setContentText(null).setContentIntent(open(3, null)).setGroupSummary(true).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN).build())
    }

    /** Tells friends what is on; no episode: nothing. Goes on when the player has closed. */
    fun tell(detail: JSONObject? = null, ep: JSONObject? = null) = scope.launch {
        runCatching { Core.ask("watching", "source" to detail?.getString("source"), "url" to detail?.getString("url"), "title" to detail?.getString("title"), "ep" to ep?.let { number(it) }) }
    }
}

/** 3, or 12.5 */
private fun number(ep: JSONObject) = ep.optDouble("num").let { if (it % 1.0 == 0.0) "${it.toInt()}" else "$it" }

/** Somebody's picture, else the first letter of the name. */
@Composable
fun Face(p: JSONObject, modifier: Modifier) {
    val (username, avatar) = p.getString("username") to p.optInt("avatar")
    val file by produceState<String?>(null, username, avatar) {
        value = if (avatar == 0) null else runCatching { Core.ask("pictureOf", "username" to username, "avatar" to avatar) as String }.getOrNull()
    }
    BoxWithConstraints(modifier.clip(CircleShape).background(MaterialTheme.colorScheme.primaryContainer), contentAlignment = Alignment.Center) {
        Text(p.getString("name").take(1).uppercase(), fontSize = (maxWidth.value * 0.42f).sp, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onPrimaryContainer)
        file?.let { AsyncImage(File(it), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
    }
}

@Composable
private fun Line(p: JSONObject, detail: String, color: androidx.compose.ui.graphics.Color = Muted, onClick: (() -> Unit)? = null, end: @Composable RowScope.() -> Unit = {}) {
    Row((if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).fillMaxWidth().heightIn(min = 64.dp).padding(start = 16.dp, end = 6.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Face(p, Modifier.size(42.dp))
        Column(Modifier.weight(1f).padding(horizontal = 14.dp)) {
            Text(p.getString("name"), fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, color = color, fontSize = 13.sp, lineHeight = 19.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        end()
    }
}

@Composable
fun FriendsScreen(nav: Nav) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var name by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var remove by remember { mutableStateOf<JSONObject?>(null) }
    fun ask(op: String, vararg args: Pair<String, Any?>, done: () -> Unit = {}) = scope.launch {
        busy = true
        error = null
        try { Pals.ask(op, *args); done() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = e.message }
        busy = false
    }
    fun open(link: String) = scope.launch {
        val card = runCatching { Share.card(link) }.getOrNull()
        if (card != null) nav.open(card) else Toast.makeText(context, "ไม่สามารถเปิดเรื่องนี้ได้", Toast.LENGTH_LONG).show()
    }
    LaunchedEffect(Unit) { ask("friends") }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("เพื่อน", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 32.dp).animateContentSize()) {
            fun add() { if (name.length >= 3 && !busy) ask("addFriend", "username" to name) { name = "" } }
            OutlinedTextField(
                name, { name = it.filter { c -> c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == '_' }.take(20) }, Modifier.fillMaxWidth(), singleLine = true,
                label = { Text("เพิ่มเพื่อนด้วยชื่อผู้ใช้") }, isError = error != null,
                supportingText = { Text(error ?: "ชื่อผู้ใช้ของคุณคือ ${Me.json?.str("username") ?: ""}") },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, autoCorrectEnabled = false, imeAction = ImeAction.Done), keyboardActions = KeyboardActions { add() },
                trailingIcon = { IconButton(::add, enabled = name.length >= 3 && !busy) { Icon(Icons.Outlined.PersonAdd, "เพิ่ม") } },
            )
            val asked = Pals.of("asked")
            if (asked.isNotEmpty()) Group("คำขอเป็นเพื่อน") {
                asked.forEach { p ->
                    val who = "username" to p.getString("username")
                    Line(p, "@${who.second}") {
                        IconButton({ ask("removeFriend", who) }, enabled = !busy) { Icon(Icons.Default.Close, "ปฏิเสธ", tint = Muted) }
                        FilledIconButton({ ask("addFriend", who) }, enabled = !busy) { Icon(Icons.Default.Check, "ยอมรับ") }
                    }
                }
            }
            val mail = Pals.of("mail")
            if (mail.isNotEmpty()) Group("ข้อความจากเพื่อน") {
                mail.forEach { m ->
                    val b = m.getJSONObject("body")
                    val party = b.getString("k") == "party"
                    // the picture is known when the sender is still a friend
                    val p = Pals.of("friends").firstOrNull { it.getString("username") == m.getString("username") } ?: m
                    Line(p, (if (party) "ชวนดูด้วยกัน " else "แนะนำ ") + b.getString("title"), onClick = { if (party) nav.join(b.getString("code")) else open(b.getString("link")) }) {
                        IconButton({ ask("removeLetter", "id" to m.getLong("id")) }, enabled = !busy) { Icon(Icons.Default.Close, "ลบ", tint = Muted) }
                    }
                }
            }
            val friends = Pals.of("friends")
            if (friends.isNotEmpty()) Group("เพื่อน ${friends.size} คน") {
                friends.forEach { p ->
                    val w = p.optJSONObject("watching")
                    Line(
                        p, if (w == null) "@${p.getString("username")}" else "กำลังดู ${w.getString("title")}${w.str("ep")?.let { " ตอนที่ $it" } ?: ""}", if (w == null) Muted else Accent,
                        if (w == null) null else ({ open(w.getString("link")) }),
                    ) { IconButton({ remove = p }) { Icon(Icons.Outlined.PersonRemove, "ลบเพื่อน", tint = Muted) } }
                }
            }
            val waiting = Pals.of("waiting")
            if (waiting.isNotEmpty()) Group("รอการตอบรับ") {
                waiting.forEach { p ->
                    Line(p, "@${p.getString("username")}") { TextButton({ ask("removeFriend", "username" to p.getString("username")) }, enabled = !busy) { Text("ยกเลิก") } }
                }
            }
            Group("ความเป็นส่วนตัว") {
                Toggle(Icons.Outlined.Visibility, "แสดงเรื่องที่กำลังดูให้เพื่อนเห็น", "ไม่รวมเนื้อหา 18+", Prefs.json.optBoolean("share_watching")) {
                    scope.launch { Prefs.set("share_watching", it); if (!it) Pals.tell(); Me.syncLater() }
                }
            }
        }
    }
    remove?.let { p ->
        Ask("ลบเพื่อน?", "ลบ", true, { remove = null }, { Pals.ask("removeFriend", "username" to p.getString("username")) }) { Text("${p.getString("name")} จะไม่อยู่ในรายชื่อเพื่อนของคุณอีก") }
    }
}

/** Sends something to friends, one touch each. `other`: a way that is not a friend. */
@Composable
fun SendDialog(title: String, body: JSONObject, other: Pair<String, () -> Unit>?, close: () -> Unit) {
    val scope = rememberCoroutineScope()
    val sent = remember { mutableStateMapOf<String, String>() } // username to what became of it
    AlertDialog(
        close, title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                val friends = Pals.of("friends")
                if (friends.isEmpty()) Text("ยังไม่มีเพื่อน เพิ่มเพื่อนได้ที่หน้าโปรไฟล์", color = Muted)
                friends.forEach { p ->
                    val who = p.getString("username")
                    Line(p, sent[who] ?: "@$who", if (sent[who] == "ส่งแล้ว") Accent else Muted, {
                        if (sent[who] != "ส่งแล้ว") scope.launch {
                            sent[who] = "กำลังส่ง…"
                            sent[who] = try { Core.ask("sendTo", "username" to who, "body" to body); "ส่งแล้ว" } catch (e: CancellationException) { throw e } catch (e: Exception) { e.message ?: "ส่งไม่สำเร็จ" }
                        }
                    })
                }
            }
        },
        confirmButton = { TextButton(close) { Text("ปิด") } },
        dismissButton = other?.let { (name, run) -> { TextButton({ close(); run() }) { Text(name) } } },
    )
}
