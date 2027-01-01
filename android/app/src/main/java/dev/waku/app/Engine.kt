package dev.waku.app

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.util.Log
import androidx.annotation.OptIn
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject
import java.net.UnknownHostException

/** What went wrong with a link; `retry`: it may pass by itself in a moment. */
enum class Fault(val label: String, val retry: Boolean) {
    NETWORK("เครือข่าย", true), DNS("DNS", true), HTTP("HTTP", false), SERVER("เซิร์ฟเวอร์ล่ม (5xx)", true),
    PLAYLIST("Playlist/ไฟล์เสีย", false), DECODER("เครื่องถอดรหัสไม่ได้", false), TIMEOUT("รอนานเกินไป", false),
    STALLED("Buffer ค้าง", true), OTHER("อื่น ๆ", false),
}

/** The host itself does not answer: the same address with other headers will not either. */
val Fault.hostDown get() = this == Fault.DNS || this == Fault.SERVER || this == Fault.TIMEOUT

fun httpCode(e: Throwable?): Int? = generateSequence(e) { it.cause }.filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()?.responseCode

fun classify(e: PlaybackException): Fault = when {
    generateSequence<Throwable>(e) { it.cause }.any { it is UnknownHostException } -> Fault.DNS
    (httpCode(e) ?: 0) >= 500 -> Fault.SERVER
    httpCode(e) != null -> Fault.HTTP
    // 2xxx loading, 3xxx parsing, 4xxx decoding (PlaybackException's own ranges)
    e.errorCode in 2001..2002 -> Fault.NETWORK
    e.errorCode in 3000..3999 -> Fault.PLAYLIST
    e.errorCode in 4000..4999 -> Fault.DECODER
    else -> Fault.OTHER
}

/** Facts about the link being played, for finding out why one does not. */
data class Diagnostics(
    val source: String = "", val server: String = "", val host: String = "", val protocol: String = "", val dns: String = "-", val http: String = "-",
    val playlist: String = "-", val startupMs: Long? = null, val retries: Int = 0, val stalls: Int = 0, val fault: String = "-",
) {
    fun text(player: Player) = buildString {
        val state = when (player.playbackState) { Player.STATE_BUFFERING -> "Buffering"; Player.STATE_READY -> "Ready"; Player.STATE_ENDED -> "Ended"; else -> "Idle" }
        appendLine("Source: $source")
        appendLine("Server: $server")
        appendLine("Host: $host")
        appendLine("Protocol: $protocol")
        appendLine("Resolution: ${player.videoSize.height.takeIf { it > 0 }?.let { "${it}p" } ?: "-"}")
        appendLine("DNS: $dns")
        appendLine("HTTP: $http")
        appendLine("Playlist: $playlist")
        appendLine("Player: $state")
        appendLine("Startup: ${startupMs?.let { "%.1fs".format(it / 1000.0) } ?: "-"}")
        appendLine("Buffer: ${(player.totalBufferedDuration / 1000)}s")
        appendLine("Retry Count: $retries")
        appendLine("Stalls: $stalls")
        append("Last error: $fault")
    }
}

/** ExoPlayer plus what one link needs: its headers, and ready / error / ended as events. */
@OptIn(UnstableApi::class)
class Engine(private val context: Context) {
    private val http = OkHttpDataSource.Factory(
        // the player's own requests, seen as they are answered
        Net.newBuilder().addInterceptor { chain -> chain.proceed(chain.request()).also { answered = it.code } }.build(),
    )
    @Volatile private var answered = 0
    private val startups = context.getSharedPreferences("startup", Context.MODE_PRIVATE)
    private val events = Channel<String>(Channel.UNLIMITED)
    var fault = Fault.OTHER
        private set
    var diag by mutableStateOf(Diagnostics())
        private set
    val player: ExoPlayer = ExoPlayer.Builder(context)
        .setMediaSourceFactory(
            DefaultMediaSourceFactory(context).setDataSourceFactory(DefaultDataSource.Factory(context, http)) // (files on the phone as well)
                // one retry: a dead link should give way to the next one quickly
                .setLoadErrorHandlingPolicy(DefaultLoadErrorHandlingPolicy(1)),
        )
        .setSeekBackIncrementMs(10_000).setSeekForwardIncrementMs(10_000)
        // pauses for calls and when headphones are pulled out; keeps the network awake with the screen off
        .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        .setHandleAudioBecomingNoisy(true)
        .setWakeMode(C.WAKE_MODE_NETWORK)
        .build()

