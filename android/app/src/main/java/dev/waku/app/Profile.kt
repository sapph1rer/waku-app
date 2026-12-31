package dev.waku.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.Build
import android.util.Base64
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Logout
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import kotlinx.coroutines.*
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** The Waku account on this device, if any. The app works the same without one, only not across devices. */
object Me {
    var json by mutableStateOf<JSONObject?>(null)
        private set
    var syncing by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null) // why the last sync failed
        private set
    private val scope = CoroutineScope(Dispatchers.Main) // goes on when the app is left

    suspend fun refresh() { json = Core.ask("account") as? JSONObject }

    /** Runs an account request and shows its result; the message of a failed one is for the user. */
    suspend fun ask(op: String, vararg args: Pair<String, Any?>) {
        try { Core.ask(op, *args) } finally { withContext(NonCancellable) { refresh() } } // a refused key signs this device out
    }

    /** `op`: signIn or signUp. The first sync does not depend on the form, which goes away right then. */
    suspend fun enter(op: String, username: String, password: String) {
        Core.ask(op, "username" to username, "password" to password)
        syncLater()
        refresh()
    }

    suspend fun sync() {
        if (syncing) return
        syncing = true
        try {
            refresh()
            if (json == null) return
            Lib.json = Core.obj("sync")
            problem = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            problem = e.message
        } finally {
            syncing = false
            withContext(NonCancellable) { runCatching { refresh() } }
        }
    }

    /** A moment later: the player saves where it stopped first. */
    fun syncLater() { scope.launch { delay(1200); sync() } }
}

/** The user's picture, else the first letter of the name, else a person. */
@Composable
fun Avatar(modifier: Modifier) {
    val me = Me.json
    BoxWithConstraints(modifier.clip(CircleShape).background(if (me == null) MaterialTheme.colorScheme.surfaceContainerHighest else MaterialTheme.colorScheme.primaryContainer), contentAlignment = Alignment.Center) {
        val picture = me?.str("picture")
        if (me == null) Icon(Icons.Outlined.Person, null, Modifier.fillMaxSize(0.6f), Muted)
        else if (picture == null) Text(me.getString("name").take(1).uppercase(), fontSize = (maxWidth.value * 0.42f).sp, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onPrimaryContainer)
        else {
            val key = "avatar ${me.getString("username")} ${me.getInt("avatar")}" // the file keeps its name when the picture changes
            val context = LocalContext.current
            AsyncImage(remember(key) { ImageRequest.Builder(context).data(File(picture)).memoryCacheKey(key).build() }, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        }
    }
}

/** The middle of a picture as a small square JPEG, upright, and without the place and time a photo carries. */
private suspend fun square(context: Context, uri: Uri): String = withContext(Dispatchers.IO) {
    val whole = if (Build.VERSION.SDK_INT >= 28) ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { d, info, _ ->
        d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        d.setTargetSampleSize((minOf(info.size.width, info.size.height) / 384).coerceAtLeast(1))
    } else context.contentResolver.openInputStream(uri).use { BitmapFactory.decodeStream(it) } ?: error("เปิดรูปนี้ไม่ได้")
    val out = ByteArrayOutputStream()
    ThumbnailUtils.extractThumbnail(whole, 384, 384).compress(Bitmap.CompressFormat.JPEG, 85, out)
    Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
}

@Composable
fun ProfileScreen(nav: Nav) {
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text(if (Me.json == null) "" else "โปรไฟล์", Modifier.weight(1f), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            IconButton({ nav.go(Route.Settings) }) { Icon(Icons.Outlined.Settings, "ตั้งค่า") }
        }
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 32.dp).animateContentSize(), horizontalAlignment = Alignment.CenterHorizontally) {
            val me = Me.json
            if (me == null) SignIn() else Profile(me)
        }
    }
}

@Composable
private fun PasswordField(value: String, label: String, new: Boolean, done: () -> Unit, hint: String? = null, change: (String) -> Unit) {
    var shown by remember { mutableStateOf(false) }
    OutlinedTextField(
        value, change, Modifier.fillMaxWidth().semantics { contentType = if (new) ContentType.NewPassword else ContentType.Password }, singleLine = true, label = { Text(label) },
        supportingText = hint?.let { { Text(it) } },
        visualTransformation = if (shown) VisualTransformation.None else PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done), keyboardActions = KeyboardActions { done() },
        trailingIcon = { IconButton({ shown = !shown }) { Icon(if (shown) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility, if (shown) "ซ่อนรหัสผ่าน" else "แสดงรหัสผ่าน") } },
    )
}

