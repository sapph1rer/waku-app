package dev.waku.app

import androidx.compose.ui.draw.clipToBounds
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.ui.platform.LocalContext
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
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
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.*
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Share
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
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
import androidx.compose.ui.text.style.TextAlign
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
    data object Scene : Route
    data object Profile : Route
    data object Devices : Route
    data object Summary : Route
    data object Friends : Route
    data object Party : Route
    data object Downloads : Route
    class Search(val query: String, val fallback: String? = null) : Route // not data: each visit starts fresh
    data class Detail(val card: JSONObject, val from: String? = null, val season: Int = -1) : Route // from: the poster it opened from
    data class Play(val detail: JSONObject, val episodes: List<JSONObject>, val index: Int, val from: Long = -1) : Route // from: ms, -1 = where it was left
}

/** My List and History (waku-core's library.json). */
object Lib {
    private var state by mutableStateOf(JSONObject())
    var notes by mutableStateOf(JSONObject())
    var json: JSONObject
        get() = state
        set(v) { state = v; notes = v.optJSONObject("notes") ?: JSONObject() }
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

private val season = Regex("(?i)[\\s:,-]*(season \\d+|\\d+(st|nd|rd|th) season)\\s*$")

class Nav(val stack: MutableList<Route>) {
    fun join(code: String) { Party.start(code); if (stack.last() != Route.Party) go(Route.Party) }
    fun go(r: Route) { stack.add(r) }
    fun back() { if (stack.size > 1) stack.removeAt(stack.lastIndex) }
    /** Looks a show up on the sites. Without its season: those words also fit every other show's second season. */
    fun find(title: String, romaji: String?) = go(Route.Search(title.replace(season, "").ifBlank { title }, romaji?.replace(season, "")))
    fun open(card: JSONObject, from: String? = null) = go(Route.Detail(card, from))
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
    LaunchedEffect(Pals.opened) { if (Pals.opened) { if (nav.stack.last() != Route.Friends) nav.go(Route.Friends); Pals.opened = false } }
    LaunchedEffect(Downloads.opened) { if (Downloads.opened) { if (nav.stack.last() != Route.Downloads) nav.go(Route.Downloads); Downloads.opened = false } }
    // the watch party went to another show
    LaunchedEffect(Party.pending) {
        val act = Party.pending ?: return@LaunchedEffect
        Party.route(act)?.let { r -> if (nav.stack.last() is Route.Play) nav.back(); nav.go(r) }
        Party.pending = null // last: it ends this effect
    }
    UpdateDialog()
    // every time the app is opened, also from the recent apps: is there a newer release? (quietly: offline is not an error here)
    val scope = rememberCoroutineScope()
    LifecycleEventEffect(Lifecycle.Event.ON_START) { Updates.visible = true; scope.launch { runCatching { Downloads.resume(context) }; runCatching { Updates.onOpen(context) } } }
    // the other devices: when the app is opened or left, after the player, and every five minutes in between
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { Updates.visible = false; Me.syncLater() }
    val playing = nav.stack.last() is Route.Play
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(playing) {
        if (!playing) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { while (true) { Me.syncLater(); delay(5 * 60_000) } }
    }
    // friends: what they sent, while the app is open
    LaunchedEffect(Me.json?.str("username")) { lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) { while (true) { Pals.poll(context); delay(60_000) } } }
    LaunchedEffect(Unit) {
        runCatching { Lib.refresh(); Notes.adopt(context) }
        runCatching { Me.refresh() }
        runCatching { Prefs.refresh() }
        runCatching { if (Core.ask("updateRules") == true) clearCache() }
        // AniList can take seconds: have Browse and On Air ready before they are opened
        prefetch(SCHEDULE) { schedule() }
        prefetch("$BROWSE 1") { discover() }
    }
    SharedTransitionLayout { CompositionLocalProvider(LocalShared provides this) { AnimatedContent(
        nav.stack.size to nav.stack.last(),
        transitionSpec = {
            val dir = if (targetState.first >= initialState.first) 1 else -1
            (fadeIn(tween(280, 60)) + slideInHorizontally(tween(380, easing = FastOutSlowInEasing)) { dir * it / 8 }) togetherWith fadeOut(tween(220))
        },
        contentKey = { it.first },
        label = "nav",
    ) { (level, route) ->
        CompositionLocalProvider(LocalPane provides this) { state.SaveableStateProvider("$level ${route.hashCode()}") {
            when (route) {
                Route.Tabs -> Tabs(nav)
                Route.Settings -> SettingsScreen(nav)
                Route.Scene -> SceneScreen(nav)
                Route.Profile -> ProfileScreen(nav)
                Route.Devices -> DevicesScreen(nav)
                Route.Summary -> SummaryScreen(nav)
                Route.Friends -> FriendsScreen(nav)
                Route.Party -> PartyScreen(nav)
                Route.Downloads -> DownloadsScreen(nav)
                is Route.Search -> SearchScreen(nav, route)
                is Route.Detail -> DetailScreen(nav, route.card, route.from, route.season)
                is Route.Play -> PlayerScreen(nav, route)
            }
        } }
    } } }
    VerifyScreen()
}

private class TabInfo(val name: String, val icon: ImageVector, val selected: ImageVector)
private val tabs = listOf(
    TabInfo("หน้าแรก", Icons.Outlined.Home, Icons.Filled.Home),
    TabInfo("สำรวจ", Icons.Outlined.Explore, Icons.Filled.Explore),
    TabInfo("รายการ", Icons.Outlined.Bookmarks, Icons.Filled.Bookmarks),
    TabInfo("ประวัติ", Icons.Outlined.History, Icons.Filled.History),
    TabInfo("ตารางฉาย", Icons.Outlined.CalendarMonth, Icons.Filled.CalendarMonth),
)

