package dev.waku.app

import android.app.Activity
import android.content.Context
import android.media.AudioManager
import android.provider.Settings.System
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.VolumeOff
import androidx.compose.material.icons.automirrored.filled.VolumeUp
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%02d:%02d".format(s / 60, s % 60)
}

/** Seconds jumped by double taps on one side; more taps while it shows add up. */
data class Jump(val seconds: Int, val tap: Int)

private data class Level(val brightness: Boolean, val value: Float)

/**
 * The touch layer over the video: tap for the controls, double tap a side to jump 10 s (the middle pauses),
 * swipe up / down on the left for brightness and on the right for volume.
 */
@Composable
fun PlayerGestures(onTap: () -> Unit, onJump: (Int) -> Unit, onPause: () -> Unit, time: () -> Pair<Long, Long>, onSeek: (Long) -> Unit) {
    val activity = LocalContext.current as Activity
    val audio = remember { activity.getSystemService(Context.AUDIO_SERVICE) as AudioManager }
    var jump by remember { mutableStateOf<Jump?>(null) }
    var level by remember { mutableStateOf<Level?>(null) }
    var touching by remember { mutableStateOf(false) }
    var scrub by remember { mutableStateOf<Pair<Long, Long>?>(null) } // where to, where from
    val now by rememberUpdatedState(time)
    val go by rememberUpdatedState(onSeek)
    val tap by rememberUpdatedState(onTap)
    val seek by rememberUpdatedState(onJump)
    val pause by rememberUpdatedState(onPause)

    fun add(side: Int) {
        val before = jump?.takeIf { it.seconds > 0 == side > 0 }
        jump = Jump((before?.seconds ?: 0) + side * 10, (before?.tap ?: 0) + 1)
        seek(side * 10)
    }
    // the screen's own brightness comes back when the player closes
    DisposableEffect(Unit) {
        onDispose { activity.window.attributes = activity.window.attributes.apply { screenBrightness = -1f } }
    }
    LaunchedEffect(jump) { if (jump != null) { delay(700); jump = null } }
    LaunchedEffect(level, touching) { if (!touching) { delay(600); level = null } }

    Box(
        Modifier.fillMaxSize()
            .pointerInput(Unit) {
                fun side(x: Float) = if (x < size.width * 0.4f) -1 else if (x > size.width * 0.6f) 1 else 0
                detectTapGestures(
                    onDoubleTap = { val s = side(it.x); if (s == 0) pause() else add(s) },
                    onTap = {
                        val s = side(it.x)
                        val j = jump
                        if (j != null && s != 0 && (s > 0) == (j.seconds > 0)) add(s) else tap()
                    },
                )
            }
            .pointerInput(Unit) {
                var from = 0L
                var length = 0L
                var moved = 0f
                detectHorizontalDragGestures(
                    onDragStart = { now().let { (p, d) -> from = p; length = d }; moved = 0f },
                    onDragEnd = { scrub?.let { go(it.first) }; scrub = null },
                    onDragCancel = { scrub = null },
                ) { change, dx ->
                    if (length <= 0) return@detectHorizontalDragGestures
                    change.consume()
                    moved += dx
                    // the whole width is two minutes: fine enough to find a scene, the bar below covers long jumps
                    scrub = (from + (moved / size.width * 120_000).toLong()).coerceIn(0, length) to from
                }
            }
            .pointerInput(Unit) {
                var brightness = false
                var value = 0f
                var active = false
                detectVerticalDragGestures(
                    onDragStart = {
                        // the very top and bottom belong to the system's own swipes
                        active = it.y > size.height * 0.08f && it.y < size.height * 0.92f
                        brightness = it.x < size.width / 2
                        value = if (brightness) {
                            activity.window.attributes.screenBrightness.takeIf { b -> b >= 0 }
                                ?: (System.getInt(activity.contentResolver, System.SCREEN_BRIGHTNESS, 128) / 255f).coerceIn(0f, 1f)
                        } else audio.getStreamVolume(AudioManager.STREAM_MUSIC) / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).toFloat()
                    },
                    onDragEnd = { touching = false },
                    onDragCancel = { touching = false },
                ) { change, dy ->
                    if (!active) return@detectVerticalDragGestures
                    change.consume()
                    touching = true
                    value = (value - dy / (size.height * 0.75f)).coerceIn(0f, 1f)
                    if (brightness) activity.window.attributes = activity.window.attributes.apply { screenBrightness = value.coerceAtLeast(0.01f) }
                    else audio.setStreamVolume(AudioManager.STREAM_MUSIC, (value * audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)).roundToInt(), 0)
                    level = Level(brightness, value)
                }
            },
    ) {
        var shownJump by remember { mutableStateOf(Jump(10, 0)) } // kept while fading out
        jump?.let { shownJump = it }
        val forward = shownJump.seconds > 0
        AnimatedVisibility(
            jump != null, Modifier.align(if (forward) Alignment.CenterEnd else Alignment.CenterStart).fillMaxHeight().fillMaxWidth(0.4f),
            enter = fadeIn(tween(100)), exit = fadeOut(tween(350)),
        ) { JumpFlash(shownJump) }

        var shownScrub by remember { mutableStateOf(0L to 0L) }
        scrub?.let { shownScrub = it }
        AnimatedVisibility(scrub != null, Modifier.align(Alignment.Center), enter = fadeIn() + scaleIn(initialScale = 0.8f), exit = fadeOut()) {
            val (to, from) = shownScrub
            val delta = (to - from) / 1000
            Column(
                Modifier.clip(RoundedCornerShape(16.dp)).background(Color(0xC0000000)).padding(horizontal = 24.dp, vertical = 12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(clock(to), color = Color.White, fontSize = 26.sp)
                Text("${if (delta >= 0) "+" else "−"}${kotlin.math.abs(delta)} วินาที", color = Accent, fontSize = 14.sp)
            }
        }

        var shownLevel by remember { mutableStateOf(Level(true, 0f)) }
        level?.let { shownLevel = it }
        AnimatedVisibility(
            level != null, Modifier.align(if (shownLevel.brightness) Alignment.CenterStart else Alignment.CenterEnd).padding(horizontal = 56.dp),
            enter = fadeIn() + scaleIn(initialScale = 0.8f), exit = fadeOut() + scaleOut(targetScale = 0.8f),
        ) { LevelBar(shownLevel) }
    }
}

