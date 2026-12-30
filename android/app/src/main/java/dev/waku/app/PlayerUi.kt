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
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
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
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.sqrt
import kotlin.math.roundToInt

fun clock(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%02d:%02d".format(s / 60, s % 60)
}

/** Seconds jumped by double taps on one side; more taps while it shows add up. [at] is where the finger landed. */
data class Jump(val seconds: Int, val tap: Int, val at: Offset = Offset.Zero)

private data class Level(val brightness: Boolean, val value: Float)

/** The top of the system's brightness setting; many phones use more than 255 steps. */
private fun brightnessMax(context: Context): Int {
    val id = context.resources.getIdentifier("config_screenBrightnessSettingMaximum", "integer", "android")
    return if (id != 0) context.resources.getInteger(id).coerceAtLeast(1) else 255
}

/**
 * The touch layer over the video: tap for the controls, double tap a side to jump 10 s (every further tap adds
 * 10 more, the middle pauses), swipe sideways to seek, up / down for brightness (left) and volume (right).
 */
@Composable
fun PlayerGestures(onTap: () -> Unit, onSwipe: () -> Unit, onJump: (Int) -> Unit, onPause: () -> Unit, time: () -> Triple<Long, Long, Long>, onSeek: (Long) -> Unit, onFast: (Boolean) -> Unit) {
    val activity = LocalContext.current as Activity
    val audio = remember { activity.getSystemService(Context.AUDIO_SERVICE) as AudioManager }
    val scope = rememberCoroutineScope()
    var jump by remember { mutableStateOf<Jump?>(null) }
    var level by remember { mutableStateOf<Level?>(null) }
    var touching by remember { mutableStateOf(false) }
    var scrub by remember { mutableStateOf<Pair<Long, Long>?>(null) } // where to, where from
    val now by rememberUpdatedState(time)
    val go by rememberUpdatedState(onSeek)
    val tap by rememberUpdatedState(onTap)
    val swipe by rememberUpdatedState(onSwipe)
    val seek by rememberUpdatedState(onJump)
    val pause by rememberUpdatedState(onPause)
    val fastSpeed by rememberUpdatedState(onFast)
    var fast by remember { mutableStateOf(false) }

    fun add(side: Int, at: Offset) {
        val before = jump?.takeIf { it.seconds > 0 == side > 0 }
        jump = Jump((before?.seconds ?: 0) + side * 10, (before?.tap ?: 0) + 1, at)
        swipe()
        seek(side * 10)
    }
    // the screen's own brightness comes back when the player closes
    DisposableEffect(Unit) {
        onDispose { activity.window.attributes = activity.window.attributes.apply { screenBrightness = -1f } }
    }
    LaunchedEffect(jump) { if (jump != null) { delay(800); jump = null } }
    LaunchedEffect(level, touching) { if (!touching) { delay(600); level = null } }

    Box(
        Modifier.fillMaxSize()
            // taps are told apart here: the built-in double tap only counts every second tap of a quick series
            .pointerInput(Unit) {
                var pending: Job? = null
                var lastSide = 0
                detectTapGestures(
                    // hold to run at 2x, let go to come back
                    onPress = { tryAwaitRelease(); if (fast) { fast = false; fastSpeed(false) } },
                    onLongPress = { fast = true; fastSpeed(true); swipe() },
                    onTap = {
                    val side = if (it.x < size.width * 0.4f) -1 else if (it.x > size.width * 0.6f) 1 else 0
                    val running = jump
                    if (side != 0 && running != null && (running.seconds > 0) == (side > 0)) {
                        add(side, it)
                    } else if (pending?.isActive == true && side == lastSide) {
                        pending?.cancel()
                        if (side == 0) pause() else add(side, it)
                    } else {
                        pending?.cancel()
                        lastSide = side
                        pending = scope.launch { delay(260); tap() }
                    }
                })
            }
            // one detector for both directions: the first movement decides which, so they never fight
            .pointerInput(Unit) {
                var axis = 0 // 1 sideways, 2 up/down, -1 ignored
                var start = Offset.Zero
                var moved = Offset.Zero
                var from = 0L
                var length = 0L
                var brightness = false
                var value = 0f
                var step = -1
                fun end(apply: Boolean) {
                    if (apply) scrub?.let { go(it.first) }
                    scrub = null
                    touching = false
                }
                detectDragGestures(
                    onDragStart = { start = it; moved = Offset.Zero; axis = 0 },
                    onDragEnd = { end(true) },
                    onDragCancel = { end(false) },
                ) { change, amount ->
                    change.consume()
                    moved += amount
                    // the first event can carry no movement at all: wait for enough of it to tell the direction
                    if (axis == 0 && moved.getDistance() < 8.dp.toPx()) return@detectDragGestures
                    if (axis == 0) {
                        // the very top and bottom belong to the system's own swipes
                        axis = if (start.y < size.height * 0.08f || start.y > size.height * 0.92f) -1
                        else if (abs(moved.x) > abs(moved.y)) 1 else 2
                        if (axis == 1) now().let { (p, _, d) -> from = p; length = d }
                        if (axis == 2) {
                            brightness = start.x < size.width / 2
                            step = -1
                            value = if (brightness) {
                                // the bar follows what the eye sees: half way up is a quarter of the light
                                sqrt(
                                    activity.window.attributes.screenBrightness.takeIf { b -> b >= 0 }
                                        ?: (System.getInt(activity.contentResolver, System.SCREEN_BRIGHTNESS, 128) / brightnessMax(activity).toFloat()).coerceIn(0f, 1f),
                                )
                            } else audio.getStreamVolume(AudioManager.STREAM_MUSIC) / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).toFloat()
                        }
                        if (axis > 0) swipe()
                    }
                    if (axis == 1 && length > 0) {
                        // the whole width is two minutes: fine enough to find a scene, the bar below covers long jumps
                        scrub = (from + (moved.x / size.width * 120_000).toLong()).coerceIn(0, length) to from
                    } else if (axis == 2) {
                        touching = true
                        value = (value - amount.y / (size.height * 0.6f)).coerceIn(0f, 1f)
                        val next = if (brightness) (value * 100).roundToInt() else (value * audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)).roundToInt()
                        if (next != step) { // only real changes: setting these on every move stutters
                            step = next
                            if (brightness) activity.window.attributes = activity.window.attributes.apply { screenBrightness = (value * value).coerceAtLeast(0.01f) }
                            else audio.setStreamVolume(AudioManager.STREAM_MUSIC, next, 0)
                        }
                        level = Level(brightness, value)
                    }
                }
            },
    ) {
        var shownJump by remember { mutableStateOf(Jump(10, 0)) } // kept while fading out
        jump?.let { shownJump = it }
        val forward = shownJump.seconds > 0
        AnimatedVisibility(
            jump != null, Modifier.align(if (forward) Alignment.CenterEnd else Alignment.CenterStart).fillMaxHeight().fillMaxWidth(0.4f),
            enter = fadeIn(tween(80)), exit = fadeOut(tween(300)),
        ) { JumpFlash(shownJump) }

        AnimatedVisibility(fast, Modifier.align(Alignment.TopCenter).padding(top = 28.dp), enter = fadeIn() + scaleIn(initialScale = 0.8f), exit = fadeOut()) {
            val run by rememberInfiniteTransition(label = "fast").animateFloat(0f, 3f, infiniteRepeatable(tween(600, easing = LinearEasing)), label = "arrows")
            Row(Modifier.clip(RoundedCornerShape(20.dp)).background(Color(0x99000000)).padding(horizontal = 14.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("2x", color = Color.White, fontSize = 15.sp)
                repeat(3) { i -> Icon(Icons.Default.PlayArrow, null, tint = Color.White.copy(alpha = if (run.toInt() == i) 1f else 0.35f), modifier = Modifier.size(18.dp)) }
            }
        }

        // seeking: the time at the top and a thin line at the bottom, the picture stays clear
        var shownScrub by remember { mutableStateOf(0L to 0L) }
        scrub?.let { shownScrub = it }
        AnimatedVisibility(scrub != null, Modifier.fillMaxSize(), enter = fadeIn(tween(100)), exit = fadeOut()) {
            val (to, from) = shownScrub
            val delta = (to - from) / 1000
            val length = now().third.coerceAtLeast(1)
            Box(Modifier.fillMaxSize()) {
                Column(Modifier.align(Alignment.TopCenter).padding(top = 28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    val shadow = TextStyle(shadow = Shadow(Color.Black, blurRadius = 12f))
                    Text(clock(to), color = Color.White, fontSize = 30.sp, style = shadow)
                    Text("${if (delta >= 0) "+" else "−"}${clock(abs(delta) * 1000)}", color = Accent, fontSize = 16.sp, style = shadow)
                }
                Canvas(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 48.dp, vertical = 24.dp).height(4.dp)) {
                    val round = CornerRadius(size.height / 2)
                    drawRoundRect(Color(0x55FFFFFF), size = size, cornerRadius = round)
                    drawRoundRect(Accent, size = Size(size.width * to / length, size.height), cornerRadius = round)
                    drawCircle(Accent, size.height * 2, Offset(size.width * to / length, size.height / 2))
                }
            }
        }

        var shownLevel by remember { mutableStateOf(Level(true, 0f)) }
        level?.let { shownLevel = it }
        AnimatedVisibility(
            // on the side away from the finger, so the hand does not cover it
            level != null, Modifier.align(if (shownLevel.brightness) Alignment.CenterEnd else Alignment.CenterStart).padding(horizontal = 48.dp),
            enter = fadeIn(tween(80)), exit = fadeOut(tween(250)),
        ) { LevelBar(shownLevel) }
    }
}