@Composable
private fun Tabs(nav: Nav) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    BackHandler(tab != 0) { tab = 0 }
    val holder = rememberSaveableStateHolder()
    Scaffold(bottomBar = {
        NavigationBar(containerColor = MaterialTheme.colorScheme.surfaceContainerLow) {
            tabs.forEachIndexed { i, t ->
                val on = tab == i
                val scale by animateFloatAsState(if (on) 1.12f else 1f, spring(0.45f, 500f), label = "icon")
                NavigationBarItem(
                    on, { tab = i }, { Icon(if (on) t.selected else t.icon, null, Modifier.graphicsLayer { scaleX = scale; scaleY = scale }) },
                    label = { Text(t.name, maxLines = 1, fontSize = 11.sp, fontWeight = if (on) FontWeight.Bold else FontWeight.Normal) },
                )
            }
        }
    }) { pad ->
        AnimatedContent(tab, Modifier.padding(pad), transitionSpec = {
            val dir = if (targetState > initialState) 1 else -1
            (fadeIn(tween(240, 60)) + slideInHorizontally(tween(340, easing = FastOutSlowInEasing)) { dir * it / 12 }) togetherWith fadeOut(tween(120))
        }, label = "tab") { t ->
            holder.SaveableStateProvider(t) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Box {
                            Avatar(Modifier.size(44.dp).bounceClick { nav.go(Route.Profile) }.semantics { contentDescription = "โปรไฟล์"; role = Role.Button })
                            if (Pals.news > 0) Badge(Modifier.align(Alignment.TopEnd), containerColor = Accent, contentColor = OnAccent) { Text("${Pals.news}") }
                        }
                        val title = Modifier.weight(1f).padding(start = 14.dp)
                        if (t == 0) Text("Waku", title, fontSize = 30.sp, lineHeight = 36.sp, fontWeight = FontWeight.Black, color = Accent)
                        else Text(tabs[t].name, title, fontSize = 26.sp, lineHeight = 36.sp, fontWeight = FontWeight.Bold)
                        if (Incognito.on) IconButton({ nav.go(Route.Settings) }) { Icon(Icons.Outlined.VisibilityOff, "หยุดบันทึกประวัติอยู่", tint = Accent) }
                        if (t == 0) IconButton({ nav.go(Route.Party) }) { Icon(Icons.Outlined.Groups, "ดูด้วยกัน", tint = if (Party.room != null) Accent else LocalContentColor.current) }
                        if (t == 0 || t == 2) IconButton({ nav.go(Route.Downloads) }) { Icon(Icons.Outlined.DownloadForOffline, "ดาวน์โหลด", tint = if (Downloads.active.isNotEmpty()) Accent else LocalContentColor.current) }
                        if (t != 0) IconButton({ nav.go(Route.Search("")) }) { Icon(Icons.Default.Search, "ค้นหา") }
                        IconButton({ nav.go(Route.Settings) }) { Icon(Icons.Outlined.Settings, "ตั้งค่า") }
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

/** Looks like the search field; opens the search page. */
@Composable
private fun SearchPill(nav: Nav) {
    Surface(
        { nav.go(Route.Search("")) }, Modifier.fillMaxWidth().padding(horizontal = 16.dp).height(56.dp),
        shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Row(Modifier.padding(start = 18.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Default.Search, null, tint = Muted)
            Text("ค้นหาอนิเมะ", color = Muted, modifier = Modifier.weight(1f).padding(horizontal = 14.dp), maxLines = 1)
            IconButton({ nav.go(Route.Scene) }) { Icon(Icons.Outlined.ImageSearch, "ค้นหาด้วยรูป", tint = Accent) }
        }
    }
}

private val card = 124.dp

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
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item("search") { SearchPill(nav) }
        list.firstOrNull()?.let { s -> item("hero") { Hero(nav, s.getString("id")) } }
        if (Lib.history.isNotEmpty()) item("continue") {
            Section("ดูต่อ") {
                items(Lib.history.take(15), key = { it.getJSONObject("card").getString("url") }) { h -> ContinueCard(nav, h, Modifier.animateItem()) }
            }
        }
        if (NewEps.fresh.isNotEmpty()) item("fresh") {
            Section("ตอนใหม่ในรายการ") {
                items(NewEps.fresh, key = { it.first.getString("url") }) { (c, ep) ->
                    val key = "fresh ${c.getString("url")}"
                    PosterCard(c.getString("title"), c.str("poster"), Modifier.width(card).animateItem(), "ตอน $ep ใหม่", key) { nav.open(c, key) }
                }
            }
        }
        // (nothing to go by: no row; the first show watched brings it)
        if (Lib.history.isNotEmpty() || Lib.myList.isNotEmpty()) item("recommended") {
            val shows = load("recommended") { Core.list("recommend") }.value?.getOrNull()
            if (!shows.isNullOrEmpty()) Column { Section("แนะนำสำหรับคุณ") {
                itemsIndexed(shows) { i, m ->
                    val title = m.str("title_english") ?: m.str("title_romaji") ?: ""
                    PosterCard(title, m.str("cover_url"), Modifier.width(card).appear(i), m.optInt("score").takeIf { it > 0 }?.let { "★ %.1f".format(it / 10.0) }) { nav.find(title, m.str("title_romaji")) }
                }
            } }
        }
        items(list, key = { it.getString("id") }) { s ->
            val id = s.getString("id")
            val latest = load("latest $id") { Core.list("latest", "source" to id, "page" to 1) }
            val cards = latest.value?.getOrNull()
            Section(s.getString("name"), if (latest.value?.isFailure == true) "เชื่อมต่อไม่ได้" else null) {
                if (cards != null) itemsIndexed(cards) { i, c ->
                    val key = "$id $i ${c.getString("url")}"
                    PosterCard(c.getString("title"), c.str("poster"), Modifier.width(card).appear(i), c.str("badge"), key) { nav.open(c, key) }
                } else if (latest.value == null) items(5) {
                    Box(Modifier.width(card).aspectRatio(0.7f).clip(RoundedCornerShape(16.dp)).shimmer())
                } else item {
                    FilledTonalButton({ Verify.retry(); latest.retry() }) { Icon(Icons.Default.Refresh, null, Modifier.size(18.dp)); Text("ลองใหม่", Modifier.padding(start = 8.dp)) }
                }
            }
        }
    }
}

