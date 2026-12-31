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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.work.*
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/** Anime in My List that have an episode newer than the one the user last saw. */
object NewEps {
    private var found by mutableStateOf<List<Pair<JSONObject, Int>>>(emptyList())

    /** (card, latest episode number); without those seen meanwhile, on this device or another one */
    val fresh get() = found.filter { (c, n) -> n > known(c.getString("url")) }

    /** The newest episode the user knows of. */
    private fun known(url: String) = (Notes.get("ep:$url") as? Number)?.toInt() ?: 0

    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun enabled(c: Context) = prefs(c).getBoolean("notify_new", true)
    fun enable(c: Context, on: Boolean) { prefs(c).edit().putBoolean("notify_new", on).apply(); schedule(c) }

    fun latest(episodes: List<JSONObject>): Int = episodes.maxOfOrNull { it.optDouble("num", 0.0).takeIf { n -> !n.isNaN() }?.toInt() ?: 0 } ?: 0

    /** The user has looked at the list. */
    fun seen(url: String, latest: Int) { if (Lib.has(url) && latest > known(url)) Notes.set("ep:$url", latest) }

    /** Looks at each saved anime's episode list (a few at a time); notifies about new ones when asked to. */
    suspend fun scan(c: Context, notify: Boolean) {
        val adult = Core.list("sources").filter { it.getBoolean("adult") }.map { it.getString("id") }.toSet()
        val library = Core.obj("library")
        val notes = library.optJSONObject("notes")
        val items = (library.optJSONArray("my_list") ?: JSONArray()).objects().filter { it.getString("source") !in adult }.take(30)
        val p = prefs(c)
        val news = ArrayList<Pair<JSONObject, Int>>()
        for (card in items) {
            val url = card.getString("url")
            val last = runCatching { latest(Core.obj("detail", "source" to card.getString("source"), "url" to url).getJSONArray("episodes").objects()) }
                .getOrElse { if (it is CancellationException) throw it; 0 }
            if (last == 0) continue
            val noted = notes?.optJSONObject("ep:$url")?.optInt("value", -1) ?: -1
            // up to v0.7.0 this was in the app's preferences; first look: nothing is "new" yet
            val known = if (noted >= 0) noted else p.getInt("ep_$url", last).also { Core.ask("note", "key" to "ep:$url", "value" to it) }
            if (last > known) {
                news += card to last
                if (notify && last > p.getInt("nt_$url", 0)) { notify(c, card, last); p.edit().putInt("nt_$url", last).apply() }
            }
        }
        if (!notify) Lib.refresh() // the notes from above
        found = news
    }

    private fun notify(c: Context, card: JSONObject, ep: Int) {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(c, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val nm = c.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("new_eps", "ตอนใหม่", NotificationManager.IMPORTANCE_DEFAULT))
        val link = Uri.Builder().scheme("waku").authority("anime")
            .appendQueryParameter("s", card.getString("source")).appendQueryParameter("u", card.getString("url")).appendQueryParameter("t", card.getString("title")).build()
        val open = PendingIntent.getActivity(c, card.getString("url").hashCode(), Intent(Intent.ACTION_VIEW, link).setPackage(c.packageName), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        nm.notify(
            card.getString("url").hashCode(),
            NotificationCompat.Builder(c, "new_eps").setSmallIcon(android.R.drawable.stat_notify_more).setContentTitle(card.getString("title"))
                .setContentText("ตอนที่ $ep มาแล้ว").setContentIntent(open).setAutoCancel(true).build(),
        )
    }

    /** A check every six hours while the switch is on. */
    fun schedule(c: Context) {
        val wm = WorkManager.getInstance(c)
        if (!enabled(c)) { wm.cancelUniqueWork("new_eps"); return }
        wm.enqueueUniquePeriodicWork(
            "new_eps", ExistingPeriodicWorkPolicy.KEEP,
            PeriodicWorkRequestBuilder<Check>(6, TimeUnit.HOURS).setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()).build(),
        )
    }

    class Check(c: Context, p: WorkerParameters) : CoroutineWorker(c, p) {
        override suspend fun doWork(): Result {
            if (!enabled(applicationContext)) return Result.success()
            runCatching { Core.ask("sync") } // seen on another device: nothing to tell
            return runCatching { scan(applicationContext, true) }.fold({ Result.success() }, { if (it is CancellationException) throw it; Result.retry() })
        }
    }
}
