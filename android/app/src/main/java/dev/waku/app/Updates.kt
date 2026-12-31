package dev.waku.app

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Newer versions of the app: found on GitHub, downloaded here, handed to the system's installer (waku-core's `release`). */
object Updates {
    const val OPEN = "update" // the notification's extra
    private const val ID = 1

    /** The newer release: version, notes, size. */
    var found by mutableStateOf<JSONObject?>(null)
        private set
    var dismissed by mutableStateOf(false)
    /** 0..1 while it downloads. */
    var progress by mutableStateOf<Float?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    /** The app is on the screen: only then may it open the installer. */
    var visible = false
    private val scope = CoroutineScope(Dispatchers.Main)

    fun current(context: Context): String = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()

    private fun dir(c: Context) = File(c.cacheDir, "update")

    /** Null when up to date; throws when GitHub cannot be reached. */
    private suspend fun check(c: Context): JSONObject? = (Core.ask("update", "current" to current(c)) as JSONObject?).also {
        if (it == null) withContext(Dispatchers.IO) { dir(c).deleteRecursively() } // the one it was updated from
    }

    /** Checks and remembers the answer; the dialog opens when there is a newer one. */
    suspend fun run(context: Context): JSONObject? {
        if (progress != null) return found
        return check(context).also { found = it; dismissed = false; error = null; notify(context, it) }
    }

    private var checkedAt = 0L

    /** Every time the app comes to the front; coming back within ten minutes is not opening it again. */
    suspend fun onOpen(context: Context) {
        val now = SystemClock.elapsedRealtime()
        if (checkedAt > 0 && now - checkedAt < 10 * 60_000) return
        run(context)
        checkedAt = now
    }

    /** From the background check: each version is told once. */
    suspend fun tell(c: Context) {
        val prefs = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
        val r = check(c) ?: return notify(c, null)
        if (prefs.getString("update_told", "") == r.getString("version")) return
        notify(c, r)
        prefs.edit().putString("update_told", r.getString("version")).apply()
    }

    /** Goes on when the dialog is hidden or the app is left. */
    fun download(c: Context) {
        if (progress != null) return
        progress = 0f
        error = null
        scope.launch {
            val meter = launch {
                while (true) {
                    delay(250)
                    (Core.ask("updateProgress") as JSONArray).let { if (it.getLong(1) > 0) progress = it.getLong(0).toFloat() / it.getLong(1) }
                }
            }
            val file = runCatching { File(Core.ask("updateGet", "dir" to dir(c).path) as String) }
            meter.cancel()
            progress = null
            file.onSuccess { if (visible) install(c, it) else notify(c, found, "ดาวน์โหลดเสร็จแล้ว แตะเพื่อติดตั้ง") }
                .onFailure { error = "ดาวน์โหลดไม่สำเร็จ โปรดตรวจสอบการเชื่อมต่อแล้วลองอีกครั้ง"; dismissed = false }
        }
    }

    private fun install(c: Context, apk: File) {
        val uri = FileProvider.getUriForFile(c, "${c.packageName}.files", apk)
        runCatching { c.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)) }
            .onFailure { error = "เปิดตัวติดตั้งไม่ได้" }
    }

    /** Stays in the notification shade after the dialog is dismissed; gone once the app is up to date. */
    private fun notify(c: Context, release: JSONObject?, text: String = "แตะเพื่อดูรายละเอียด") {
        val nm = c.getSystemService(NotificationManager::class.java)
        if (release == null) return nm.cancel(ID)
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        nm.createNotificationChannel(NotificationChannel("updates", "อัปเดตแอป", NotificationManager.IMPORTANCE_DEFAULT))
        val open = PendingIntent.getActivity(c, ID, Intent(c, MainActivity::class.java).putExtra(OPEN, true), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        nm.notify(
            ID,
            NotificationCompat.Builder(c, "updates").setSmallIcon(android.R.drawable.stat_sys_download_done).setContentTitle("Waku ${release.getString("version")} พร้อมให้อัปเดต")
                .setContentText(text).setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true).build(),
        )
    }
}

@Composable
fun UpdateDialog() {
    val release = Updates.found ?: return
    if (Updates.dismissed || Pip.active) return // not over a playing video: it shows when the player closes
    val context = LocalContext.current
    val progress = Updates.progress
    AlertDialog(
        onDismissRequest = { if (progress == null) Updates.dismissed = true },
        title = { Text("อัปเดต Waku") },
        text = {
            Column {
                val size = release.optLong("size").takeIf { it > 0 }?.let { " · ${it / 1048576} MB" } ?: ""
                Text("Android ${Updates.current(context)} → ${release.getString("version")}$size", color = Muted, fontSize = 14.sp)
                Text("มีอะไรใหม่", Modifier.padding(top = 14.dp, bottom = 4.dp), fontWeight = FontWeight.SemiBold)
                Text(release.str("notes") ?: "ปรับปรุงประสิทธิภาพและแก้ไขข้อผิดพลาด", Modifier.heightIn(max = 260.dp).verticalScroll(rememberScrollState()), fontSize = 14.sp, lineHeight = 22.sp)
                if (progress != null) {
                    LinearProgressIndicator({ progress }, Modifier.fillMaxWidth().padding(top = 16.dp))
                    Text("กำลังดาวน์โหลด ${(progress * 100).toInt()}%", Modifier.padding(top = 6.dp), color = Muted, fontSize = 13.sp)
                }
                Updates.error?.let { Text(it, Modifier.padding(top = 12.dp), color = MaterialTheme.colorScheme.error, fontSize = 13.sp) }
            }
        },
        confirmButton = { if (progress == null) TextButton({ Updates.download(context.applicationContext) }) { Text(if (Updates.error == null) "อัปเดต" else "ลองอีกครั้ง") } },
        dismissButton = { TextButton({ Updates.dismissed = true }) { Text(if (progress == null) "ภายหลัง" else "ซ่อน") } },
    )
}
