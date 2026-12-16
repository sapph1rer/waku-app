package dev.waku.app

import androidx.compose.ui.draw.clipToBounds
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.ui.platform.LocalContext
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

sealed interface Route {
    data object Tabs : Route
    data object Settings : Route
    class Search(val query: String, val fallback: String? = null) : Route // not data: each visit starts fresh
    data class Detail(val card: JSONObject) : Route
    data class Play(val detail: JSONObject, val episodes: List<JSONObject>, val index: Int) : Route
}

/** My List and History (waku-core's library.json). */
object Lib {
    var json by mutableStateOf(JSONObject())
    suspend fun refresh() { json = Core.obj("library") }
    val myList get() = json.optJSONArray("my_list").objects()
    val history get() = json.optJSONArray("history").objects()
    fun has(url: String) = myList.any { it.getString("url") == url }
    fun fraction(url: String): Float? {
        val p = json.optJSONObject("progress")?.optJSONObject(url) ?: return null
        val dur = p.optDouble("dur")
        return if (dur > 0) (p.optDouble("pos") / dur).toFloat().coerceIn(0f, 1f) else null
    }
}

class Nav(val stack: MutableList<Route>) {
    fun go(r: Route) { stack.add(r) }
    fun back() { if (stack.size > 1) stack.removeAt(stack.lastIndex) }
    fun open(card: JSONObject) = go(Route.Detail(card))
}

@Composable
fun WakuApp() {
    val nav = remember { Nav(mutableStateListOf(Route.Tabs)) }
    val state = rememberSaveableStateHolder()
    BackHandler(nav.stack.size > 1) { nav.back() }
    val context = LocalContext.current
    LaunchedEffect(Share.pending) {
        val link = Share.pending ?: return@LaunchedEffect
        val card = runCatching { Share.card(link) }.getOrNull()
        if (card != null) nav.open(card) else Toast.makeText(context, "เปิดลิงก์นี้ไม่ได้", Toast.LENGTH_LONG).show()
        Share.pending = null
    }
    UpdateDialog()
    LaunchedEffect(Unit) {
        // every launch: is there a newer release? (quietly: offline is not an error here)
        launch { runCatching { Updates.run(context) } }
        runCatching { Lib.refresh() }
        runCatching { Prefs.refresh() }
        runCatching { if (Core.ask("updateRules") == true) clearCache() }
        // AniList can take seconds: have Browse and On Air ready before they are opened
        prefetch(SCHEDULE) { schedule() }
        prefetch("$BROWSE 1") { discover() }
    }
    AnimatedContent(
        nav.stack.size to nav.stack.last(),
        transitionSpec = {
            val dir = if (targetState.first >= initialState.first) 1 else -1
            (fadeIn(tween(250)) + slideInHorizontally(tween(300)) { dir * it / 5 }) togetherWith fadeOut(tween(180))
        },
        contentKey = { it.first },
        label = "nav",
    ) { (level, route) ->
        state.SaveableStateProvider("$level ${route.hashCode()}") {
            when (route) {
                Route.Tabs -> Tabs(nav)
                Route.Settings -> SettingsScreen(nav)
                is Route.Search -> SearchScreen(nav, route)
                is Route.Detail -> DetailScreen(nav, route.card)
                is Route.Play -> PlayerScreen(nav, route)
            }
        }
    }
}

@Composable
private fun Tabs(nav: Nav) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val holder = rememberSaveableStateHolder()
    val tabs = listOf(
        "Home" to Icons.Default.Home, "Browse" to Icons.Default.Explore, "My List" to Icons.Default.Bookmark,
        "History" to Icons.Default.History, "On Air" to Icons.Default.CalendarMonth,
    )
    Scaffold(bottomBar = {
        NavigationBar {
            tabs.forEachIndexed { i, (name, icon) ->
                NavigationBarItem(tab == i, { tab = i }, { Icon(icon, name) }, label = { Text(name, maxLines = 1, fontSize = 11.sp) })
            }
        }
    }) { pad ->
        Crossfade(tab, Modifier.padding(pad), label = "tab") { t ->
            holder.SaveableStateProvider(t) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(if (t == 0) "Waku" else tabs[t].first, fontSize = 24.sp, fontWeight = FontWeight.Bold, color = if (t == 0) Accent else Color.Unspecified, modifier = Modifier.weight(1f))
                        IconButton({ nav.go(Route.Search("")) }) { Icon(Icons.Default.Search, "ค้นหา") }
                        IconButton({ nav.go(Route.Settings) }) { Icon(Icons.Default.Settings, "ตั้งค่า") }
                    }
                    when (t) {
                        0 -> Home(nav)
                        1 -> Browse(nav)
                        2 -> MyList(nav)
                        3 -> History(nav)
                        else -> OnAir(nav)
                    }
                }
            }
        }
    }
}

