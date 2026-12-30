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
import android.os.SystemClock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Request
import org.json.JSONObject

/** Looks for a newer release on GitHub; the APK itself downloads in the browser, as the system installs it. */
object Updates {
    private const val REPO = "https://github.com/sapph1rer/waku-app/"
    data class Release(val version: String, val notes: String, val url: String)

    /** The newer release found (shown as a dialog until dismissed). */
    var found by mutableStateOf<Release?>(null)
    var dismissed by mutableStateOf(false)

    fun current(context: Context): String = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()

    /** Null when up to date; throws when GitHub cannot be reached or answers oddly. */
    suspend fun check(context: Context): Release? = withContext(Dispatchers.IO) {
        val req = Request.Builder().url("https://api.github.com/repos/sapph1rer/waku-app/releases/latest")
            .header("Accept", "application/vnd.github+json").build()
        val o = Net.newCall(req).execute().use { r ->
            check(r.isSuccessful) { "GitHub ตอบ ${r.code}" }
            JSONObject(r.body!!.string())
        }
        val tag = o.optString("tag_name").removePrefix("v")
        check(tag.isNotEmpty()) { "ไม่พบเวอร์ชัน" }
        if (!newer(tag, current(context))) return@withContext null
        val assets = o.optJSONArray("assets")
        val apk = (0 until (assets?.length() ?: 0)).map { assets!!.getJSONObject(it) }.firstOrNull { it.optString("name").endsWith(".apk") }?.optString("browser_download_url")
        // only ever send the user to this repository
        val url = (apk ?: o.optString("html_url")).takeIf { it.startsWith(REPO) } ?: error("ลิงก์อัปเดตไม่ถูกต้อง")
        Release(tag, o.optString("body"), url)
    }

    /** Checks and remembers the answer; the dialog opens when there is a newer one. */
    suspend fun run(context: Context): Release? = check(context).also { found = it; dismissed = false; notify(context, it) }

    private var checkedAt = 0L

    /** Every time the app comes to the front; coming back within ten minutes is not opening it again (GitHub allows 60 questions an hour). */
    suspend fun onOpen(context: Context) {
        val now = SystemClock.elapsedRealtime()
        if (checkedAt > 0 && now - checkedAt < 10 * 60_000) return
        run(context)
        checkedAt = now
    }

    /** Stays in the notification shade after the dialog is dismissed; gone once the app is up to date. */
    private fun notify(c: Context, release: Release?) {
        val nm = c.getSystemService(NotificationManager::class.java)
        if (release == null) return nm.cancel(ID)
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        nm.createNotificationChannel(NotificationChannel("updates", "อัปเดตแอป", NotificationManager.IMPORTANCE_DEFAULT))
        val open = PendingIntent.getActivity(c, ID, Intent(Intent.ACTION_VIEW, Uri.parse(release.url)), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        nm.notify(
            ID,
            NotificationCompat.Builder(c, "updates").setSmallIcon(android.R.drawable.stat_sys_download_done).setContentTitle("Waku ${release.version} มาแล้ว")
                .setContentText("แตะเพื่อดาวน์โหลด (คุณใช้ ${current(c)})").setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true).build(),
        )
    }
    private const val ID = 1

    /** "0.10.0" > "0.9.1"; anything after a "-" is ignored. */
    fun newer(a: String, b: String): Boolean {
        val x = a.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
        val y = b.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(x.size, y.size)) {
            val c = x.getOrElse(i) { 0 }.compareTo(y.getOrElse(i) { 0 })
            if (c != 0) return c > 0
        }
        return false
    }
}

@Composable
fun UpdateDialog() {
    val release = Updates.found ?: return
    if (Updates.dismissed || Pip.active) return // not over a playing video: it shows when the player closes
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = { Updates.dismissed = true },
        title = { Text("มีเวอร์ชันใหม่ ${release.version}") },
        text = {
            Column {
                Text("คุณใช้เวอร์ชัน ${Updates.current(context)}")
                // release notes are Markdown: marks are dropped rather than drawn
                val notes = release.notes.lines().joinToString("\n") { it.trimStart('#', ' ').replace("**", "").replace("`", "") }.trim()
                if (notes.isNotEmpty()) Text(notes, Modifier.padding(top = 12.dp).heightIn(max = 240.dp).verticalScroll(rememberScrollState()), color = Muted, fontSize = 13.sp)
            }
        },
        confirmButton = {
            TextButton({
                context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(release.url)))
                Updates.dismissed = true
            }) { Text("ดาวน์โหลด") }
        },
        dismissButton = { TextButton({ Updates.dismissed = true }) { Text("ไว้ทีหลัง") } },
    )
}