/** Half a circle from the edge, a ripple per tap, three arrows running in the direction of the jump. */
@Composable
private fun JumpFlash(jump: Jump) {
    val forward = jump.seconds > 0
    val ripple = remember { Animatable(0f) }
    LaunchedEffect(jump.tap) {
        ripple.snapTo(0f)
        ripple.animateTo(1f, tween(550, easing = LinearOutSlowInEasing))
    }
    val run by rememberInfiniteTransition(label = "arrows").animateFloat(0f, 3f, infiniteRepeatable(tween(600, easing = LinearEasing)), label = "arrow")
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize().graphicsLayer { clip = true }) {
            val edge = Offset(if (forward) size.width * 1.35f else -size.width * 0.35f, size.height / 2)
            drawCircle(Color.White.copy(alpha = 0.16f), size.width * 1.25f, edge)
            drawCircle(Color.White.copy(alpha = 0.22f * (1f - ripple.value)), size.width * 1.25f * ripple.value, edge)
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Row(Modifier.graphicsLayer { scaleX = if (forward) 1f else -1f }, horizontalArrangement = Arrangement.spacedBy((-10).dp)) {
                repeat(3) { i ->
                    Icon(Icons.Default.PlayArrow, null, tint = Color.White.copy(alpha = if (run.toInt() == i) 1f else 0.35f), modifier = Modifier.size(32.dp))
                }
            }
            AnimatedContent(
                jump.seconds,
                transitionSpec = { (slideInVertically { it / 2 } + fadeIn()) togetherWith (slideOutVertically { -it / 2 } + fadeOut()) },
                label = "seconds",
            ) { Text("${if (it > 0) "+" else "−"}${kotlin.math.abs(it)} วินาที", color = Color.White, fontSize = 15.sp) }
        }
    }
}

@Composable
private fun LevelBar(level: Level) {
    val fill by animateFloatAsState(level.value, tween(90), label = "level")
    val icon = if (level.brightness) {
        if (level.value < 0.4f) Icons.Default.BrightnessLow else Icons.Default.BrightnessHigh
    } else if (level.value <= 0f) Icons.AutoMirrored.Filled.VolumeOff else Icons.AutoMirrored.Filled.VolumeUp
    Column(
        Modifier.clip(RoundedCornerShape(24.dp)).background(Color(0xB0000000)).padding(horizontal = 14.dp, vertical = 14.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("${(level.value * 100).roundToInt()}", color = Color.White, fontSize = 13.sp)
        Box(Modifier.width(6.dp).height(130.dp).clip(CircleShape).background(Color(0x44FFFFFF)), contentAlignment = Alignment.BottomCenter) {
            Box(Modifier.fillMaxWidth().fillMaxHeight(fill).background(Accent))
        }
        Icon(icon, null, tint = Color.White)
    }
}

/** Play / pause and the jumps, in the middle of the screen. */
@Composable
fun CenterButtons(playing: Boolean, onJump: (Int) -> Unit, onPause: () -> Unit, previous: (() -> Unit)?, next: (() -> Unit)?, modifier: Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(28.dp)) {
        Round(Icons.Default.SkipPrevious, "ตอนก่อนหน้า", 44, previous)
        JumpButton(-1) { onJump(-10) }
        Box(
            Modifier.size(72.dp).bounceClick(onPause).clip(CircleShape).background(Accent),
            contentAlignment = Alignment.Center,
        ) {
            AnimatedContent(playing, transitionSpec = { (scaleIn(initialScale = 0.3f) + fadeIn()) togetherWith (scaleOut(targetScale = 0.3f) + fadeOut()) }, label = "play") {
                Icon(if (it) Icons.Default.Pause else Icons.Default.PlayArrow, if (it) "หยุด" else "เล่น", tint = Color.White, modifier = Modifier.size(40.dp))
            }
        }
        JumpButton(1) { onJump(10) }
        Round(Icons.Default.SkipNext, "ตอนถัดไป", 44, next)
    }
}