@Composable
private fun Home(nav: Nav) {
    val context = LocalContext.current
    LaunchedEffect(Lib.myList.size) { runCatching { NewEps.scan(context, false) } }
    val sources = load("sources ${Prefs.adult}") { Core.list("sources") }
    val list = sources.value?.getOrNull()
    if (list == null) {
        sources.value?.exceptionOrNull()?.let { Message(it.message ?: "", sources.retry) }
        return
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
        list.firstOrNull()?.let { s -> item("hero") { Hero(nav, s.getString("id")) } }
        if (NewEps.fresh.isNotEmpty()) item("fresh") {
            Section("ตอนใหม่ล่าสุด") {
                items(NewEps.fresh, key = { it.first.getString("url") }) { (card, ep) ->
                    PosterCard(card.getString("title"), card.str("poster"), Modifier.width(112.dp).animateItem(), "ตอน $ep ใหม่") { nav.open(card) }
                }
            }
        }
        if (Lib.history.isNotEmpty()) item("continue") {
            Section("ดูต่อ") {
                items(Lib.history.take(15), key = { it.getJSONObject("card").getString("url") }) { h ->
                    val card = h.getJSONObject("card")
                    PosterCard(card.getString("title"), card.str("poster"), Modifier.width(112.dp).animateItem(), h.str("ep_label"), Lib.fraction(h.getString("ep_url"))) { nav.open(card) }
                }
            }
        }
        items(list, key = { it.getString("id") }) { s ->
            val id = s.getString("id")
            val latest = load("latest $id") { Core.list("latest", "source" to id, "page" to 1) }
            val cards = latest.value?.getOrNull()
            Section(s.getString("name")) {
                if (cards != null) itemsIndexed(cards) { i, c ->
                    PosterCard(c.getString("title"), c.str("poster"), Modifier.width(112.dp).appear(i), c.str("badge")) { nav.open(c) }
                } else if (latest.value == null) items(5) {
                    Box(Modifier.width(112.dp).aspectRatio(0.7f).clip(RoundedCornerShape(10.dp)).shimmer())
                } else item {
                    Message("โหลดไม่ได้", latest.retry)
                }
            }
        }
    }
}

@Composable
private fun Section(title: String, content: LazyListScope.() -> Unit) {
    Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(start = 16.dp, top = 16.dp, bottom = 8.dp))
    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), content = content)
}

@Composable
private fun Hero(nav: Nav, source: String) {
    val latest = load("latest $source") { Core.list("latest", "source" to source, "page" to 1) }
    val cards = latest.value?.getOrNull()?.take(6)
    if (cards.isNullOrEmpty()) {
        if (latest.value == null) Box(Modifier.fillMaxWidth().height(260.dp).shimmer())
        return
    }
    // endless in both directions: no long scroll back from the last card to the first
    val start = Int.MAX_VALUE / 2 - Int.MAX_VALUE / 2 % cards.size
    val pager = rememberPagerState(start) { Int.MAX_VALUE }
    // the timer starts over after every page change, and never runs while a finger is on the cards
    // settledPage, not currentPage: that one changes halfway, which would cancel our own animation there
    val dragged by pager.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(pager.settledPage, dragged) {
        if (dragged) return@LaunchedEffect
        delay(5000)
        pager.animateScrollToPage(pager.currentPage + 1, animationSpec = tween(700))
    }
    HorizontalPager(pager, Modifier.fillMaxWidth().height(260.dp)) { n ->
        val c = cards[n % cards.size]
        val i = n
        // no press-and-shrink here: it flickers when a swipe starts
        Box(Modifier.fillMaxSize().clipToBounds().clickable { nav.open(c) }) {
            // slight parallax while swiping
            Poster(c.str("poster"), Modifier.fillMaxSize().graphicsLayer {
                translationX = (pager.currentPage - i + pager.currentPageOffsetFraction) * size.width * 0.35f
                alpha = 0.55f
            })
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color.Transparent, Bg))))
            Row(Modifier.align(Alignment.BottomStart).padding(16.dp), verticalAlignment = Alignment.Bottom) {
                Poster(c.str("poster"), Modifier.width(100.dp).aspectRatio(0.7f).clip(RoundedCornerShape(8.dp)))
                Column(Modifier.padding(start = 12.dp)) {
                    Text(c.getString("title"), fontSize = 18.sp, fontWeight = FontWeight.Bold, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    c.str("badge")?.let { Text(it, color = Accent, fontSize = 13.sp) }
                }
            }
        }
    }
}

