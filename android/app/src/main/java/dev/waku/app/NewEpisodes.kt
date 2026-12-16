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
    /** (card, latest episode number) */
    var fresh by mutableStateOf<List<Pair<JSONObject, Int>>>(emptyList())

    private fun prefs(c: Context) = c.getSharedPreferences("waku", Context.MODE_PRIVATE)
    fun enabled(c: Context) = prefs(c).getBoolean("notify_new", true)
    fun enable(c: Context, on: Boolean) { prefs(c).edit().putBoolean("notify_new", on).apply(); schedule(c) }

    fun latest(episodes: List<JSONObject>): Int = episodes.maxOfOrNull { it.optDouble("num", 0.0).takeIf { n -> !n.isNaN() }?.toInt() ?: 0 } ?: 0

    /** The user has looked at the list: this is the newest episode they know of. */
    fun seen(c: Context, url: String, latest: Int) {
        if (latest > prefs(c).getInt("ep_$url", 0)) prefs(c).edit().putInt("ep_$url", latest).apply()
        fresh = fresh.filter { it.first.getString("url") != url }
    }

    /** Looks at each saved anime's episode list (a few at a time); notifies about new ones when asked to. */
    suspend fun scan(c: Context, notify: Boolean) {
        val adult = Core.list("sources").filter { it.getBoolean("adult") }.map { it.getString("id") }.toSet()
        val items = (Core.obj("library").optJSONArray("my_list") ?: JSONArray()).objects().filter { it.getString("source") !in adult }.take(30)
        val p = prefs(c)
        val found = ArrayList<Pair<JSONObject, Int>>()
        for (card in items) {
            val url = card.getString("url")
            val last = runCatching { latest(Core.obj("detail", "source" to card.getString("source"), "url" to url).getJSONArray("episodes").objects()) }
                .getOrElse { if (it is CancellationException) throw it; 0 }
            if (last == 0) continue
            val known = p.getInt("ep_$url", -1)
            if (known < 0) { p.edit().putInt("ep_$url", last).apply(); continue } // first look: nothing is "new" yet
            if (last > known) {
                found += card to last
                if (notify && last > p.getInt("nt_$url", 0)) { notify(c, card, last); p.edit().putInt("nt_$url", last).apply() }
            }
        }
        fresh = found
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
                .setContentText("มีตอนที่ $ep แล้ว").setContentIntent(open).setAutoCancel(true).build(),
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
            return runCatching { scan(applicationContext, true) }.fold({ Result.success() }, { if (it is CancellationException) throw it; Result.retry() })
        }
    }
}