/** A curved side panel, a ripple from the finger, and the seconds added up so far. */
@Composable
private fun JumpFlash(jump: Jump) {
    val forward = jump.seconds > 0
    val ripple = remember { Animatable(0f) }
    val kick = remember { Animatable(0f) }
    LaunchedEffect(jump.tap) {
        launch { ripple.snapTo(0f); ripple.animateTo(1f, tween(500, easing = LinearOutSlowInEasing)) }
        kick.snapTo(1f)
        kick.animateTo(0f, spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessMediumLow))
    }
    var left by remember { mutableFloatStateOf(0f) } // this panel's place on the screen, for the ripple
    Box(Modifier.fillMaxSize().onGloballyPositioned { left = it.positionInParent().x }, contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val curve = Path().apply {
                addOval(Rect(center = Offset(if (forward) size.width * 1.3f else -size.width * 0.3f, size.height / 2), radius = size.width * 1.3f))
            }
            clipPath(curve) {
                drawRect(Color.White.copy(alpha = 0.10f))
                val finger = Offset(jump.at.x - left, jump.at.y)
                drawCircle(Color.White.copy(alpha = 0.22f * (1f - ripple.value)), size.width * 1.1f * ripple.value, finger)
            }
        }
        val way = if (forward) 1f else -1f
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(
                if (forward) Icons.Default.Forward10 else Icons.Default.Replay10, null, tint = Color.White,
                modifier = Modifier.size(44.dp).graphicsLayer { rotationZ = way * 50f * kick.value },
            )
            Text(
                "${if (forward) "+" else "−"}${abs(jump.seconds)} วินาที", color = Color.White, fontSize = 16.sp,
                style = TextStyle(shadow = Shadow(Color.Black, blurRadius = 10f)),
                modifier = Modifier.graphicsLayer { translationX = way * 18.dp.toPx() * kick.value },
            )
        }
    }
}