private val grid = GridCells.Adaptive(105.dp)
private val gridPad = PaddingValues(12.dp)
private val gap = Arrangement.spacedBy(10.dp)

@Composable
private fun SearchField(text: String, onChange: (String) -> Unit, onSearch: () -> Unit, modifier: Modifier = Modifier) {
    val focus = LocalFocusManager.current
    OutlinedTextField(
        text, { if (!Share.offer(it)) onChange(it) }, modifier, singleLine = true, placeholder = { Text("ค้นหาอนิเมะ…") },
        shape = RoundedCornerShape(24.dp), leadingIcon = { Icon(Icons.Default.Search, null) },
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus(); onSearch() }),
    )
}

@Composable
private fun SearchScreen(nav: Nav, route: Route.Search) {
    var text by rememberSaveable { mutableStateOf(route.query) }
    var query by rememberSaveable { mutableStateOf(route.query) }
    val context = LocalContext.current
    LaunchedEffect(Unit) { if (route.query.isNotEmpty()) SearchHistory.add(context, route.query) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            SearchField(text, { text = it }, { query = text.trim(); if (query.isNotEmpty()) SearchHistory.add(context, query) }, Modifier.weight(1f).padding(end = 12.dp))
        }
        // typing (or nothing asked yet): earlier searches that fit, instead of results
        if (query.isEmpty() || text.trim() != query) {
            var history by remember { mutableStateOf(SearchHistory.all(context)) }
            val fits = history.filter { text.isBlank() || it.contains(text.trim(), ignoreCase = true) }
            Column(Modifier.padding(horizontal = 16.dp)) {
                if (history.isNotEmpty() && text.isBlank()) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text("ค้นหาล่าสุด", color = Muted, fontSize = 13.sp, modifier = Modifier.weight(1f))
                    TextButton({ SearchHistory.clear(context); history = emptyList() }) { Text("ล้าง") }
                }
                fits.forEach { h ->
                    Row(Modifier.fillMaxWidth().clickable { text = h; query = h; SearchHistory.add(context, h) }.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.History, null, tint = Muted, modifier = Modifier.size(18.dp))
                        Text(h, modifier = Modifier.padding(start = 12.dp))
                    }
                }
            }
            return@Column
        }
        var attempt by remember { mutableIntStateOf(0) }
        val found = remember(query, attempt) { Search(query, route.fallback?.takeIf { query == route.query }) }
        LaunchedEffect(found) { found.run() }
        if (found.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
        found.other?.let { Text("ค้นด้วยชื่อ \"$it\" ด้วย", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        if (!found.busy && found.cards.isEmpty()) Message("ไม่พบ \"$query\" — ลองพิมพ์ชื่อสั้นลง หรือชื่ออังกฤษ/โรมาจิ") { attempt++ }
        LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
            items(found.cards, key = { it.getString("source") + it.getString("url") }) { c ->
                val more = c.optJSONArray("also")?.length() ?: 0
                PosterCard(c.getString("title"), c.str("poster"), Modifier.animateItem(), c.str("source") + if (more > 0) " +$more" else "") { nav.open(c) }
            }
        }
    }
}

private val searches = HashMap<String, Search>()

/** Every source at once, best matches shown as they arrive; a second spelling when the first finds little. */
private class Search(private val query: String, private val fallback: String?) {
    private val saved = searches[query]
    var cards: List<JSONObject> by mutableStateOf(saved?.cards ?: emptyList())
    var other: String? by mutableStateOf(saved?.other)
    var busy: Boolean by mutableStateOf(saved == null)
    private val all = LinkedHashMap<String, JSONObject>()
    private var good = false

