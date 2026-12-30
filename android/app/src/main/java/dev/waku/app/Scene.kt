package dev.waku.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.outlined.AddPhotoAlternate
import androidx.compose.material.icons.outlined.ImageNotSupported
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream

/** The picture as a small JPEG: quick to send, and without the place and time a photo carries. */
private suspend fun shrink(context: Context, uri: Uri): String = withContext(Dispatchers.IO) {
    fun decode(o: BitmapFactory.Options) = context.contentResolver.openInputStream(uri).use { BitmapFactory.decodeStream(it, null, o) }
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }.also { decode(it) }
    val picture = decode(BitmapFactory.Options().apply { inSampleSize = (maxOf(size.outWidth, size.outHeight) / 800).coerceAtLeast(1) }) ?: error("เปิดรูปนี้ไม่ได้")
    val out = ByteArrayOutputStream()
    picture.compress(Bitmap.CompressFormat.JPEG, 88, out)
    Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
}

// the last answer: coming back from a result must not spend another search (the free service allows few)
private var last: Pair<Uri, List<JSONObject>>? = null

/** "Which anime is this?": a screenshot looked up on trace.moe. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun SceneScreen(nav: Nav) {
    val context = LocalContext.current
    var image by rememberSaveable { mutableStateOf<Uri?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var result by remember(image, attempt) { mutableStateOf(last?.takeIf { it.first == image }?.let { Result.success(it.second) }) }
    val picker = rememberLauncherForActivityResult(PickVisualMedia()) { if (it != null) image = it }
    fun pick() = picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
    LaunchedEffect(image, attempt) {
        val uri = image ?: return@LaunchedEffect
        if (result != null) return@LaunchedEffect
        result = runCatching { Core.list("scene", "image" to shrink(context, uri)).also { last = uri to it } }
            .onFailure { if (it is CancellationException) throw it }
    }

    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("ค้นหาด้วยรูป", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            item("picture") {
                Column(
                    Modifier.fillMaxWidth().bounceClick { pick() }.clip(MaterialTheme.shapes.extraLarge).background(MaterialTheme.colorScheme.surfaceContainer),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (image != null) AsyncImage(image, "รูปที่เลือก", Modifier.fillMaxWidth().aspectRatio(16f / 9f), contentScale = ContentScale.Fit)
                    else Icon(Icons.Outlined.AddPhotoAlternate, null, Modifier.padding(top = 36.dp).size(56.dp), Accent)
                    Text(if (image == null) "แตะเพื่อเลือกภาพ" else "แตะเพื่อเปลี่ยนภาพ", fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 14.dp))
                    Text(
                        "ใช้ภาพแคปจากในเรื่อง เต็มเฟรม จะแม่นที่สุด ภาพวาดแฟนอาร์ตและโปสเตอร์มักหาไม่เจอ", color = Muted, fontSize = 13.sp, lineHeight = 20.sp,
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center, modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 4.dp, bottom = 24.dp),
                    )
                }
            }
            item("privacy") {
                Text("ภาพที่เลือกจะถูกย่อแล้วส่งไปค้นที่ trace.moe แอปไม่เก็บและไม่ส่งไปที่อื่น", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 8.dp))
            }
            val r = result
            when {
                image == null -> Unit
                r == null -> item("busy") {
                    Column(Modifier.fillMaxWidth().padding(24.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
                        ContainedLoadingIndicator()
                        Text("กำลังเทียบกับฉากในอนิเมะ…", color = Muted)
                    }
                }
                r.isFailure -> item("error") { Message(r.exceptionOrNull()?.message ?: "") { attempt++ } }
                r.getOrThrow().isEmpty() -> item("none") { Empty(Icons.Outlined.ImageNotSupported, "ไม่พบฉากที่ตรงพอ", "ลองภาพอื่นจากเรื่องเดียวกัน ที่ไม่มีขอบดำหรือข้อความบังมาก", "เลือกภาพใหม่", ::pick) }
                else -> itemsIndexed(r.getOrThrow()) { i, h ->
                    val title = h.getString("title")
                    Row(
                        Modifier.fillMaxWidth().appear(i).bounceClick { nav.find(title, h.str("romaji")) }
                            .clip(MaterialTheme.shapes.large).background(if (i == 0) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer).padding(10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Poster(h.str("image"), Modifier.width(128.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(16.dp)))
                        Column(Modifier.weight(1f).padding(start = 14.dp)) {
                            Text(title, fontWeight = FontWeight.SemiBold, fontSize = 15.sp, lineHeight = 21.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            val at = h.optInt("at")
                            val episode = if (h.isNull("episode")) null else "ตอนที่ ${h.getDouble("episode").toBigDecimal().stripTrailingZeros().toPlainString()}"
                            Text(listOfNotNull(episode, "นาที %d:%02d".format(at / 60, at % 60)).joinToString(" · "), color = Muted, fontSize = 13.sp)
                            Text("ตรงกัน %.0f%%".format(h.getDouble("similarity") * 100), color = Accent, fontSize = 12.sp)
                        }
                    }
                }
            }
        }
    }
}
