package dev.waku.app

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Where a site's Cloudflare check stands, set by WebBrowser on the main thread and shown by the screens. */
object Verify {
    enum class State { IDLE, DETECTED, WAITING_FOR_USER, VERIFYING, VERIFIED, FAILED }

    /** Height (dp) of the title bar above the site's page. */
    const val BAR = 112

    var state by mutableStateOf(State.IDLE)
        private set
    var host by mutableStateOf("")
        private set
    private val no = HashMap<String, Long>() // sites the person said no to, not asked again for a while

    val active get() = state == State.DETECTED || state == State.WAITING_FOR_USER || state == State.VERIFYING

    fun idle() { state = State.IDLE }
    fun detected(site: String) { host = site; if (!active) state = State.DETECTED }
    fun waiting() { state = State.WAITING_FOR_USER }
    fun checking() { state = State.VERIFYING }
    fun passed() { state = if (active) State.VERIFIED else State.IDLE }
    fun failed() { if (active) state = State.FAILED }
    fun cancel() { no[host] = System.currentTimeMillis() + 10 * 60_000; state = State.FAILED }
    fun declined(site: String) = (no[site] ?: 0) > System.currentTimeMillis()

    /** The person asked to try again: every site may ask once more. */
    fun retry() = no.clear()

    /** For the loading texts: why it takes long. */
    val note get() = when (state) {
        State.DETECTED, State.WAITING_FOR_USER -> "$host กำลังตรวจสอบ Cloudflare…"
        State.VERIFYING -> "ผ่านแล้ว กำลังโหลดจาก $host…"
        else -> null
    }
}

/** Title bar and way out around the site's own page (WebBrowser puts the page below the bar). */
@Composable
fun VerifyScreen() {
    if (Verify.state != Verify.State.WAITING_FOR_USER && Verify.state != Verify.State.VERIFYING) return
    if (Verify.state == Verify.State.WAITING_FOR_USER) BackHandler { Verify.cancel() }
    // takes every touch: nothing below may be tapped by accident
    Box(Modifier.fillMaxSize().background(Bg).clickable(remember { androidx.compose.foundation.interaction.MutableInteractionSource() }, null) {}) {
        Row(Modifier.fillMaxWidth().height(Verify.BAR.dp).padding(horizontal = 8.dp).padding(bottom = 6.dp).displayCutoutPadding(), verticalAlignment = Alignment.Bottom) {
            IconButton({ Verify.cancel() }) { Icon(Icons.Default.Close, "ยกเลิก") }
            Column(Modifier.weight(1f)) {
                Text("ยืนยันว่าคุณไม่ใช่บอท", fontWeight = FontWeight.Bold, fontSize = 16.sp)
                Text(
                    if (Verify.state == Verify.State.VERIFYING) Verify.note ?: "" else "${Verify.host} ใช้ Cloudflare กดช่องยืนยันด้านล่าง แล้วแอปจะไปต่อเอง",
                    color = Muted, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (Verify.state == Verify.State.VERIFYING) CircularProgressIndicator(Modifier.align(Alignment.Center))
    }
}