    init {
        player.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_READY) events.trySend("ready")
                if (playbackState == Player.STATE_ENDED) events.trySend("ended")
            }

            override fun onPlayerError(error: PlaybackException) {
                fault = classify(error)
                val code = httpCode(error)
                diag = diag.copy(dns = if (fault == Fault.DNS) "Failed" else diag.dns, http = code?.toString() ?: diag.http, playlist = if (fault == Fault.PLAYLIST) "Failed" else diag.playlist, fault = "${fault.label} ${error.errorCodeName}")
                events.trySend("error ${fault.label}${code?.let { " $it" } ?: ""} (${error.errorCodeName})")
            }
        })
    }

    fun online(): Boolean {
        val cm = context.getSystemService(ConnectivityManager::class.java)
        return cm.getNetworkCapabilities(cm.activeNetwork)?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
    }

    /** False when there is a network already; else waits for one (two minutes at most) and says whether it came. */
    suspend fun waitForNetwork(onOffline: () -> Unit): Boolean {
        if (online()) return false
        onOffline()
        withTimeoutOrNull(120_000) { while (!online()) delay(1000) }
        delay(1500) // names resolve a moment later than the connection shows
        return online()
    }

    /** Opens one link; faults that pass by themselves (network, 5xx) get a second try, once there is a network. */
    suspend fun open(c: JSONObject, startMs: Long, meta: MediaMetadata = MediaMetadata.EMPTY, onOffline: () -> Unit = {}): String {
        diag = Diagnostics(c.getString("source"), c.getString("server"), Uri.parse(c.getString("url")).host ?: "")
        var event = once(c, startMs, meta)
        if (event.startsWith("error") && fault.retry) {
            if (!waitForNetwork(onOffline)) delay(800)
            diag = diag.copy(retries = diag.retries + 1)
            event = once(c, startMs, meta)
        }
        return event
    }

    /** "ready", "ended", "error …" or "timeout". */
    private suspend fun once(c: JSONObject, startMs: Long, meta: MediaMetadata): String {
        while (events.tryReceive().isSuccess) Unit
        val url = c.getString("url")
        val source = c.getString("source")
        val headers = c.getJSONArray("headers").strings()
        val hls = c.getBoolean("forceHls") || url.lowercase().substringBefore('?').endsWith(".m3u8")
        // HLS goes through the loopback proxy (adds the headers, cleans disguised segments); a downloaded one is clean
        val play = if (hls && !url.startsWith("file:")) Core.ask("proxy", "url" to url, "referrer" to c.getString("referrer"), "userAgent" to c.getString("userAgent"), "headers" to c.getJSONArray("headers")) as String else url
        http.setUserAgent(c.getString("userAgent"))
        http.setDefaultRequestProperties(
            if (hls) emptyMap()
            else headers.associate { it.substringBefore(':').trim() to it.substringAfter(':').trim() } + ("Referer" to c.getString("referrer")),
        )
        diag = diag.copy(protocol = if (hls) "HLS" else "File")
        player.setMediaItem(MediaItem.Builder().setUri(play).setMediaMetadata(meta).apply { if (hls) setMimeType(MimeTypes.APPLICATION_M3U8) }.build(), startMs)
        player.prepare()
        val began = System.currentTimeMillis()
        // as patient as this source has needed before; one that is already delivering gets longer
        val limit = (startups.getLong(source, 7_000) * 3).coerceIn(15_000, 40_000)
        val event = withTimeoutOrNull(limit) { events.receive() }
            ?: (if (player.totalBufferedDuration > 0 || player.duration > 0) withTimeoutOrNull(20_000) { events.receive() } else null)
            ?: "timeout"
        val took = System.currentTimeMillis() - began
        if (event == "timeout") {
            fault = Fault.TIMEOUT
            diag = diag.copy(fault = fault.label)
        }
        if (event == "ready") {
            startups.edit().putLong(source, (startups.getLong(source, took) + took) / 2).apply()
            diag = diag.copy(dns = "OK", http = answered.toString(), playlist = if (hls) "Success" else "-", startupMs = took)
        }
        Log.i("waku", "play $source ${c.getString("server")} hls=$hls ${url.take(120)} -> $event $took ms ${player.playerError?.cause?.message ?: ""}")
        return event
    }

    /** Waits while it plays: "ended" or "error …"; a buffer that does not grow for 25 s counts as an error too. */
    suspend fun watch(): String {
        var since = 0L
        var buffered = -1L
        while (true) {
            val e = withTimeoutOrNull(1000) { events.receive() }
            if (e == "ended" || e?.startsWith("error") == true) return e
            val at = player.bufferedPosition
            if (player.playbackState != Player.STATE_BUFFERING || at != buffered) {
                since = System.currentTimeMillis()
                buffered = at
            } else if (System.currentTimeMillis() - since > 25_000) {
                fault = Fault.STALLED
                diag = diag.copy(stalls = diag.stalls + 1, fault = fault.label)
                return "error ${fault.label}"
            }
        }
    }

    fun release() = player.release()
}

/** What the notification, lock screen, headphones and watches control: the player, with next / previous as episodes. */
@OptIn(UnstableApi::class)
private class EpisodePlayer(player: Player, private val move: (Int) -> Unit) : ForwardingPlayer(player) {
    private val steps = intArrayOf(COMMAND_SEEK_TO_NEXT, COMMAND_SEEK_TO_PREVIOUS, COMMAND_SEEK_TO_NEXT_MEDIA_ITEM, COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
    override fun getAvailableCommands(): Player.Commands = super.getAvailableCommands().buildUpon().addAll(*steps).build()
    override fun isCommandAvailable(command: Int) = command in steps || super.isCommandAvailable(command)
    override fun seekToNext() = move(1)
    override fun seekToNextMediaItem() = move(1)
    override fun seekToPrevious() = move(-1)
    override fun seekToPreviousMediaItem() = move(-1)
}

/** Holds the media session while an episode is open; Media3 makes the notification and the foreground service from it. */
class PlaybackService : MediaSessionService() {
    companion object {
        private var session: MediaSession? = null

        @OptIn(UnstableApi::class)
        fun start(context: Context, player: Player, move: (Int) -> Unit) {
            val open = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
            session = MediaSession.Builder(context, EpisodePlayer(player, move)).setSessionActivity(open).build()
            // refused when the app is not in front: then it simply plays without a notification
            runCatching { context.startService(Intent(context, PlaybackService::class.java)) }
        }

        fun stop(context: Context) {
            session?.release()
            session = null
            context.stopService(Intent(context, PlaybackService::class.java))
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        session?.let { if (!isSessionAdded(it)) addSession(it) }
        super.onStartCommand(intent, flags, startId)
        return START_NOT_STICKY
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    // swiped away from the recent apps: nothing goes on playing unseen
    override fun onTaskRemoved(rootIntent: Intent?) {
        session?.player?.pause()
        stopSelf()
    }
}