    suspend fun run() {
        if (!busy) return
        val sources = Core.list("sources").map { it.getString("id") }
        ask(sources, query)
        if (!good) {
            val alt = fallback ?: runCatching { Core.ask("suggest", "q" to query) as? String }.getOrElse { if (it is CancellationException) throw it; null }
            if (alt != null && !alt.equals(query, ignoreCase = true)) {
                other = alt
                ask(sources, alt)
            }
        }
        // a long title the sites do not know in full: try its first word
        val first = query.trim().split(Regex("\\s+")).firstOrNull { it.length >= 4 }
        if (cards.isEmpty() && first != null && first != query.trim()) {
            other = first
            ask(sources, first)
        }
        busy = false
        if (cards.isNotEmpty()) searches[query] = this
    }

    private suspend fun ask(sources: List<String>, q: String) = coroutineScope {
        for (id in sources) launch {
            val hits = runCatching { Core.list("searchSource", "source" to id, "q" to q) }.getOrElse { if (it is CancellationException) throw it; emptyList() }
            if (hits.isEmpty()) return@launch
            for (c in hits) all.putIfAbsent(c.getString("source") + c.getString("url"), c)
            val ranked = Core.obj("rank", "q" to query, "alt" to (other ?: ""), "cards" to JSONArray(all.values.toList()))
            good = ranked.getBoolean("good")
            cards = ranked.getJSONArray("items").objects()
        }
    }
}

private const val SCHEDULE = "schedule week"
private const val BROWSE = "browse  TRENDING_DESC    0 "

private suspend fun schedule(): List<JSONObject> {
    val from = LocalDate.now().atStartOfDay(ZoneId.systemDefault()).toEpochSecond()
    return Core.list("schedule", "from" to from, "to" to from + 7 * 86400)
}

private suspend fun discover(
    search: String = "", sort: String = "TRENDING_DESC", genre: String = "", format: String = "",
    season: String = "", status: String = "", year: Int = 0, page: Int = 1,
): JSONObject = Core.obj(
    "discover", "search" to search, "sort" to sort, "page" to page,
    "genres" to JSONArray(listOfNotNull(genre.ifEmpty { null })), "formats" to JSONArray(listOfNotNull(format.ifEmpty { null })),
    "season" to season.ifEmpty { null }, "status" to status.ifEmpty { null }, "year" to year.takeIf { it > 0 },
)

private fun anilistError(e: Throwable) =
    if (e.message?.contains("anilist", ignoreCase = true) == true) "AniList (แหล่งข้อมูลอนิเมะ) ตอบช้าหรือล่มอยู่ ลองใหม่อีกครั้ง" else e.message ?: ""

@Composable
private fun <T> Chip(label: String, value: T, options: List<Pair<T, String>>, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val set = value != "" && value != 0
    Box {
        FilterChip(
            set, { open = true }, { Text(options.firstOrNull { it.first == value }?.second?.takeIf { set } ?: label) },
            trailingIcon = { Icon(Icons.Default.ArrowDropDown, null) },
        )
        DropdownMenu(open, { open = false }) {
            options.forEach { (v, name) -> DropdownMenuItem({ Text(name) }, { open = false; onPick(v) }) }
        }
    }
}