@Composable
private fun Round(icon: ImageVector, label: String, size: Int, onClick: (() -> Unit)?) {
    IconButton({ onClick?.invoke() }, Modifier.size(size.dp).background(Color(0x55000000), CircleShape), enabled = onClick != null) {
        Icon(icon, label, tint = if (onClick != null) Color.White else Color(0x55FFFFFF))
    }
}

/** The 10 s button turns with each press. */
@Composable
private fun JumpButton(direction: Int, onClick: () -> Unit) {
    var turns by remember { mutableIntStateOf(0) }
    val angle by animateFloatAsState(turns * 360f * direction, tween(450, easing = FastOutSlowInEasing), label = "turn")
    IconButton({ turns++; onClick() }, Modifier.size(52.dp).background(Color(0x55000000), CircleShape)) {
        Icon(
            if (direction > 0) Icons.Default.Forward10 else Icons.Default.Replay10, if (direction > 0) "ข้าม 10 วินาที" else "ย้อน 10 วินาที",
            tint = Color.White, modifier = Modifier.size(32.dp).graphicsLayer { rotationZ = angle },
        )
    }
}

/** Position, buffered part and a thumb that grows under the finger, with the time it would jump to above it. */
@Composable
fun SeekBar(position: Long, buffered: Long, duration: Long, onDragging: (Boolean) -> Unit, onSeek: (Long) -> Unit, modifier: Modifier = Modifier) {
    var drag by remember { mutableStateOf<Float?>(null) }
    val length = duration.coerceAtLeast(1).toFloat()
    val played = drag ?: (position / length).coerceIn(0f, 1f)
    val grow by animateFloatAsState(if (drag != null) 1f else 0f, spring(Spring.DampingRatioMediumBouncy), label = "thumb")
    val seek by rememberUpdatedState(onSeek)
    val dragging by rememberUpdatedState(onDragging)
    val total by rememberUpdatedState(duration)

    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Text(clock(drag?.let { (it * length).toLong() } ?: position), color = Color.White, fontSize = 13.sp)
        BoxWithConstraints(Modifier.weight(1f).padding(horizontal = 14.dp).height(48.dp)) {
            val width = maxWidth
            Canvas(
                Modifier.fillMaxSize()
                    .pointerInput(Unit) {
                        detectTapGestures { seek(((it.x / size.width).coerceIn(0f, 1f) * total).toLong()) }
                    }
                    .pointerInput(Unit) {
                        detectHorizontalDragGestures(
                            onDragStart = { drag = (it.x / size.width).coerceIn(0f, 1f); dragging(true) },
                            onDragEnd = { drag?.let { seek((it * total).toLong()) }; drag = null; dragging(false) },
                            onDragCancel = { drag = null; dragging(false) },
                        ) { change, _ -> change.consume(); drag = (change.position.x / size.width).coerceIn(0f, 1f) }
                    },
            ) {
                val h = (4 + 3 * grow).dp.toPx()
                val top = (size.height - h) / 2
                val round = CornerRadius(h / 2)
                drawRoundRect(Color(0x44FFFFFF), Offset(0f, top), Size(size.width, h), round)
                drawRoundRect(Color(0x77FFFFFF), Offset(0f, top), Size(size.width * (buffered / length).coerceIn(0f, 1f), h), round)
                drawRoundRect(Accent, Offset(0f, top), Size(size.width * played, h), round)
                val thumb = Offset(size.width * played, size.height / 2)
                drawCircle(Accent.copy(alpha = 0.3f), 16.dp.toPx() * grow, thumb)
                drawCircle(Accent, (7 + 3 * grow).dp.toPx(), thumb)
            }
            drag?.let {
                Text(
                    clock((it * length).toLong()), color = Color.White, fontSize = 16.sp,
                    modifier = Modifier.offset(x = (width * it - 34.dp).coerceIn(0.dp, width - 68.dp), y = (-34).dp)
                        .background(Color(0xCC000000), RoundedCornerShape(8.dp)).padding(horizontal = 12.dp, vertical = 6.dp),
                )
            }
        }
        Text(clock(duration), color = Color.White, fontSize = 13.sp)
    }
}

fun scrim(top: Boolean): Brush = Brush.verticalGradient(
    if (top) listOf(Color(0xCC000000), Color.Transparent) else listOf(Color.Transparent, Color(0xCC000000)),
)