@Composable
private fun ContinueCard(nav: Nav, h: JSONObject, modifier: Modifier) {
    val c = h.getJSONObject("card")
    val key = "continue ${c.getString("url")}"
    val seen = Lib.fraction(h.getString("ep_url"))
    Row(
        modifier.width(284.dp).bounceClick { nav.open(c, key) }.clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Poster(c.str("poster"), Modifier.width(72.dp).aspectRatio(0.7f).sharedPoster(key).clip(RoundedCornerShape(16.dp)))
        Column(Modifier.weight(1f).padding(start = 14.dp, end = 6.dp)) {
            Text(c.getString("title"), fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(h.epName("ep_label"), color = Accent, fontSize = 12.sp, modifier = Modifier.padding(top = 2.dp, bottom = 8.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            LinearProgressIndicator({ seen ?: 0f }, Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun Section(title: String, about: String? = null, content: LazyListScope.() -> Unit) {
    Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 28.dp, bottom = 12.dp)) {
        Text(title, fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.Bold)
        if (about != null) Text(about, color = Muted, fontSize = 13.sp)
    }
    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), content = content)
}

@Composable
private fun Hero(nav: Nav, source: String) {
    val latest = load("latest $source") { Core.list("latest", "source" to source, "page" to 1) }
    val cards = latest.value?.getOrNull()?.take(6)
    val shape = MaterialTheme.shapes.extraLarge
    if (cards.isNullOrEmpty()) {
        if (latest.value == null) Box(Modifier.fillMaxWidth().padding(16.dp).height(236.dp).clip(shape).shimmer())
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
        pager.animateScrollToPage(pager.currentPage + 1, animationSpec = tween(700, easing = FastOutSlowInEasing))
    }
    HorizontalPager(pager, Modifier.fillMaxWidth().padding(top = 16.dp).height(236.dp), contentPadding = PaddingValues(horizontal = 16.dp), pageSpacing = 10.dp) { n ->
        val c = cards[n % cards.size]
        val key = "hero $n"
        // no press-and-shrink here: it flickers when a swipe starts
        Box(Modifier.fillMaxSize().clip(shape).background(Panel).clickable { nav.open(c, key) }) {
            // slight parallax while swiping
            Poster(c.str("poster"), Modifier.fillMaxSize().graphicsLayer {
                translationX = (pager.currentPage - n + pager.currentPageOffsetFraction) * size.width * 0.35f
                alpha = 0.5f
            }, size = 24)
            Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(listOf(Color(0x330E0E10), Color(0xE60E0E10)))))
            Row(Modifier.fillMaxSize().padding(18.dp), verticalAlignment = Alignment.CenterVertically) {
                Poster(c.str("poster"), Modifier.fillMaxHeight().aspectRatio(0.7f).sharedPoster(key).clip(RoundedCornerShape(16.dp)))
                Column(Modifier.padding(start = 18.dp).weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Pill(c.str("badge") ?: "มาใหม่", color = MaterialTheme.colorScheme.primaryContainer, content = MaterialTheme.colorScheme.onPrimaryContainer)
                    Text(c.getString("title"), fontSize = 18.sp, lineHeight = 25.sp, fontWeight = FontWeight.Bold, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Row(Modifier.clip(CircleShape).background(Accent).padding(start = 10.dp, end = 16.dp, top = 7.dp, bottom = 7.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.PlayArrow, null, Modifier.size(20.dp), OnAccent)
                        Text("รับชม", color = OnAccent, fontSize = 13.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 4.dp))
                    }
                }
            }
        }
    }
    Row(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally)) {
        repeat(cards.size) { i ->
            val on = pager.currentPage % cards.size == i
            val width by animateDpAsState(if (on) 22.dp else 6.dp, spring(0.6f, 400f), label = "dot")
            Box(Modifier.size(width, 6.dp).clip(CircleShape).background(if (on) Accent else MaterialTheme.colorScheme.surfaceContainerHighest))
        }
    }
}

private val grid = GridCells.Adaptive(105.dp)
private val gridPad = PaddingValues(16.dp)
private val gap = Arrangement.spacedBy(12.dp)

