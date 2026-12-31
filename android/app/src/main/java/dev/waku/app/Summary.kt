package dev.waku.app

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONArray
import org.json.JSONObject
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Locale

private val thai = Locale.forLanguageTag("th")

/** 3 ชม. 20 นาที */
fun length(seconds: Double): String {
    val m = Math.round(seconds / 60)
    return listOfNotNull("${m / 60} ชม.".takeIf { m >= 60 }, "${m % 60} นาที".takeIf { m % 60 > 0 || m < 60 }).joinToString(" ")
}

/** How much was watched, a month or a year at a time. */
@Composable
fun SummaryScreen(nav: Nav) {
    var yearly by rememberSaveable { mutableStateOf(false) }
    var back by rememberSaveable { mutableIntStateOf(0) } // how many months or years ago
    val month = YearMonth.now().minusMonths(back.toLong())
    val year = LocalDate.now().year - back
    var data by remember { mutableStateOf<Pair<JSONObject, YearMonth?>?>(null) } // with its month: the last one stays until the next is here
    LaunchedEffect(yearly, back) {
        data = runCatching { Core.obj("summary", "year" to if (yearly) year else month.year, "month" to if (yearly) null else month.monthValue).getJSONObject("summary") to month.takeIf { !yearly } }.getOrNull()
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            Text("สรุปการดู", fontSize = 22.sp, fontWeight = FontWeight.Bold)
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
            listOf("รายเดือน", "รายปี").forEachIndexed { i, name ->
                SegmentedButton(yearly == (i == 1), { yearly = i == 1; back = 0 }, SegmentedButtonDefaults.itemShape(i, 2)) { Text(name) }
            }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ back++ }) { Icon(Icons.AutoMirrored.Filled.KeyboardArrowLeft, "ก่อนหน้า") }
            Text(if (yearly) "$year" else month.format(DateTimeFormatter.ofPattern("LLLL yyyy", thai)), Modifier.weight(1f), fontSize = 18.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center)
            IconButton({ back-- }, enabled = back > 0) { Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, "ถัดไป") }
        }
        val (d, of) = data ?: return@Column
        val shows = d.getJSONArray("shows").objects()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item {
                Column(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(16.dp)) {
                    Text(length(d.getDouble("seconds")), fontSize = 30.sp, lineHeight = 38.sp, fontWeight = FontWeight.Bold)
                    Text(if (d.getInt("episodes") > 0) "ดูจบ ${d.getInt("episodes")} ตอน" else "เวลาดูทั้งหมด", color = Muted, fontSize = 14.sp)
                    Bars(d.getJSONArray("bars"), of)
                }
            }
            if (shows.isNotEmpty()) item { Text("ดูมากที่สุด", color = Muted, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 8.dp, top = 12.dp)) }
            itemsIndexed(shows.take(20), key = { _, s -> s.getJSONObject("card").getString("url") }) { i, s ->
                val c = s.getJSONObject("card")
                val key = "summary ${c.getString("url")}"
                Row(
                    Modifier.fillMaxWidth().bounceClick { nav.open(c, key) }.clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("${i + 1}", Modifier.width(30.dp), color = Muted, fontSize = 16.sp, fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                    Poster(c.str("poster"), Modifier.width(48.dp).aspectRatio(0.7f).sharedPoster(key).clip(RoundedCornerShape(12.dp)))
                    Column(Modifier.weight(1f).padding(start = 14.dp)) {
                        Text(c.getString("title"), fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        val eps = s.getInt("episodes")
                        Text(length(s.getDouble("seconds")) + if (eps > 0) " · $eps ตอน" else "", color = Muted, fontSize = 13.sp)
                    }
                }
            }
        }
    }
}

/** One bar for each day of `month`, or for each month of a year. Touching one tells its time. */
@Composable
private fun Bars(bars: JSONArray, month: YearMonth?) {
    val values = List(bars.length()) { bars.getDouble(it) }
    val most = values.max().coerceAtLeast(1.0)
    var picked by remember(bars) { mutableStateOf<Int?>(null) }
    fun name(i: Int) = if (month != null) month.atDay(i + 1).format(DateTimeFormatter.ofPattern("d MMMM", thai)) else LocalDate.of(2000, i + 1, 1).format(DateTimeFormatter.ofPattern("LLLL", thai))
    val shown = picked ?: values.indexOf(values.max()).takeIf { values.max() > 0 }
    Text(shown?.let { "${name(it)}  ${length(values[it])}" } ?: "ไม่มีการดูในช่วงนี้", color = Muted, fontSize = 13.sp, modifier = Modifier.padding(top = 18.dp, bottom = 8.dp))
    Row(Modifier.fillMaxWidth().height(120.dp), Arrangement.spacedBy(2.dp)) {
        values.forEachIndexed { i, v ->
            val part by animateFloatAsState((v / most).toFloat(), label = "bar")
            Box(
                Modifier.weight(1f).fillMaxHeight().selectable(shown == i, remember { MutableInteractionSource() }, null) { picked = i }.semantics { contentDescription = "${name(i)} ${length(v)}" },
                contentAlignment = Alignment.BottomCenter,
            ) {
                if (v > 0) Box(
                    Modifier.widthIn(max = 24.dp).fillMaxWidth().fillMaxHeight(part.coerceAtLeast(0.02f)).clip(RoundedCornerShape(topStart = 4.dp, topEnd = 4.dp))
                        .background(if (shown == i) Accent else Accent.copy(alpha = 0.55f)),
                )
            }
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.spacedBy(2.dp)) {
        values.indices.forEach { i ->
            val label = if (month != null) "${i + 1}".takeIf { i == 0 || (i + 1) % 5 == 0 && i < 30 } else "${i + 1}"
            Text(label ?: "", Modifier.weight(1f).wrapContentWidth(unbounded = true), color = Muted, fontSize = 11.sp, maxLines = 1, softWrap = false)
        }
    }
}