@Composable
private fun LevelBar(level: Level) {
    val icon = if (level.brightness) {
        if (level.value < 0.4f) Icons.Default.BrightnessLow else Icons.Default.BrightnessHigh
    } else if (level.value <= 0f) Icons.AutoMirrored.Filled.VolumeOff else Icons.AutoMirrored.Filled.VolumeUp
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Icon(icon, null, tint = Color.White)
        // no easing: the bar has to stay under the finger
        Box(Modifier.width(8.dp).height(160.dp).clip(CircleShape).background(Color(0x66000000)), contentAlignment = Alignment.BottomCenter) {
            Box(Modifier.fillMaxWidth().fillMaxHeight(level.value).background(Color.White))
        }
        Text("${(level.value * 100).roundToInt()}", color = Color.White, fontSize = 13.sp, style = TextStyle(shadow = Shadow(Color.Black, blurRadius = 10f)))
    }
}

/** Previous episode, back 10, play / pause, forward 10 and next episode: bare icons, so that the picture stays visible. */
@Composable
fun CenterButtons(playing: Boolean, buffering: Boolean, onJump: (Int) -> Unit, onPause: () -> Unit, modifier: Modifier, onPrevious: (() -> Unit)?, onNext: (() -> Unit)?) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(40.dp)) {
        EpisodeButton(Icons.Default.SkipPrevious, "ตอนก่อนหน้า", onPrevious)
        JumpButton(-1) { onJump(-10) }
        Box(Modifier.size(72.dp).bounceClick(onPause), contentAlignment = Alignment.Center) {
            if (buffering) CircularProgressIndicator(Modifier.size(48.dp), color = Color.White, strokeWidth = 3.dp)
            else AnimatedContent(playing, transitionSpec = { (scaleIn(initialScale = 0.5f) + fadeIn()) togetherWith (scaleOut(targetScale = 0.5f) + fadeOut()) }, label = "play") {
                Icon(if (it) Icons.Default.Pause else Icons.Default.PlayArrow, if (it) "หยุด" else "เล่น", tint = Color.White, modifier = Modifier.size(60.dp))
            }
        }
        JumpButton(1) { onJump(10) }
        EpisodeButton(Icons.Default.SkipNext, "ตอนถัดไป", onNext)
    }
}

/** Dimmed at the first / last episode; the place stays taken so the others do not move. */
@Composable
private fun EpisodeButton(icon: ImageVector, label: String, onClick: (() -> Unit)?) {
    IconButton({ onClick?.invoke() }, Modifier.size(56.dp), enabled = onClick != null) {
        Icon(icon, label, tint = Color.White.copy(alpha = if (onClick != null) 1f else 0.3f), modifier = Modifier.size(36.dp))
    }
}

/** The 10 s button turns with each press. */
@Composable
private fun JumpButton(direction: Int, onClick: () -> Unit) {
    var turns by remember { mutableIntStateOf(0) }
    val angle by animateFloatAsState(turns * 360f * direction, tween(450, easing = FastOutSlowInEasing), label = "turn")
    IconButton({ turns++; onClick() }, Modifier.size(56.dp)) {
        Icon(
            if (direction > 0) Icons.Default.Forward10 else Icons.Default.Replay10, if (direction > 0) "ข้าม 10 วินาที" else "ย้อน 10 วินาที",
            tint = Color.White, modifier = Modifier.size(40.dp).graphicsLayer { rotationZ = angle },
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