@Composable
private fun Browse(nav: Nav) {
    var text by rememberSaveable { mutableStateOf("") }
    var search by rememberSaveable { mutableStateOf("") }
    var sort by rememberSaveable { mutableStateOf("TRENDING_DESC") }
    var genre by rememberSaveable { mutableStateOf("") }
    var format by rememberSaveable { mutableStateOf("") }
    var season by rememberSaveable { mutableStateOf("") }
    var year by rememberSaveable { mutableIntStateOf(0) }
    var status by rememberSaveable { mutableStateOf("") }
    val genres = load("genres") { (Core.ask("genres") as JSONArray).strings() }.value?.getOrNull().orEmpty()
    fun any(all: String, list: List<Pair<String, String>>) = listOf("" to all) + list

    SearchField(text, { text = it }, { search = text.trim() }, Modifier.fillMaxWidth().padding(horizontal = 12.dp))
    LazyRow(contentPadding = PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item { Chip("เรียง", sort, listOf("TRENDING_DESC" to "มาแรง", "POPULARITY_DESC" to "ยอดนิยม", "SCORE_DESC" to "คะแนน", "START_DATE_DESC" to "ใหม่สุด", "FAVOURITES_DESC" to "คนชอบ")) { sort = it } }
        item { Chip("แนว", genre, any("ทุกแนว", genres.map { it to it })) { genre = it } }
        item { Chip("รูปแบบ", format, any("ทุกรูปแบบ", listOf("TV" to "TV", "MOVIE" to "Movie", "OVA" to "OVA", "ONA" to "ONA", "SPECIAL" to "Special"))) { format = it } }
        item { Chip("ปี", year, listOf(0 to "ทุกปี") + (LocalDate.now().year + 1 downTo 1990).map { it to "$it" }) { year = it } }
        item { Chip("ฤดู", season, any("ทุกฤดู", listOf("WINTER" to "Winter", "SPRING" to "Spring", "SUMMER" to "Summer", "FALL" to "Fall"))) { season = it } }
        item { Chip("สถานะ", status, any("ทุกสถานะ", listOf("RELEASING" to "กำลังฉาย", "FINISHED" to "จบแล้ว", "NOT_YET_RELEASED" to "ยังไม่ฉาย"))) { status = it } }
    }

    val key = "browse $search $sort $genre $format $season $year $status"
    var page by remember(key) { mutableIntStateOf(1) }
    val pages = remember(key) { mutableStateMapOf<Int, List<JSONObject>>() }
    var more by remember(key) { mutableStateOf(true) }
    val result = load("$key $page") { discover(search, sort, genre, format, season, status, year, page) }
    LaunchedEffect(result.value) {
        result.value?.getOrNull()?.let { r ->
            pages[page] = r.getJSONArray("items").objects()
            more = r.getBoolean("more")
        }
    }
    val items = pages.keys.sorted().flatMap { pages.getValue(it) }.distinctBy { it.optLong("anilist_id") }
    val state = rememberLazyGridState()
    val nearEnd by remember { derivedStateOf { (state.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= state.layoutInfo.totalItemsCount - 9 } }
    LaunchedEffect(nearEnd, pages.size) { if (nearEnd && more && pages.containsKey(page)) page++ }

    if (result.value == null) LinearProgressIndicator(Modifier.fillMaxWidth())
    result.value?.exceptionOrNull()?.let { Message(anilistError(it), result.retry) }
    if (items.isEmpty() && result.value == null) return LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
        items(12) { Box(Modifier.aspectRatio(0.7f).clip(RoundedCornerShape(10.dp)).shimmer()) }
    }
    LazyVerticalGrid(grid, state = state, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
        itemsIndexed(items) { i, m ->
            val romaji = m.str("title_romaji")
            val title = m.str("title_english") ?: romaji ?: m.str("title_native") ?: ""
            val score = m.optInt("score").takeIf { it > 0 }?.let { "★ %.1f".format(it / 10.0) }
            PosterCard(title, m.str("cover_url"), Modifier.appear(i), score) { nav.go(Route.Search(title, romaji)) }
        }
    }
}

@Composable
private fun MyList(nav: Nav) {
    if (Lib.myList.isEmpty()) return Message("ยังไม่มีเรื่องในรายการ\nกดปุ่มบุ๊กมาร์กในหน้าเรื่องเพื่อเพิ่ม")
    val context = LocalContext.current
    var filter by rememberSaveable { mutableStateOf("") }
    val shown = Lib.myList.filter { filter == "" || ListStatus.get(context, it.getString("url")) == filter }
    Column {
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(listOf("" to "ทั้งหมด") + ListStatus.all) { (v, name) -> FilterChip(filter == v, { filter = v }, { Text(name) }) }
        }
        if (shown.isEmpty()) Message("ยังไม่มีเรื่องในสถานะนี้")
        LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
            items(shown, key = { it.getString("url") }) { c ->
                PosterCard(c.getString("title"), c.str("poster"), Modifier.animateItem(), c.str("source")) { nav.open(c) }
            }
        }
    }
}