@Composable
private fun SearchField(text: String, hint: String, onChange: (String) -> Unit, onSearch: () -> Unit, modifier: Modifier = Modifier, onImage: (() -> Unit)? = null) {
    val focus = LocalFocusManager.current
    val fill = MaterialTheme.colorScheme.surfaceContainerHigh
    TextField(
        text, { if (!Share.offer(it)) onChange(it) }, modifier, singleLine = true, placeholder = { Text(hint, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        shape = CircleShape, leadingIcon = { Icon(Icons.Default.Search, null) },
        trailingIcon = {
            if (text.isNotEmpty()) IconButton({ onChange("") }) { Icon(Icons.Default.Close, "ล้างข้อความ") }
            else if (onImage != null) IconButton(onImage) { Icon(Icons.Outlined.ImageSearch, "ค้นหาด้วยรูป", tint = Accent) }
        },
        colors = TextFieldDefaults.colors(
            focusedContainerColor = fill, unfocusedContainerColor = fill, focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        ),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(onSearch = { focus.clearFocus(); onSearch() }),
    )
}

@Composable
private fun SearchScreen(nav: Nav, route: Route.Search) {
    var text by rememberSaveable { mutableStateOf(route.query) }
    var query by rememberSaveable { mutableStateOf(route.query) }
    val context = LocalContext.current
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (route.query.isNotEmpty()) SearchHistory.add(context, route.query) else if (query.isEmpty()) focus.requestFocus() }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ nav.back() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
            SearchField(
                text, "ค้นหาอนิเมะ", { text = it }, { query = text.trim(); if (query.isNotEmpty()) SearchHistory.add(context, query) },
                Modifier.weight(1f).padding(end = 16.dp).focusRequester(focus),
            ) { nav.go(Route.Scene) }
        }
        // typing (or nothing asked yet): earlier searches that fit, instead of results
        if (query.isEmpty() || text.trim() != query) {
            var history by remember { mutableStateOf(SearchHistory.all(context)) }
            val fits = history.filter { text.isBlank() || it.contains(text.trim(), ignoreCase = true) }
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (text.isBlank()) item("image") {
                    Row(
                        Modifier.fillMaxWidth().bounceClick { nav.go(Route.Scene) }.clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.secondaryContainer).padding(16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Outlined.ImageSearch, null, Modifier.size(32.dp), Accent)
                        Column(Modifier.padding(start = 16.dp)) {
                            Text("ค้นหาด้วยรูป", fontWeight = FontWeight.SemiBold)
                            Text("หาชื่อเรื่องจากภาพในอนิเมะ", color = Muted, fontSize = 13.sp)
                        }
                    }
                }
                if (history.isNotEmpty() && text.isBlank()) item("head") {
                    Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("ค้นหาล่าสุด", fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                        TextButton({ SearchHistory.clear(context); history = emptyList() }) { Text("ล้าง") }
                    }
                }
                items(fits, key = { "h $it" }) { h ->
                    Row(
                        Modifier.fillMaxWidth().animateItem().clip(CircleShape).clickable { text = h; query = h; SearchHistory.add(context, h) }.padding(horizontal = 12.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Outlined.History, null, tint = Muted, modifier = Modifier.size(20.dp))
                        Text(h, modifier = Modifier.padding(start = 16.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            return@Column
        }
        var attempt by remember { mutableIntStateOf(0) }
        val found = remember(query, attempt) { Search(query, route.fallback?.takeIf { query == route.query }) }
        LaunchedEffect(found) { found.run() }
        if (found.busy) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(Verify.note ?: if (found.waiting.isEmpty()) "กำลังค้นหา…" else "กำลังค้นหาจาก ${found.waiting.joinToString(", ")}", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
        } else if (found.failed.isNotEmpty()) Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("ค้นหาไม่สำเร็จ: ${found.failed.joinToString(", ")}", color = Muted, fontSize = 12.sp, modifier = Modifier.weight(1f))
            TextButton({ Verify.retry(); searches.remove(query); attempt++ }) { Text("ลองใหม่") }
        }
        found.other?.let { Text("รวมผลการค้นหาของ $it", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        if (!found.busy && found.cards.isEmpty()) Empty(Icons.Outlined.SearchOff, "ไม่พบผลลัพธ์สำหรับ \"$query\"", "ลองใช้คำที่สั้นลง หรือค้นหาด้วยชื่อภาษาอังกฤษ", "ค้นหาด้วยรูป") { nav.go(Route.Scene) }
        LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
            items(found.cards, key = { it.getString("source") + it.getString("url") }) { c ->
                val more = c.optJSONArray("also")?.length() ?: 0
                val key = "search ${c.getString("url")}"
                PosterCard(c.getString("title"), c.str("poster"), Modifier.animateItem(), c.str("source") + if (more > 0) " +$more" else "", key) { nav.open(c, key) }
            }
        }
    }
}

private val searches = HashMap<String, Search>()

/**
 * Every source at once, best matches shown as they arrive. Sites list a show under different names (romaji, English,
 * Thai), so each site that did not find it is asked again by its other names, whatever the other sites found.
 */
private class Search(private val query: String, private val fallback: String?) {
    private val saved = searches[query]
    var cards: List<JSONObject> by mutableStateOf(saved?.cards ?: emptyList())
    var other: String? by mutableStateOf(saved?.other)
    var busy: Boolean by mutableStateOf(saved == null)
    private val all = LinkedHashMap<String, JSONObject>()
    private var alts = emptyList<String>()
    val waiting = mutableStateListOf<String>()
    val failed = mutableStateListOf<String>()

    suspend fun run() {
        if (!busy) return
        val sources = Core.list("sources").map { it.getString("id") }
        ask(sources, listOf(query))
        val poor = sources.filter { it !in failed && it !in found }
        if (poor.isNotEmpty()) {
            val titles = cards.take(3).map { it.getString("title") }
            val known = runCatching { (Core.ask("names", "q" to query, "titles" to JSONArray(titles)) as JSONArray).strings() }
                .getOrElse { if (it is CancellationException) throw it; emptyList() }
            // a long title nobody knows in full: its first word
            val first = query.split(Regex("\\s+")).firstOrNull { it.length >= 4 }?.takeIf { cards.isEmpty() && it != query }
            alts = (listOfNotNull(fallback) + known + listOfNotNull(first)).filter { !it.equals(query, true) }.distinctBy { it.lowercase() }
            if (alts.isNotEmpty()) {
                other = alts.first()
                ask(poor, alts)
            }
        }
        busy = false
        if (cards.isNotEmpty() && failed.isEmpty()) searches[query] = this
    }

    private val found = HashSet<String>() // sources with a proper match

    private suspend fun ask(sources: List<String>, names: List<String>) = coroutineScope {
        waiting.addAll(sources)
        for (id in sources) launch {
            val hits = runCatching { Core.list("searchSource", "source" to id, "names" to JSONArray(names)) }
                .getOrElse { if (it is CancellationException) throw it; failed.add(id); emptyList() }
            waiting.remove(id)
            if (hits.isEmpty()) return@launch
            for (c in hits) all.putIfAbsent(c.getString("source") + c.getString("url"), c)
            if (Core.obj("rank", "q" to query, "alts" to JSONArray(names), "cards" to JSONArray(hits)).getBoolean("good")) found.add(id)
            cards = Core.obj("rank", "q" to query, "alts" to JSONArray(alts), "cards" to JSONArray(all.values.toList())).getJSONArray("items").objects()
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
    if (e.message?.contains("anilist", ignoreCase = true) == true) "เชื่อมต่อ AniList ไม่ได้ โปรดลองอีกครั้ง" else e.message ?: ""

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

    SearchField(text, "ชื่อเรื่อง", { text = it; if (it.isEmpty()) search = "" }, { search = text.trim() }, Modifier.fillMaxWidth().padding(horizontal = 16.dp))
    LazyRow(Modifier.padding(top = 8.dp), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item { Chip("เรียง", sort, listOf("TRENDING_DESC" to "มาแรง", "POPULARITY_DESC" to "ยอดนิยม", "SCORE_DESC" to "คะแนน", "START_DATE_DESC" to "ใหม่สุด", "FAVOURITES_DESC" to "ถูกใจมากสุด")) { sort = it } }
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

    if (result.value == null) LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = 16.dp))
    result.value?.exceptionOrNull()?.let { Message(anilistError(it), result.retry) }
    if (items.isEmpty() && result.value == null) return LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
        items(12) { Box(Modifier.aspectRatio(0.7f).clip(RoundedCornerShape(16.dp)).shimmer()) }
    }
    LazyVerticalGrid(grid, state = state, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
        itemsIndexed(items) { i, m ->
            val romaji = m.str("title_romaji")
            val title = m.str("title_english") ?: romaji ?: m.str("title_native") ?: ""
            val score = m.optInt("score").takeIf { it > 0 }?.let { "★ %.1f".format(it / 10.0) }
            PosterCard(title, m.str("cover_url"), Modifier.appear(i), score) { nav.find(title, romaji) }
        }
    }
}

@Composable
private fun MyList(nav: Nav) {
    if (Lib.myList.isEmpty()) return Empty(Icons.Outlined.BookmarkAdd, "ยังไม่มีรายการ", "บันทึกเรื่องที่สนใจเพื่อติดตามตอนใหม่", "ค้นหาอนิเมะ") { nav.go(Route.Search("")) }
    val context = LocalContext.current
    var filter by rememberSaveable { mutableStateOf("") }
    var picked by rememberSaveable { mutableStateOf<String?>(null) }
    var naming by remember { mutableStateOf<String?>(null) } // the group being renamed; "" = a new one
    var deleting by remember { mutableStateOf(false) }
    val groups = Groups.names()
    val group = picked?.takeIf { it in groups }
    val inside = group?.let { Groups.urls(it) }
    val shown = Lib.myList.filter { (filter == "" || ListStatus.get(it.getString("url")) == filter) && (inside == null || it.getString("url") in inside) }
    val planned = Lib.myList.filter { ListStatus.get(it.getString("url")) == "plan" }
    var drawn by remember { mutableStateOf<JSONObject?>(null) }
    drawn?.let { c ->
        AlertDialog(
            { drawn = null }, title = { Text("สุ่มเรื่อง") },
            text = {
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                    Poster(c.str("poster"), Modifier.width(170.dp).aspectRatio(0.7f).clip(RoundedCornerShape(16.dp)))
                    Text(c.getString("title"), Modifier.padding(top = 14.dp), fontSize = 16.sp, lineHeight = 23.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
            },
            confirmButton = { TextButton({ drawn = null; nav.open(c) }) { Text("เปิด") } },
            dismissButton = if (planned.size > 1) ({ TextButton({ drawn = planned.filter { it.getString("url") != c.getString("url") }.random() }) { Text("สุ่มใหม่") } }) else null,
        )
    }
    Column {
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(listOf("" to "ทั้งหมด") + ListStatus.all) { (v, name) ->
                val n = if (v == "") Lib.myList.size else Lib.myList.count { ListStatus.get(it.getString("url")) == v }
                FilterChip(filter == v, { filter = v }, { Text("$name $n") })
            }
        }
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(groups) { g ->
                val urls = Groups.urls(g)
                FilterChip(g == group, { picked = if (g == group) null else g }, { Text("$g ${Lib.myList.count { it.getString("url") in urls }}") }, leadingIcon = { Icon(Icons.Outlined.Folder, null, Modifier.size(18.dp)) })
            }
            if (planned.isNotEmpty()) item { AssistChip({ drawn = planned.random() }, { Text("สุ่มเรื่อง") }, leadingIcon = { Icon(Icons.Default.Shuffle, null, Modifier.size(18.dp)) }) }
            item { AssistChip({ naming = "" }, { Text("สร้างกลุ่ม") }, leadingIcon = { Icon(Icons.Default.Add, null, Modifier.size(18.dp)) }) }
        }
        if (group != null) Row(Modifier.padding(horizontal = 8.dp)) {
            TextButton({ naming = group }) { Text("เปลี่ยนชื่อกลุ่ม") }
            TextButton({ deleting = true }) { Text("ลบกลุ่ม") }
        }
        naming?.let { old ->
            GroupName(old, groups, { naming = null }) {
                if (old == "") Groups.create(it) else Groups.rename(old, it)
                picked = it
            }
        }
        if (deleting && group != null) AlertDialog(
            { deleting = false }, title = { Text("ลบกลุ่ม \"$group\"?") }, text = { Text("อนิเมะในกลุ่มจะยังอยู่ในรายการของคุณ") },
            confirmButton = { TextButton({ Groups.delete(group); deleting = false }) { Text("ลบกลุ่ม") } },
            dismissButton = { TextButton({ deleting = false }) { Text("ยกเลิก") } },
        )
        if (shown.isEmpty()) {
            if (group != null && filter == "") Empty(Icons.Outlined.Folder, "ยังไม่มีอนิเมะในกลุ่มนี้", "เพิ่มได้จากปุ่ม \"กลุ่ม\" ในหน้าอนิเมะ")
            else Empty(Icons.Outlined.Bookmarks, "ไม่มีรายการที่ตรงกัน")
        }
        LazyVerticalGrid(grid, contentPadding = gridPad, horizontalArrangement = gap, verticalArrangement = gap) {
            items(shown, key = { it.getString("url") }) { c ->
                val key = "list ${c.getString("url")}"
                PosterCard(c.getString("title"), c.str("poster"), Modifier.animateItem(), c.str("source"), key) { nav.open(c, key) }
            }
        }
    }
}

/** Asks for a group's name; `old` is "" for a new group. */
@Composable
private fun GroupName(old: String, taken: List<String>, close: () -> Unit, done: (String) -> Unit) {
    var text by remember { mutableStateOf(old) }
    val name = text.trim()
    val used = name != old && name in taken
    AlertDialog(
        close, title = { Text(if (old == "") "สร้างกลุ่ม" else "เปลี่ยนชื่อกลุ่ม") },
        text = {
            OutlinedTextField(
                text, { text = it.take(30) }, singleLine = true, isError = used, label = { Text("ชื่อกลุ่ม") }, placeholder = { Text("เช่น รอพากย์ไทย") },
                supportingText = if (used) ({ Text("มีกลุ่มชื่อนี้แล้ว") }) else null,
            )
        },
        confirmButton = { TextButton({ close(); done(name) }, enabled = name.isNotEmpty() && !used) { Text("ตกลง") } },
        dismissButton = { TextButton(close) { Text("ยกเลิก") } },
    )
}

/** Which groups a show is in: tick and untick, or make a new one. */
@Composable
private fun GroupPicker(url: String) {
    val context = LocalContext.current
    var open by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    val groups = Groups.names()
    val mine = groups.filter { url in Groups.urls(it) }
    FilterChip(
        mine.isNotEmpty(), { if (groups.isEmpty()) naming = true else open = true },
        { Text(when (mine.size) { 0 -> "กลุ่ม"; 1 -> mine[0]; else -> "${mine.size} กลุ่ม" }) }, leadingIcon = { Icon(Icons.Outlined.Folder, null, Modifier.size(18.dp)) },
    )
    if (open) AlertDialog(
        { open = false }, title = { Text("เพิ่มไปยังกลุ่ม") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                groups.forEach { g ->
                    Row(Modifier.fillMaxWidth().toggleable(g in mine, role = Role.Checkbox) { Groups.put(g, url, it) }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(g in mine, null)
                        Text(g, Modifier.padding(start = 12.dp), fontSize = 16.sp)
                    }
                }
            }
        },
        confirmButton = { TextButton({ open = false }) { Text("เสร็จ") } },
        dismissButton = { TextButton({ naming = true }) { Text("สร้างกลุ่ม") } },
    )
    if (naming) GroupName("", groups, { naming = false }) { Groups.create(it); Groups.put(it, url, true) }
}

