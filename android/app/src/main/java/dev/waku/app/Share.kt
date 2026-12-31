package dev.waku.app

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONObject

/** A problem described as text the user reads, adds to and sends where they like; the app itself sends nothing. */
object Report {
    private val link = Regex("""https?://([^/\s"')]+)[^\s"')]*""")

    /** `facts`: name to value, blank ones are left out. Links in `cause` are cut to the site: they can carry the IP address and sessions. */
    fun send(context: Context, facts: List<Pair<String, String?>> = emptyList(), cause: String = "", player: String = "") {
        val text = buildString {
            appendLine("รายงานปัญหา Waku")
            appendLine("รายละเอียดปัญหา: ")
            appendLine()
            facts.forEach { (k, v) -> if (!v.isNullOrBlank()) appendLine("$k: $v") }
            if (cause.isNotBlank()) appendLine("สาเหตุ: ${cause.lines().filter { it.isNotBlank() }.joinToString("; ").replace(link, "$1").take(300)}")
            append("แอป ${Updates.current(context)} · Android ${Build.VERSION.RELEASE} · ${Build.MANUFACTURER} ${Build.MODEL}")
            if (player.isNotBlank()) append("\n\n$player")
        }
        context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), "ส่งรายงานปัญหา"))
    }
}

/** Anime sent between Waku users as waku://anime?s=<source>&u=<page>&t=<title>. 18+ sources are never shared. */
object Share {
    private val pattern = Regex("""waku://anime\?\S+""")

    /** A link waiting to be opened. */
    var pending by mutableStateOf<String?>(null)

    /** Takes the link out of a shared or pasted text, if it has one. */
    fun offer(text: String?): Boolean {
        pending = pattern.find(text ?: return false)?.value ?: return false
        return true
    }

    fun link(source: String, url: String, title: String) = Uri.Builder().scheme("waku").authority("anime")
        .appendQueryParameter("s", source).appendQueryParameter("u", url).appendQueryParameter("t", title).build().toString()

    fun send(context: Context, source: String, url: String, title: String) {
        val link = link(source, url, title)
        val text = "$title\n$link\n\nหากลิงก์เปิดไม่ได้ ให้วางข้อความนี้ในช่องค้นหาของ Waku"
        context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), "แชร์"))
    }

    /** The card a link names; null unless it is a page on one of this app's own (not 18+) sources. */
    suspend fun card(link: String): JSONObject? {
        val uri = Uri.parse(link)
        val source = uri.getQueryParameter("s") ?: return null
        val url = uri.getQueryParameter("u") ?: return null
        val known = Core.list("sources").firstOrNull { it.getString("id") == source && !it.getBoolean("adult") } ?: return null
        val page = Uri.parse(url)
        // anyone can write a link: never load an address outside the source's own site
        if (page.scheme != "https" || page.host != Uri.parse(known.getString("base")).host) return null
        return JSONObject().put("source", source).put("url", url).put("title", uri.getQueryParameter("t") ?: "").put("poster", JSONObject.NULL)
    }
}