@Composable
private fun History(nav: Nav) {
    val scope = rememberCoroutineScope()
    if (Lib.history.isEmpty()) return Message("ยังไม่มีประวัติการดู")
    LazyColumn(Modifier.fillMaxSize(), contentPadding = gridPad, verticalArrangement = gap) {
        items(Lib.history, key = { it.getString("ep_url") }) { h ->
            val card = h.getJSONObject("card")
            val url = h.getString("ep_url")
            Row(Modifier.fillMaxWidth().animateItem().bounceClick { nav.open(card) }, verticalAlignment = Alignment.CenterVertically) {
                Poster(card.str("poster"), Modifier.width(64.dp).aspectRatio(0.7f).clip(RoundedCornerShape(8.dp)))
                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                    Text(card.getString("title"), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    val day = Instant.ofEpochSecond(h.optLong("when")).atZone(ZoneId.systemDefault()).format(DateTimeFormatter.ofPattern("d MMM HH:mm", Locale.forLanguageTag("th")))
                    Text("${h.optString("ep_label")} · ${if (h.optBoolean("dub")) "พากย์ไทย" else "ซับไทย"} · $day", color = Muted, fontSize = 12.sp)
                    Lib.fraction(url)?.let { f -> LinearProgressIndicator({ f }, Modifier.fillMaxWidth().padding(top = 6.dp)) }
                }
                IconButton({ scope.launch { Lib.json = Core.obj("unwatch", "url" to url) } }) { Icon(Icons.Default.Close, "ลบ", tint = Muted) }
            }
        }
    }
}

@Composable
private fun OnAir(nav: Nav) {
    var day by rememberSaveable { mutableIntStateOf(0) }
    val zone = ZoneId.systemDefault()
    val today = LocalDate.now()
    ScrollableTabRow(day, edgePadding = 12.dp) {
        (0..6).forEach { d ->
            val date = today.plusDays(d.toLong())
            Tab(day == d, { day = d }, text = { Text(if (d == 0) "วันนี้" else date.format(DateTimeFormatter.ofPattern("EEE d", Locale.forLanguageTag("th")))) })
        }
    }
    // one saved copy whatever the date: yesterday's still covers six of today's seven days
    val week = load(SCHEDULE) { schedule() }
    val r = week.value ?: return LinearProgressIndicator(Modifier.fillMaxWidth())
    r.exceptionOrNull()?.let { return Message(anilistError(it), week.retry) }
    AnimatedContent(day, transitionSpec = {
        val dir = if (targetState > initialState) 1 else -1
        (slideInHorizontally { dir * it / 3 } + fadeIn()) togetherWith (slideOutHorizontally { -dir * it / 3 } + fadeOut())
    }, label = "day") { d ->
        val list = r.getOrThrow().filter { Instant.ofEpochSecond(it.getLong("at")).atZone(zone).toLocalDate() == today.plusDays(d.toLong()) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = gridPad, verticalArrangement = gap) {
            items(list) { a ->
                Row(Modifier.fillMaxWidth().bounceClick { nav.go(Route.Search(a.getString("title"), a.str("romaji"))) }, verticalAlignment = Alignment.CenterVertically) {
                    Text(Instant.ofEpochSecond(a.getLong("at")).atZone(zone).format(DateTimeFormatter.ofPattern("HH:mm")), color = Accent, fontWeight = FontWeight.Bold, modifier = Modifier.width(52.dp))
                    Poster(a.str("cover"), Modifier.width(56.dp).aspectRatio(0.7f).clip(RoundedCornerShape(8.dp)))
                    Column(Modifier.padding(start = 12.dp)) {
                        Text(a.getString("title"), maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text("ตอนที่ ${a.getInt("episode")}", color = Muted, fontSize = 12.sp)
                    }
                }
            }
        }
    }
}

/** The same show on the other sites, looked for when the menu is first opened. */
@Composable
private fun SourcePicker(source: String, title: String, onPick: (JSONObject) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf<Result<List<JSONObject>>?>(null) }
    val scope = rememberCoroutineScope()
    Box {
        AssistChip(
            {
                open = true
                if (found?.isSuccess != true) {
                    found = null
                    scope.launch { found = runCatching { Core.list("sameShow", "source" to source, "title" to title) } }
                }
            },
            { Text("ดูจาก: $source") }, trailingIcon = { Icon(Icons.Default.ArrowDropDown, null) },
        )
        DropdownMenu(open, { open = false }) {
            val list = found?.getOrNull()
            when {
                found == null -> DropdownMenuItem({ Text("กำลังหาในแหล่งอื่น…") }, {}, enabled = false)
                list.isNullOrEmpty() -> DropdownMenuItem({ Text("ไม่พบในแหล่งอื่น") }, {}, enabled = false)
                else -> list.forEach { c ->
                    DropdownMenuItem({
                        Column {
                            Text(c.getString("source"))
                            Text(c.getString("title"), color = Muted, fontSize = 11.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 240.dp))
                        }
                    }, { open = false; onPick(c) })
                }
            }
        }
    }
}