private val thai = Locale.forLanguageTag("th")
private fun JSONObject.time(k: String) = Instant.ofEpochSecond(optLong(k)).atZone(ZoneId.systemDefault())

@Composable
private fun History(nav: Nav) {
    val scope = rememberCoroutineScope()
    if (Lib.history.isEmpty()) return if (Incognito.on) Empty(Icons.Outlined.VisibilityOff, "หยุดบันทึกประวัติอยู่", null, "ไปที่การตั้งค่า") { nav.go(Route.Settings) }
        else Empty(Icons.Outlined.History, "ยังไม่มีประวัติการดู", null, "ค้นหาอนิเมะ") { nav.go(Route.Search("")) }
    val today = LocalDate.now()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Lib.history.groupBy { it.time("when").toLocalDate() }.forEach { (day, list) ->
            item("day $day") {
                val name = when (day) { today -> "วันนี้"; today.minusDays(1) -> "เมื่อวาน"; else -> day.format(DateTimeFormatter.ofPattern("EEEE d MMMM", thai)) }
                Text(name, color = Muted, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, modifier = Modifier.padding(start = 4.dp, top = 14.dp, bottom = 2.dp).animateItem())
            }
            items(list, key = { it.getString("ep_url") }) { h ->
                val c = h.getJSONObject("card")
                val url = h.getString("ep_url")
                val key = "history $url"
                Row(
                    Modifier.fillMaxWidth().animateItem().bounceClick { nav.open(c, key) }.clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Poster(c.str("poster"), Modifier.width(64.dp).aspectRatio(0.7f).sharedPoster(key).clip(RoundedCornerShape(16.dp)))
                    Column(Modifier.weight(1f).padding(start = 14.dp)) {
                        Text(c.getString("title"), fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text("${h.epName("ep_label")} · ${if (h.optBoolean("dub")) "พากย์ไทย" else "ซับไทย"} · ${h.time("when").format(DateTimeFormatter.ofPattern("HH:mm"))}", color = Muted, fontSize = 12.sp)
                        Lib.fraction(url)?.let { f -> LinearProgressIndicator({ f }, Modifier.fillMaxWidth().padding(top = 8.dp)) }
                    }
                    IconButton({ scope.launch { Lib.json = Core.obj("unwatch", "url" to url) } }) { Icon(Icons.Default.Close, "ลบออกจากประวัติ", tint = Muted) }
                }
            }
        }
    }
}