@Composable
private fun SignIn() {
    val scope = rememberCoroutineScope()
    var new by rememberSaveable { mutableStateOf(false) }
    var username by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") } // never written to the saved state
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val ready = !busy && username.length >= 3 && password.length >= (if (new) 8 else 1)

    fun go() {
        if (!ready) return
        scope.launch {
            busy = true
            error = null
            try {
                Me.enter(if (new) "signUp" else "signIn", username, password)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message
            } finally {
                busy = false
            }
        }
    }

    Text("Waku", fontSize = 40.sp, lineHeight = 48.sp, fontWeight = FontWeight.Black, color = Accent, modifier = Modifier.padding(top = 32.dp))
    Text(if (new) "สร้างบัญชี" else "เข้าสู่ระบบ", fontSize = 24.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(top = 28.dp))
    Text("ซิงก์รายการและประวัติการดูทุกอุปกรณ์", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(top = 4.dp, bottom = 24.dp))
    OutlinedTextField(
        username, { username = it.filter { c -> c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == '_' }.take(20) },
        Modifier.fillMaxWidth().semantics { contentType = if (new) ContentType.NewUsername else ContentType.Username }, singleLine = true, label = { Text("ชื่อผู้ใช้") },
        supportingText = if (new) ({ Text("3-20 ตัวอักษร ใช้ a-z, 0-9 และ _") }) else null,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, autoCorrectEnabled = false, imeAction = ImeAction.Next),
    )
    Spacer(Modifier.height(8.dp))
    PasswordField(password, "รหัสผ่าน", new, ::go, if (new) "อย่างน้อย 8 ตัวอักษร" else null) { password = it.take(128) }
    error?.let { Text(it, color = MaterialTheme.colorScheme.error, fontSize = 14.sp, modifier = Modifier.fillMaxWidth().padding(top = 8.dp)) }
    Button(::go, Modifier.fillMaxWidth().padding(top = 16.dp).height(54.dp), enabled = ready) {
        if (busy) CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp) else Text(if (new) "สร้างบัญชี" else "เข้าสู่ระบบ", fontSize = 16.sp)
    }
    if (new) Text("โปรดจำรหัสผ่านให้ดี หากลืมจะไม่สามารถกู้คืนบัญชีได้", color = Muted, fontSize = 13.sp, lineHeight = 19.sp, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 12.dp))
    Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(if (new) "มีบัญชีอยู่แล้ว?" else "ยังไม่มีบัญชี?", color = Muted, fontSize = 14.sp)
        TextButton({ new = !new; error = null }, enabled = !busy) { Text(if (new) "เข้าสู่ระบบ" else "สมัครสมาชิก") }
    }
}