@Composable
private fun DetailScreen(nav: Nav, card: JSONObject) {
    val context = LocalContext.current
    val source = card.getString("source")
    val url = card.getString("url")
    val scope = rememberCoroutineScope()
    val detail = load("detail $source $url") { Core.obj("detail", "source" to source, "url" to url) }
    val d = detail.value?.getOrNull()
    val episodes = remember(d) { d?.getJSONArray("episodes").objects() }
    val title = d?.str("title") ?: card.getString("title")
    val meta = if (d == null) null else load("meta $url") { Core.obj("meta", "title" to title, "url" to url, "eps" to episodes.size) }.value?.getOrNull()?.takeIf { it.optBoolean("matched") }
    LaunchedEffect(episodes) { if (episodes.isNotEmpty()) NewEps.seen(context, url, NewEps.latest(episodes)) }
    val last = Lib.history.firstOrNull { it.getJSONObject("card").getString("url") == url }
    var dub by rememberSaveable { mutableStateOf(last?.optBoolean("dub") ?: TrackPref.dub(context)) }
    var season by rememberSaveable { mutableIntStateOf(-1) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val hasBoth = episodes.any { it.optBoolean("dub") } && episodes.any { !it.optBoolean("dub") }
    val track = if (hasBoth) episodes.filter { it.optBoolean("dub") == dub } else episodes
    val seasons = track.map { it.optInt("season") }.distinct()
    val resume = track.firstOrNull { it.getString("url") == last?.str("ep_url") }
    val current = if (season in seasons) season else resume?.optInt("season") ?: seasons.firstOrNull() ?: 0
    val shown = track.filter { it.optInt("season") == current }
    val epMeta = remember(meta) { meta?.optJSONArray("eps").objects().associateBy { it.optInt("number") } }
    // for episodes without their own picture
    val fallback = meta?.str("banner_url") ?: d?.str("poster") ?: card.str("poster")

    // some sites' series pages have no picture (Anifume): the card's, else the metadata's
    val poster = d?.str("poster") ?: card.str("poster") ?: meta?.str("cover_url")

    fun play(ep: JSONObject) {
        val full = d ?: return
        if (full.str("poster") == null && poster != null) full.put("poster", poster) // History keeps this one
        nav.go(Route.Play(full, track, track.indexOfFirst { it.getString("url") == ep.getString("url") }.coerceAtLeast(0)))
    }

    Box(Modifier.fillMaxSize()) {
    val list = rememberLazyListState()
    LazyColumn(Modifier.fillMaxSize().navigationBarsPadding(), state = list, contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Box(Modifier.fillMaxWidth().height(300.dp)) {
                Poster(meta?.str("banner_url") ?: meta?.str("cover_url") ?: card.str("poster"), Modifier.fillMaxSize().graphicsLayer { alpha = 0.45f })
                Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color.Transparent, Bg))))
                IconButton({ nav.back() }, Modifier.statusBarsPadding()) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
                Row(Modifier.align(Alignment.BottomStart).padding(16.dp), verticalAlignment = Alignment.Bottom) {
                    Poster(poster, Modifier.width(120.dp).aspectRatio(0.7f).clip(RoundedCornerShape(10.dp)))
                    Column(Modifier.padding(start = 14.dp)) {
                        Text(title, fontSize = 19.sp, fontWeight = FontWeight.Bold, maxLines = 4, overflow = TextOverflow.Ellipsis)
                        val info = listOfNotNull(source, meta?.optInt("year")?.takeIf { it > 0 }?.toString(), meta?.optInt("score")?.takeIf { it > 0 }?.let { "★ %.1f".format(it / 10.0) })
                        Text(info.joinToString(" · "), color = Muted, fontSize = 12.sp)
                    }
                }
            }
        }
        item {
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Button({ (resume ?: track.firstOrNull())?.let(::play) }, Modifier.weight(1f), enabled = track.isNotEmpty()) {
                    Icon(Icons.Default.PlayArrow, null)
                    Text(if (resume != null) "ดูต่อ ${resume.getString("label")}" else "เริ่มดู", maxLines = 1)
                }
                val context = LocalContext.current
                val sources = load("sources ${Prefs.adult}") { Core.list("sources") }.value?.getOrNull()
                if (sources?.any { it.getString("id") == source && !it.getBoolean("adult") } == true) {
                    IconButton({ Share.send(context, source, url, title) }) { Icon(Icons.Default.Share, "แชร์", tint = Accent) }
                }
                val saved = Lib.has(url)
                IconButton({
                    val entry = JSONObject(card.toString()).put("title", title).put("poster", poster ?: JSONObject.NULL)
                    scope.launch { Lib.json = Core.obj("toggleList", "card" to entry) }
                }) {
                    AnimatedContent(saved, transitionSpec = { (scaleIn() + fadeIn()) togetherWith (scaleOut() + fadeOut()) }, label = "saved") {
                        Icon(if (it) Icons.Default.Bookmark else Icons.Default.BookmarkBorder, "My List", tint = Accent)
                    }
                }
            }
        }
        item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SourcePicker(source, title) { nav.stack[nav.stack.lastIndex] = Route.Detail(it) }
                if (Lib.has(url)) Chip("สถานะ", ListStatus.get(context, url), ListStatus.all) { ListStatus.set(context, url, it) }
            }
        }
        val synopsis = d?.str("synopsis") ?: meta?.str("description")
        if (synopsis != null) item {
            Text(
                synopsis, color = Muted, fontSize = 13.sp, lineHeight = 19.sp, maxLines = if (expanded) 99 else 3, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(16.dp, 8.dp).animateContentSize().bounceClick { expanded = !expanded },
            )
        }
        if (d == null) item {
            if (detail.value == null) LinearProgressIndicator(Modifier.fillMaxWidth().padding(16.dp))
            else Message(detail.value.exceptionOrNull()?.message ?: "", detail.retry)
        }
        if (hasBoth) item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(!dub, { dub = false; TrackPref.set(context, false) }, { Text("ซับไทย") })
                FilterChip(dub, { dub = true; TrackPref.set(context, true) }, { Text("พากย์ไทย") })
            }
        }
        if (seasons.size > 1) item {
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(seasons) { s -> FilterChip(s == current, { season = s }, { Text("Season $s") }) }
            }
        }
        if (shown.size > 8) item {
            AssistChip(
                { scope.launch { list.animateScrollToItem(list.layoutInfo.totalItemsCount - 1) } },
                { Text("ไปตอนล่าสุด") }, Modifier.padding(horizontal = 16.dp),
                leadingIcon = { Icon(Icons.Default.KeyboardDoubleArrowDown, null, Modifier.size(18.dp)) },
            )
        }
        itemsIndexed(shown, key = { _, e -> e.getString("url") }) { i, e ->
            val epUrl = e.getString("url")
            val num = e.optDouble("num")
            val info = if (num % 1.0 == 0.0) epMeta[num.toInt()] else null
            val name = info?.str("title")
            val preview = info?.str("thumbnail")
            // watched to the end: dimmed
            val seen = (Lib.fraction(epUrl) ?: 0f) >= 0.9f
            Column(Modifier.fillMaxWidth().padding(16.dp, 4.dp).graphicsLayer { alpha = if (seen) 0.5f else 1f }.clip(RoundedCornerShape(10.dp)).background(Panel).bounceClick { play(e) }) {
                Row(Modifier.fillMaxWidth().padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(128.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(8.dp)), contentAlignment = Alignment.Center) {
                        Poster(preview ?: fallback, Modifier.fillMaxSize().graphicsLayer { alpha = if (preview != null) 1f else 0.45f })
                        Box(Modifier.size(30.dp).background(Color(0x88000000), CircleShape), contentAlignment = Alignment.Center) {
                            Icon(Icons.Default.PlayArrow, null, tint = if (epUrl == last?.str("ep_url")) Accent else Color.White, modifier = Modifier.size(20.dp))
                        }
                    }
                    Column(Modifier.weight(1f).padding(start = 12.dp)) {
                        Text(e.getString("label") + if (seen) "  ✓" else "", color = if (epUrl == last?.str("ep_url")) Accent else Color.Unspecified)
                        name?.let { Text(it, color = Muted, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                        info?.optInt("length")?.takeIf { it > 0 }?.let { Text("$it นาที", color = Muted, fontSize = 11.sp) }
                    }
                }
                Lib.fraction(epUrl)?.let { f -> LinearProgressIndicator({ f }, Modifier.fillMaxWidth().height(3.dp)) }
            }
        }
    }
    // rows scrolled up must not show through the clock and battery
    Box(Modifier.fillMaxWidth().windowInsetsTopHeight(WindowInsets.statusBars).background(Bg.copy(alpha = 0.85f)))
    }
}