@Composable
private fun OnAir(nav: Nav) {
    var day by rememberSaveable { mutableIntStateOf(0) }
    val today = LocalDate.now()
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), Arrangement.spacedBy(6.dp)) {
        (0..6).forEach { d ->
            val date = today.plusDays(d.toLong())
            val on = day == d
            val fill by animateColorAsState(if (on) Accent else MaterialTheme.colorScheme.surfaceContainer, label = "day")
            val ink = if (on) OnAccent else MaterialTheme.colorScheme.onSurface
            Column(
                Modifier.weight(1f).clip(RoundedCornerShape(20.dp)).background(fill).selectable(on, role = Role.Tab) { day = d }.padding(vertical = 10.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(if (d == 0) "วันนี้" else date.format(DateTimeFormatter.ofPattern("EEE", thai)), color = ink, fontSize = 11.sp, maxLines = 1)
                Text("${date.dayOfMonth}", color = ink, fontSize = 18.sp, fontWeight = FontWeight.Bold)
            }
        }
    }
    // one saved copy whatever the date: yesterday's still covers six of today's seven days
    val week = load(SCHEDULE) { schedule() }
    val r = week.value ?: return Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp)) { repeat(5) { Box(Modifier.fillMaxWidth().height(100.dp).clip(MaterialTheme.shapes.large).shimmer()) } }
    r.exceptionOrNull()?.let { return Message(anilistError(it), week.retry) }
    AnimatedContent(day, transitionSpec = {
        val dir = if (targetState > initialState) 1 else -1
        (slideInHorizontally(tween(340, easing = FastOutSlowInEasing)) { dir * it / 4 } + fadeIn(tween(240, 40))) togetherWith (slideOutHorizontally { -dir * it / 4 } + fadeOut(tween(120)))
    }, label = "day") { d ->
        val list = r.getOrThrow().filter { it.time("at").toLocalDate() == today.plusDays(d.toLong()) }
        if (list.isEmpty()) return@AnimatedContent Empty(Icons.Outlined.EventBusy, "ไม่มีตอนใหม่ในวันนี้")
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(list) { a ->
                val aired = a.getLong("at") * 1000 < System.currentTimeMillis()
                Row(
                    Modifier.fillMaxWidth().bounceClick { nav.find(a.getString("title"), a.str("romaji")) }.clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainer).padding(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Poster(a.str("cover"), Modifier.width(60.dp).aspectRatio(0.7f).clip(RoundedCornerShape(16.dp)))
                    Column(Modifier.weight(1f).padding(horizontal = 14.dp)) {
                        Text(a.getString("title"), fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Text("ตอนที่ ${a.getInt("episode")}" + if (aired) " · ออกอากาศแล้ว" else "", color = Muted, fontSize = 12.sp)
                    }
                    Text(a.time("at").format(DateTimeFormatter.ofPattern("HH:mm")), color = if (aired) Muted else Accent, fontSize = 17.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(end = 6.dp))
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
                found == null -> DropdownMenuItem({ Text("กำลังค้นหาแหล่งอื่น…") }, {}, enabled = false)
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

/** One line of the season menu: "ซีซั่น 2: ชื่อ". */
private fun partName(c: JSONObject): String {
    val (s, p) = c.getInt("season") to c.getInt("part")
    val kind = when {
        s > 0 -> "ซีซั่น $s" + if (p > 0) " พาร์ท $p" else ""
        !c.isNull("on_page") -> "ตอนพิเศษ"
        else -> when (val f = c.str("format")) { "MOVIE" -> "มูฟวี่"; "SPECIAL" -> "ตอนพิเศษ"; "TV_SHORT" -> "TV"; else -> f ?: "อื่นๆ" }
    }
    return listOfNotNull(kind, c.str("title_english") ?: c.str("title_romaji")).joinToString(": ")
}

/** Every season of the show, then its movies and specials: those of this page change the list, the others open their own page. */
@Composable
private fun SeasonMenu(nav: Nav, source: String, meta: JSONObject?, seasons: List<Int>, current: Int, onSeason: (Int) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val adult = load("sources ${Prefs.adult}") { Core.list("sources") }.value?.getOrNull()?.any { it.getString("id") == source && it.getBoolean("adult") } != false
    val id = meta?.optLong("anilist_id")?.takeIf { it > 0 && !adult }
    val list = load("parts $id $seasons") { Core.list("parts", "id" to id, "seasons" to JSONArray(seasons)) }.value?.getOrNull().orEmpty()
    if (list.size < 2) return
    var open by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    fun isNow(c: JSONObject) = c.getBoolean("here") || !c.isNull("on_page") && c.getInt("on_page") == current
    fun pick(c: JSONObject) {
        if (isNow(c)) return
        if (!c.isNull("on_page")) return onSeason(c.getInt("on_page"))
        busy = true
        scope.launch {
            runCatching { Core.ask("findPart", "source" to source, "id" to id, "part" to c.getLong("id")) as JSONObject? }.onSuccess { r ->
                if (r != null) nav.stack[nav.stack.lastIndex] = Route.Detail(r.getJSONObject("card"), season = r.optInt("season", -1))
                else {
                    Toast.makeText(context, "ไม่พบรายการที่ตรงกัน กำลังแสดงผลการค้นหา", Toast.LENGTH_LONG).show()
                    nav.find(c.str("title_english") ?: c.str("title_romaji") ?: "", c.str("title_romaji"))
                }
            }.onFailure { if (it is CancellationException) throw it; Toast.makeText(context, "ค้นหาไม่สำเร็จ โปรดลองอีกครั้ง", Toast.LENGTH_SHORT).show() }
            busy = false
        }
    }
    Box(Modifier.fillMaxWidth().padding(16.dp, 8.dp)) {
        Surface({ open = true }, Modifier.fillMaxWidth().heightIn(min = 52.dp), enabled = !busy, shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerHigh) {
            Row(Modifier.padding(start = 16.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(if (busy) "กำลังค้นหา…" else list.firstOrNull(::isNow)?.let(::partName) ?: "เลือกซีซั่น", Modifier.weight(1f), fontSize = 16.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (busy) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) else Icon(Icons.Default.ArrowDropDown, null)
            }
        }
        DropdownMenu(open, { open = false }, Modifier.widthIn(min = 300.dp).heightIn(max = 460.dp)) {
            list.forEach { c ->
                val out = c.getBoolean("released") || !c.isNull("on_page")
                val facts = listOfNotNull(if (out) null else "ยังไม่ฉาย", c.optInt("year").takeIf { it > 0 }?.toString(), c.optInt("episodes").takeIf { it > 0 }?.let { "$it ตอน" })
                DropdownMenuItem({
                    Column(Modifier.padding(vertical = 6.dp)) {
                        Text(partName(c), fontSize = 15.sp, lineHeight = 21.sp, color = if (isNow(c)) Accent else Color.Unspecified, fontWeight = if (isNow(c)) FontWeight.SemiBold else null, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        if (facts.isNotEmpty()) Text(facts.joinToString(" · "), color = Muted, fontSize = 12.sp)
                    }
                }, { open = false; pick(c) }, enabled = out)
            }
        }
    }
}

/** A wide button with its picture and name; filled while it is on. */
@Composable
private fun Action(icon: ImageVector, label: String, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val fill by animateColorAsState(if (on) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh, label = "action")
    Surface(onClick, modifier.height(48.dp), shape = CircleShape, color = fill) {
        Row(horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            AnimatedContent(icon, transitionSpec = { (scaleIn(spring(0.4f, 500f)) + fadeIn()) togetherWith (scaleOut() + fadeOut()) }, label = "icon") { Icon(it, null, Modifier.size(20.dp), Accent) }
            Text(label, Modifier.padding(start = 8.dp), fontSize = 14.sp, fontWeight = FontWeight.Medium)
        }
    }
}

@Composable
private fun DetailScreen(nav: Nav, card: JSONObject, from: String?, opened: Int) {
    val context = LocalContext.current
    val source = card.getString("source")
    val url = card.getString("url")
    val scope = rememberCoroutineScope()
    val detail = load("detail $source $url") { Core.obj("detail", "source" to source, "url" to url) }
    val d = detail.value?.getOrNull()
    val episodes = remember(d) { d?.getJSONArray("episodes").objects() }
    val title = d?.str("title") ?: card.getString("title")
    val meta = if (d == null) null else load("meta $url") { Core.obj("meta", "title" to title, "url" to url, "eps" to episodes.size) }.value?.getOrNull()?.takeIf { it.optBoolean("matched") }
    LaunchedEffect(episodes) { if (episodes.isNotEmpty()) NewEps.seen(url, NewEps.latest(episodes)) }
    val last = Lib.history.firstOrNull { it.getJSONObject("card").getString("url") == url }
    var dub by rememberSaveable { mutableStateOf(last?.optBoolean("dub") ?: TrackPref.dub(context)) }
    var season by rememberSaveable { mutableIntStateOf(opened) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val hasBoth = episodes.any { it.optBoolean("dub") } && episodes.any { !it.optBoolean("dub") }
    val track = if (hasBoth) episodes.filter { it.optBoolean("dub") == dub } else episodes
    val seasons = track.map { it.optInt("season") }.distinct()
    fun watched(e: JSONObject) = (Lib.fraction(e.getString("url")) ?: 0f) >= 0.9f
    // the episode of the last visit, or the one after it when that was watched to the end
    val lastAt = track.indexOfFirst { it.getString("url") == last?.str("ep_url") }
    val resume = track.getOrNull(lastAt)?.let { if (watched(it)) track.getOrNull(lastAt + 1) ?: it else it }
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

    /** Marks episodes as watched (`last`: the one that becomes the place in History) or not watched. */
    fun mark(eps: List<JSONObject>, seen: Boolean, last: JSONObject? = null) {
        val entry = JSONObject(card.toString()).put("title", title).put("poster", poster ?: JSONObject.NULL)
        scope.launch {
            runCatching { Lib.json = Core.obj("mark", "urls" to JSONArray(eps.map { it.getString("url") }), "seen" to seen, "card" to entry, "ep" to last.takeIf { !Incognito.on }) }
                .onFailure { if (it is CancellationException) throw it; Toast.makeText(context, "บันทึกไม่สำเร็จ โปรดลองอีกครั้ง", Toast.LENGTH_SHORT).show() }
        }
    }

    fun download(eps: List<JSONObject>) = Downloads.add(context, JSONObject(card.toString()).put("title", title).put("poster", poster ?: JSONObject.NULL), eps)
    var picking by remember { mutableStateOf(false) }
    if (picking) DownloadPicker(shown, { picking = false }, ::download)

    val down by produceState(false, source) { value = runCatching { Core.ask("isDown", "source" to source) == true }.getOrDefault(false) }

    Box(Modifier.fillMaxSize()) {
    val list = rememberLazyListState()
    LazyColumn(Modifier.fillMaxSize().navigationBarsPadding(), state = list, contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Box(Modifier.fillMaxWidth().height(340.dp).clipToBounds()) {
                // moves slower than the page
                Poster(meta?.str("banner_url") ?: meta?.str("cover_url") ?: card.str("poster"), Modifier.fillMaxSize().graphicsLayer {
                    alpha = 0.5f
                    translationY = if (list.firstVisibleItemIndex == 0) list.firstVisibleItemScrollOffset * 0.4f else 0f
                })
                Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(Color(0x660E0E10), Color.Transparent, Bg))))
                Row(Modifier.align(Alignment.BottomStart).padding(horizontal = 20.dp, vertical = 12.dp), verticalAlignment = Alignment.Bottom) {
                    Poster(poster, Modifier.width(128.dp).aspectRatio(0.7f).sharedPoster(from).clip(RoundedCornerShape(16.dp)))
                    Column(Modifier.padding(start = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(title, fontSize = 21.sp, lineHeight = 29.sp, fontWeight = FontWeight.Bold, maxLines = 4, overflow = TextOverflow.Ellipsis)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            meta?.optInt("score")?.takeIf { it > 0 }?.let { Pill("★ %.1f".format(it / 10.0), color = MaterialTheme.colorScheme.primaryContainer, content = MaterialTheme.colorScheme.onPrimaryContainer) }
                            meta?.optInt("year")?.takeIf { it > 0 }?.let { Pill("$it") }
                            if (episodes.isNotEmpty()) Pill("${track.size} ตอน")
                        }
                    }
                }
            }
        }
        item {
            Button({ (resume ?: track.firstOrNull())?.let(::play) }, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).height(56.dp), enabled = track.isNotEmpty()) {
                Icon(Icons.Default.PlayArrow, null)
                Text(if (resume != null) (if (watched(resume)) "ดูอีกครั้ง " else "ดูต่อ ") + resume.epName() else "เริ่มดู", Modifier.padding(start = 8.dp), fontSize = 16.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        item {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                val saved = Lib.has(url)
                Action(if (saved) Icons.Filled.Bookmark else Icons.Outlined.BookmarkAdd, if (saved) "บันทึกแล้ว" else "บันทึก", saved, Modifier.weight(1f)) {
                    val entry = JSONObject(card.toString()).put("title", title).put("poster", poster ?: JSONObject.NULL)
                    scope.launch { Lib.json = Core.obj("toggleList", "card" to entry) }
                }
                val sources = load("sources ${Prefs.adult}") { Core.list("sources") }.value?.getOrNull()
                if (sources?.any { it.getString("id") == source && !it.getBoolean("adult") } == true) {
                    var share by remember { mutableStateOf(false) }
                    Action(Icons.Outlined.Share, "แชร์", false, Modifier.weight(1f)) { if (Pals.of("friends").isEmpty()) Share.send(context, source, url, title) else share = true }
                    if (share) SendDialog("แชร์", JSONObject().put("k", "anime").put("link", Share.link(source, url, title)).put("title", title), "แอปอื่น" to { Share.send(context, source, url, title) }) { share = false }
                }
            }
        }
        item {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SourcePicker(source, title) { nav.stack[nav.stack.lastIndex] = Route.Detail(it) }
                if (Lib.has(url)) {
                    Chip("สถานะ", ListStatus.get(url), ListStatus.all) { ListStatus.set(url, it) }
                    GroupPicker(url)
                }
            }
        }
        if (down) item {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).clip(MaterialTheme.shapes.medium).background(MaterialTheme.colorScheme.secondaryContainer).padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.WarningAmber, null, tint = Accent)
                Text("$source มีปัญหาในขณะนี้ ระบบจะเลือกแหล่งอื่นให้อัตโนมัติ", Modifier.padding(start = 12.dp), fontSize = 13.sp, lineHeight = 19.sp)
            }
        }
        val synopsis = d?.str("synopsis") ?: meta?.str("description")
        if (synopsis != null) item {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).clip(MaterialTheme.shapes.large).background(MaterialTheme.colorScheme.surfaceContainerLow)
                    .clickable { expanded = !expanded }.animateContentSize(spring(0.8f, 400f)).padding(16.dp),
            ) {
                Text("เรื่องย่อ", fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(bottom = 6.dp))
                Text(synopsis, color = Muted, fontSize = 14.sp, lineHeight = 22.sp, maxLines = if (expanded) 99 else 3, overflow = TextOverflow.Ellipsis)
                Text(if (expanded) "ย่อ" else "อ่านเพิ่ม", color = Accent, fontSize = 13.sp, fontWeight = FontWeight.Medium, modifier = Modifier.padding(top = 6.dp))
            }
        }
        if (d == null) item {
            if (detail.value == null) Column(Modifier.padding(16.dp)) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Verify.note?.let { Text(it, color = Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 6.dp)) }
            }
            else {
                val why = detail.value.exceptionOrNull()?.message ?: ""
                Message(why, detail.retry)
                TextButton({ Report.send(context, listOf("เรื่อง" to title, "แหล่ง" to source, "หน้าเว็บ" to url), why) }, Modifier.fillMaxWidth()) { Text("รายงานปัญหา") }
            }
        }
        if (hasBoth) item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(!dub, { dub = false; TrackPref.set(context, false) }, { Text("ซับไทย") })
                FilterChip(dub, { dub = true; TrackPref.set(context, true) }, { Text("พากย์ไทย") })
            }
        }
        if (d != null) item { SeasonMenu(nav, source, meta, seasons, current) { season = it } }
        if (shown.isNotEmpty()) item {
            Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 12.dp, top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("ตอนทั้งหมด", fontSize = 20.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f))
                IconButton({ picking = true }) { Icon(Icons.Outlined.DownloadForOffline, "ดาวน์โหลด", tint = Accent) }
                if (shown.size > 8) TextButton({ scope.launch { list.animateScrollToItem(list.layoutInfo.totalItemsCount - 1) } }) {
                    Text("ตอนล่าสุด")
                    Icon(Icons.Default.KeyboardArrowDown, null)
                }
            }
        }
        itemsIndexed(shown, key = { _, e -> e.getString("url") }) { i, e ->
            val epUrl = e.getString("url")
            val num = e.optDouble("num")
            val info = if (num % 1.0 == 0.0) epMeta[num.toInt()] else null
            val name = info?.str("title")
            val preview = info?.str("thumbnail")
            // watched to the end: dimmed
            val seen = watched(e)
            val file = Downloads.file(epUrl)
            val job = Downloads.job(epUrl)
            Column(Modifier.fillMaxWidth().padding(16.dp, 4.dp).appear(i).bounceClick { play(e) }.graphicsLayer { alpha = if (seen) 0.55f else 1f }
                .clip(MaterialTheme.shapes.large).background(if (epUrl == last?.str("ep_url")) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainer)) {
                Row(Modifier.fillMaxWidth().padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.width(128.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(16.dp)), contentAlignment = Alignment.Center) {
                        Poster(preview ?: fallback, Modifier.fillMaxSize().graphicsLayer { alpha = if (preview != null) 1f else 0.45f })
                        Box(Modifier.size(30.dp).background(Color(0x88000000), CircleShape), contentAlignment = Alignment.Center) {
                            Icon(Icons.Default.PlayArrow, null, tint = if (epUrl == last?.str("ep_url")) Accent else Color.White, modifier = Modifier.size(20.dp))
                        }
                    }
                    Column(Modifier.weight(1f).padding(start = 12.dp)) {
                        Text(e.epName(), fontWeight = FontWeight.SemiBold, color = if (epUrl == last?.str("ep_url")) Accent else Color.Unspecified)
                        name?.let { Text(it, color = Muted, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                        val facts = listOfNotNull(info?.optInt("length")?.takeIf { it > 0 }?.let { "$it นาที" }, if (seen) "ดูจบแล้ว" else null, when {
                            file != null -> "ดาวน์โหลดแล้ว"
                            job == null -> null
                            Downloads.failed(job) -> "ดาวน์โหลดไม่สำเร็จ"
                            else -> Downloads.part(job)?.let { "ดาวน์โหลด ${(it * 100).toInt()}%" } ?: "รอดาวน์โหลด"
                        })
                        if (facts.isNotEmpty()) Text(facts.joinToString(" · "), color = Muted, fontSize = 12.sp)
                    }
                    Box {
                        var menu by remember { mutableStateOf(false) }
                        IconButton({ menu = true }) { Icon(Icons.Default.MoreVert, "ตัวเลือกของ ${e.epName()}", tint = Muted) }
                        DropdownMenu(menu, { menu = false }) {
                            val at = track.indexOf(e)
                            if (job != null && !Downloads.failed(job)) DropdownMenuItem({ Text("ยกเลิกดาวน์โหลด") }, { menu = false; Downloads.cancel(job) })
                            else if (file == null) DropdownMenuItem({ Text("ดาวน์โหลด") }, { menu = false; download(listOf(e)) })
                            DropdownMenuItem({ Text("ทำเครื่องหมายว่าดูถึงตอนนี้") }, { menu = false; mark(track.take(at + 1), true, e) })
                            DropdownMenuItem({ Text(if (seen) "ทำเครื่องหมายว่ายังไม่ได้ดู" else "ทำเครื่องหมายว่าดูแล้ว") }, { menu = false; mark(listOf(e), !seen) })
                            if (track.any(::watched)) DropdownMenuItem({ Text("ล้างเครื่องหมายทั้งหมด") }, { menu = false; mark(track, false) })
                        }
                    }
                }
                Lib.fraction(epUrl)?.let { f -> LinearProgressIndicator({ f }, Modifier.fillMaxWidth().height(3.dp)) }
            }
        }
    }
    // the bar fills in as the picture scrolls away: rows must not show through the clock and battery
    val past by remember { derivedStateOf { list.firstVisibleItemIndex > 0 || list.firstVisibleItemScrollOffset > 500 } }
    val fill by animateColorAsState(if (past) MaterialTheme.colorScheme.surfaceContainer else Color.Transparent, label = "bar")
    Row(Modifier.fillMaxWidth().background(fill).statusBarsPadding().padding(horizontal = 4.dp).height(56.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton({ nav.back() }, colors = IconButtonDefaults.iconButtonColors(containerColor = if (past) Color.Transparent else Color(0x990E0E10))) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "กลับ") }
        AnimatedVisibility(past, enter = fadeIn() + slideInVertically { it / 2 }, exit = fadeOut()) {
            Text(title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 8.dp))
        }
    }
    }
}