@Composable
private fun Profile(me: JSONObject) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var dialog by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun toast(text: String?) = Toast.makeText(context, text ?: "เกิดข้อผิดพลาด โปรดลองอีกครั้ง", Toast.LENGTH_LONG).show()
    fun picture(uri: Uri?) = scope.launch {
        busy = true
        try {
            Me.ask("setAvatar", "image" to if (uri == null) "" else runCatching { square(context, uri) }.getOrElse { throw RuntimeException("ไม่สามารถใช้รูปนี้ได้") })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            toast(e.message)
        } finally {
            busy = false
        }
    }
    val picker = rememberLauncherForActivityResult(PickVisualMedia()) { if (it != null) picture(it) }
    fun pick() = picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))

    Box(Modifier.padding(top = 20.dp).bounceClick { if (!busy) pick() }.semantics { contentDescription = "เปลี่ยนรูปโปรไฟล์" }) {
        Avatar(Modifier.size(112.dp))
        Box(Modifier.align(Alignment.BottomEnd).size(36.dp).clip(CircleShape).background(Accent), contentAlignment = Alignment.Center) {
            if (busy) CircularProgressIndicator(Modifier.size(18.dp), OnAccent, 2.dp) else Icon(Icons.Outlined.PhotoCamera, null, Modifier.size(20.dp), OnAccent)
        }
    }
    Text(me.getString("name"), fontSize = 24.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 14.dp))
    Text("@${me.getString("username")}", color = Muted, fontSize = 14.sp)

    val progress = Lib.json.optJSONObject("progress")
    val (episodes, hours) = remember(progress) {
        val all = progress?.keys()?.asSequence()?.map { progress.getJSONObject(it) }?.toList().orEmpty()
        all.count { it.optDouble("dur") > 0 && it.optDouble("pos") / it.optDouble("dur") >= 0.9 } to all.sumOf { it.optDouble("pos", 0.0) } / 3600
    }
    Row(Modifier.fillMaxWidth().padding(top = 20.dp, bottom = 8.dp)) {
        listOf("${Lib.myList.size}" to "รายการ", "$episodes" to "ตอนที่ดูจบ", "%.0f".format(hours) to "ชั่วโมง").forEach { (n, what) ->
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(n, fontSize = 20.sp, fontWeight = FontWeight.Bold)
                Text(what, fontSize = 13.sp, color = Muted)
            }
        }
    }

    Group(null) {
        val at = me.optLong("synced")
        val last = if (at == 0L) "ยังไม่ได้ซิงก์" else "ล่าสุด " + Instant.ofEpochSecond(at).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("d MMM HH:mm", Locale.forLanguageTag("th")))
        Item(Icons.Outlined.Sync, "ซิงก์ข้อมูล", if (Me.syncing) "กำลังซิงก์…" else Me.problem ?: last, !Me.syncing) { scope.launch { Me.sync() } }
    }
    Group(null) {
        Item(Icons.Outlined.Badge, "ชื่อที่แสดง", me.getString("name")) { dialog = "name" }
        if (me.str("picture") != null) Item(Icons.Outlined.HideImage, "ลบรูปโปรไฟล์", null, !busy) { picture(null) }
        Item(Icons.Outlined.Key, "เปลี่ยนรหัสผ่าน", null) { dialog = "password" }
    }
    Group(null) {
        Item(Icons.AutoMirrored.Outlined.Logout, "ออกจากระบบ", null) { dialog = "out" }
        Item(Icons.Outlined.DeleteForever, "ลบบัญชี", null, color = MaterialTheme.colorScheme.error) { dialog = "delete" }
    }

    val close = { dialog = null }
    when (dialog) {
        "name" -> {
            var name by remember { mutableStateOf(me.getString("name")) }
            Ask("ชื่อที่แสดง", "บันทึก", name.isNotBlank(), close, { Me.ask("rename", "name" to name) }) {
                OutlinedTextField(name, { name = it.take(30) }, singleLine = true, label = { Text("ชื่อ") })
            }
        }
        "password" -> {
            var old by remember { mutableStateOf("") }
            var new by remember { mutableStateOf("") }
            Ask("เปลี่ยนรหัสผ่าน", "เปลี่ยน", old.isNotEmpty() && new.length >= 8, close, { Me.ask("changePassword", "old" to old, "new" to new); toast("เปลี่ยนรหัสผ่านแล้ว") }) {
                PasswordField(old, "รหัสผ่านปัจจุบัน", false, {}) { old = it.take(128) }
                PasswordField(new, "รหัสผ่านใหม่", true, {}, "อย่างน้อย 8 ตัวอักษร") { new = it.take(128) }
                Text("อุปกรณ์อื่นทั้งหมดจะออกจากระบบ", color = Muted, fontSize = 13.sp)
            }
        }
        "out" -> Ask("ออกจากระบบ?", "ออกจากระบบ", true, close, { Me.sync(); Me.ask("signOut") }) { Text("รายการและประวัติในอุปกรณ์นี้จะยังคงอยู่") }
        "delete" -> {
            var password by remember { mutableStateOf("") }
            Ask("ลบบัญชี?", "ลบบัญชี", password.isNotEmpty(), close, { Me.ask("deleteAccount", "password" to password); toast("ลบบัญชีแล้ว") }) {
                Text("บัญชีและข้อมูลที่ซิงก์ไว้จะถูกลบถาวร และไม่สามารถกู้คืนได้")
                PasswordField(password, "รหัสผ่าน", false, {}) { password = it.take(128) }
            }
        }
    }
}

/** A dialog that stays open, and says why, when its request fails. */
@Composable
private fun Ask(title: String, action: String, ready: Boolean, close: () -> Unit, run: suspend () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        { if (!busy) close() }, title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                content()
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, fontSize = 14.sp) }
            }
        },
        confirmButton = {
            TextButton({
                scope.launch {
                    busy = true
                    error = null
                    try { run(); close() } catch (e: CancellationException) { throw e } catch (e: Exception) { error = e.message }
                    busy = false
                }
            }, enabled = ready && !busy) { Text(if (busy) "รอสักครู่…" else action) }
        },
        dismissButton = { TextButton(close, enabled = !busy) { Text("ยกเลิก") } },
    )
}
