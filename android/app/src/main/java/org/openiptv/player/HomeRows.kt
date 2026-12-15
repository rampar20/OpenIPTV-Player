package org.openiptv.player

import android.os.Build
import androidx.tv.material3.LocalTextStyle
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import uniffi.openiptv_mobile.HomeLayout
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.runtime.key
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import coil.compose.AsyncImage
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.openiptv_mobile.Category
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.animation.Crossfade
import android.content.ActivityNotFoundException
import android.content.Intent
import android.speech.RecognizerIntent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.PlaylistException
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.Programme
import uniffi.openiptv_mobile.ResumeRow
import uniffi.openiptv_mobile.formatDate
import uniffi.openiptv_mobile.versionLabel

/** How a card is drawn. */
internal enum class CardShape { Poster, Wide, Channel, SmallPoster, SmallChannel }

internal class RowCard(val key: String, val item: Item, val shape: CardShape, val resume: ResumeRow? = null) {
    val progress: Float? get() = resume?.let { if (it.durationSecs > 0) (it.positionSecs / it.durationSecs).toFloat().coerceIn(0f, 1f) else null }
}

/** A row. A category's row has no cards until it comes into view and its titles are fetched. */
internal class HomeRow(
    val key: String,
    val title: String,
    val cards: List<RowCard>,
    val viewAll: Kind?,
    val viewAllCatchUp: Boolean = false,
    val category: Category? = null,
)

private val RailClosed = 76.dp
private val RailOpen = 260.dp
private val HeaderHeight = 214.dp
/** How long the focus rests on a card before the header follows it, so passing along a row costs nothing. */
private const val HEADER_REST_MS = 450L
/** Titles in a category's row; View All has the rest. */
private const val ROW_TITLES = 20
/** How long each title the header shows by itself stays. */
private const val HEADER_ROTATE_MS = 8_000L
/** How long the header stays on a title the viewer moved onto before it goes back to its own (#105). */
private const val HEADER_HOLD_MS = 15_000L
/** The last row's one tile, which opens Customize Home Screen (#105). */
private const val CUSTOMIZE_ROW = "customize"
/** One category's fetch at a time, so scrolling Home never asks the panel for several at once. */
private val fetching = Mutex()

/** A category row's cards: what is in memory, else one fetch from the panel. */
private suspend fun rowCards(store: PlaylistStore, category: Category): List<RowCard> = withContext(Dispatchers.IO) {
    val titles = runCatching { store.cachedItems(category) ?: fetching.withLock { store.items(category) } }.getOrNull().orEmpty()
    titles.take(ROW_TITLES).map { RowCard("p-${it.id}", it, CardShape.Poster) }
}

/**
 * Home's rows (#105): Continue Watching (films and episodes), then LiveTV's favourite channels
 * and Movies' and Series' three categories in the order Customize Home Screen set, then its
 * tile. Empty rows are left out. Category rows' titles are fetched as each comes into view.
 */
private suspend fun homeRows(store: PlaylistStore): List<HomeRow> = withContext(Dispatchers.IO) {
    fun <T> safe(get: () -> List<T>): List<T> = runCatching(get).getOrDefault(emptyList())
    val rows = mutableListOf<HomeRow>()
    safe { store.resumeRows() }.takeIf { it.isNotEmpty() }?.let { resume ->
        rows += HomeRow("resume", "Continue Watching", resume.map { RowCard("r-${it.watchId}", it.item, CardShape.Wide, it) }, null, viewAllCatchUp = true)
    }
    val layout = runCatching { store.homeLayout() }.getOrNull()
    for (section in layout?.sections ?: listOf(Kind.LIVE, Kind.MOVIE, Kind.SERIES)) {
        when (section) {
            Kind.LIVE -> safe { store.favorites(Kind.LIVE) }.takeIf { it.isNotEmpty() }?.let { channels ->
                rows += HomeRow("fav-live", "Favourite Channels", channels.map { RowCard("c-${it.id}", it, CardShape.Channel) }, Kind.LIVE)
            }
            else -> (if (section == Kind.MOVIE) layout?.movie else layout?.series).orEmpty().forEach { category ->
                rows += HomeRow("cat-$section-${category.id}", category.name, emptyList(), section, category = category)
            }
        }
    }
    rows += HomeRow(CUSTOMIZE_ROW, "Customize Home Screen", emptyList(), null)
    rows
}

/**
 * The new Home (docs/plans/OpenIPTV.md): a rail down the left, a header for the focused card,
 * and rows of cards, on TVs only (the user's choice, 2026-12-13): phones and tablets keep the
 * classic Home. Settings' "Classic Home" takes a TV back to the tiles (`HomeScreen`).
 */
@Composable
internal fun NewHomeScreen(
    store: PlaylistStore,
    search: TitleSearch,
    focus: FocusMemory,
    playlistName: String,
    expires: String,
    status: String?,
    statusIsProblem: Boolean,
    ready: Boolean,
    onRetry: () -> Unit,
    onSection: (Kind) -> Unit,
    onCategory: (Category) -> Unit,
    onFound: (Kind) -> Unit,
    onOpen: (Item) -> Unit,
    /** A favourite channel plays full screen at once, its row the list channel keys step through (#109). */
    onPlayChannel: (Item, List<Item>) -> Unit,
    onResume: (ResumeRow) -> Unit,
    onSettings: () -> Unit,
    onPlaylists: () -> Unit,
    onCatchUp: () -> Unit,
    onFavourites: () -> Unit,
    onUpdate: () -> Unit,
) {
    val returned = resumeCount()
    // Coming back from a screen the rail opened lands on the rows, not on the rail (#108).
    remember { if (focus.last?.startsWith("rail-") == true) focus.last = null }
    var rows by remember { mutableStateOf<List<HomeRow>?>(null) }
    // Customize Home Screen, a page of its own over Home (#105), and how often it changed Home.
    var customizing by remember { mutableStateOf(false) }
    var changes by remember { mutableStateOf(0) }
    LaunchedEffect(ready, returned, changes) {
        if (ready) rows = homeRows(store)
    }
    // Category rows' cards, by row, as they arrive.
    val loaded = remember { mutableStateMapOf<String, List<RowCard>>() }
    fun cardsOf(row: HomeRow) = if (row.category == null) row.cards else loaded[row.key].orEmpty()
    var shown by remember { mutableStateOf<RowCard?>(null) }
    var resting by remember { mutableStateOf<RowCard?>(null) }
    // The first focus is placed, not chosen, so the header starts on its own titles.
    var chosen by remember { mutableStateOf(false) }
    // View All rests with no title, so the header goes back to its own titles rather than
    // describe one from another row.
    LaunchedEffect(resting) {
        delay(HEADER_REST_MS)
        shown = resting
    }
    // A title moved onto stays in the header for a while, then the header goes back to its own (#105).
    LaunchedEffect(shown) {
        if (shown != null) {
            delay(HEADER_HOLD_MS)
            resting = null
            shown = null
        }
    }
    // While no card is chosen, the header shows movies and series from the rows on Home, a few
    // seconds each: Continue Watching's and the categories'.
    val pool = (rows.orEmpty().flatMap { it.cards } + loaded.values.flatten()).filter { !it.item.blocked && it.item.kind != Kind.LIVE }
    var featured by remember { mutableStateOf<RowCard?>(null) }
    val rotating = shown == null && pool.isNotEmpty()
    LaunchedEffect(rotating) {
        while (rotating) {
            featured = pool.filter { it.key != featured?.key }.randomOrNull() ?: featured
            delay(HEADER_ROTATE_MS)
        }
    }
    var railHasFocus by remember { mutableStateOf(false) }
    // The first row with cards, once every row above it has loaded: a category fetched later than
    // the one under it would otherwise leave focus on the second row.
    val firstRow = rows?.let { all ->
        all.takeWhile { it.category == null || it.key in loaded }.firstOrNull { cardsOf(it).isNotEmpty() }
    }
    val firstCard = firstRow?.let { "${it.key}/${cardsOf(it).first().key}" }
    // The card the viewer was last on, so Right from the rail goes back to it.
    var lastCard by remember { mutableStateOf<String?>(null) }
    // Rows arrive after the screen does, and category rows after that, so focus is placed once
    // a card is there, or once it is clear none will be.
    val settled = rows != null && (firstCard != null || rows!!.all { it.category == null || it.key in loaded })
    if (settled) key("loaded") { RestoreFocus(focus, firstCard ?: "rail-home") }
    // Back from Customize Home Screen lands on its tile again.
    if (changes > 0 && !customizing) key("customized-$changes") { RestoreFocus(focus, "$CUSTOMIZE_ROW/view-all") }
    // Kept here rather than in the rows, so Home is where it was after Customize Home Screen.
    val rowsState = rememberLazyListState()
    // Back on Home asks to quit, wherever focus is (#110): Left opens the rail.

    if (customizing) {
        CustomizeHomePage(store, focus) {
            focus.last = "$CUSTOMIZE_ROW/view-all"
            customizing = false
            changes++
        }
        return
    }
    if (search.pageOpen) {
        SearchPage(store, search, focus, onFound = onFound, onOpen = onOpen) {
            search.pageOpen = false
            search.clear()
        }
        return
    }
    val resumable = rows?.any { it.key == "resume" } == true
    val headerCard = shown ?: featured.takeIf { rotating }
    Box(Modifier.fillMaxSize().background(Panel)) {
        // The header's backdrop, whole at 16:9 at the top right, running under the first row
        // rather than cut to the header's height (#105).
        Crossfade(targetState = headerCard, animationSpec = tween(600), label = "backdrop", modifier = Modifier.align(Alignment.TopEnd).fillMaxWidth(0.58f).aspectRatio(16f / 9f)) { card ->
            HeaderBackdrop(card, Modifier.fillMaxSize())
        }
        // The page, beside the closed rail. The open rail stands over it.
        Column(Modifier.fillMaxSize().padding(start = RailClosed)) {
            Crossfade(targetState = headerCard, animationSpec = tween(600), label = "header") { card ->
                Header(store, card, status, statusIsProblem, ready, onRetry, Modifier.fillMaxWidth().height(HeaderHeight))
            }
            Rows(
                rows,
                rowsState,
                focus,
                loaded,
                Modifier.fillMaxWidth().weight(1f),
                load = { row -> if (row.key !in loaded) loaded[row.key] = rowCards(store, row.category!!) },
                onFocused = { row, card ->
                    lastCard = "${row.key}/${card?.key ?: "view-all"}"
                    if (chosen) resting = card
                    chosen = true
                },
            ) { row, card ->
                when {
                    row.key == CUSTOMIZE_ROW -> {
                        focus.last = null
                        customizing = true
                    }
                    card == null && row.viewAllCatchUp -> onCatchUp()
                    card == null && row.category != null -> onCategory(row.category)
                    card == null -> row.viewAll?.let(onSection)
                    card.resume != null -> onResume(card.resume)
                    card.item.kind == Kind.LIVE -> onPlayChannel(card.item, cardsOf(row).map { it.item })
                    else -> onOpen(card.item)
                }
            }
        }
        if (railHasFocus) Box(Modifier.fillMaxSize().zIndex(1f).background(Color(0x99000000)))
        Rail(
            focus = focus,
            open = railHasFocus,
            place = RailPlace.Home,
            actions = RailActions(
                playlistName = playlistName,
                expires = expires,
                resumable = resumable,
                onSearch = { search.pageOpen = true },
                onHome = {},
                onSection = onSection,
                onCatchUp = onCatchUp,
                onFavourites = onFavourites,
                onPlaylists = onPlaylists,
                onSettings = onSettings,
                onUpdate = onUpdate,
            ),
            // A choice closes the rail onto the card the viewer was on (#108).
            onChosen = {
                val back = lastCard ?: firstCard
                if (back != null) focus.of(back).tryFocus()
            },
            modifier = Modifier.zIndex(2f).fillMaxHeight().onFocusChanged { railHasFocus = it.hasFocus }.focusProperties {
                // The open rail stands over the page, so Right finds nothing by position.
                onExit = {
                    if (requestedFocusDirection == FocusDirection.Right) {
                        val back = lastCard ?: firstCard
                        if (back == null || !focus.of(back).tryFocus()) cancelFocusChange()
                    }
                }
            },
        )
    }
}

/** Where the viewer is, marked in the rail (#108). */
internal enum class RailPlace(val key: String) {
    Home("rail-home"), Live("rail-live"), Movies("rail-movies"), Series("rail-series"),
    CatchUp("rail-catchup"), Favourites("rail-favourites"), Playlists("rail-playlists"), Settings("rail-settings"),
}

internal fun railPlaceOf(kind: Kind) = when (kind) {
    Kind.LIVE -> RailPlace.Live
    Kind.MOVIE -> RailPlace.Movies
    Kind.SERIES -> RailPlace.Series
}

/** What the rail's items do, from whichever screen shows it. */
internal class RailActions(
    val playlistName: String,
    val expires: String,
    val resumable: Boolean,
    val onSearch: () -> Unit,
    val onHome: () -> Unit,
    val onSection: (Kind) -> Unit,
    val onCatchUp: () -> Unit,
    val onFavourites: () -> Unit,
    val onPlaylists: () -> Unit,
    val onSettings: () -> Unit,
    val onUpdate: () -> Unit,
)

/**
 * A screen of the Modern Interface with the rail down its left (#108): the sections, Catch Up,
 * Favourites, Playlists, and Settings keep it, so the viewer moves between them without going
 * back to Home. The rail shows the open profile, so the screen's own top bar does not.
 * `current` is given to the rail's item for this screen, where the screen sends Left and Back.
 */
@Composable
internal fun WithRail(
    place: RailPlace,
    actions: RailActions,
    focus: FocusMemory,
    current: FocusRequester? = null,
    /** Where Right from the rail goes before anything on the page has had focus. */
    enterPage: (() -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    var railHasFocus by remember { mutableStateOf(false) }
    val page = remember { FocusRequester() }
    var pageVisited by remember { mutableStateOf(false) }
    val enter by rememberUpdatedState(enterPage)
    // Into the page: where the viewer was on it, else where the screen starts.
    fun toPage(): Boolean {
        val first = enter
        if (!pageVisited && first != null) {
            first()
            return true
        }
        return page.tryFocus()
    }
    // A choice in the rail closes it (#108): a new screen places its own focus, and if focus is
    // still in the rail a few frames on (the same screen, or one that placed none), it goes to the page.
    var chosen by remember { mutableStateOf(0) }
    LaunchedEffect(chosen) {
        if (chosen == 0) return@LaunchedEffect
        repeat(3) { withFrameNanos {} }
        if (railHasFocus) toPage()
    }
    Box(Modifier.fillMaxSize().background(Panel)) {
        Box(Modifier.fillMaxSize().padding(start = RailClosed).onFocusChanged { if (it.hasFocus) pageVisited = true }.focusRequester(page).focusRestorer().focusGroup()) {
            CompositionLocalProvider(LocalProfileBadge provides null) { content() }
        }
        if (railHasFocus) Box(Modifier.fillMaxSize().zIndex(1f).background(Color(0x99000000)))
        Rail(
            focus = focus,
            open = railHasFocus,
            place = place,
            actions = actions,
            current = current,
            onChosen = { chosen++ },
            modifier = Modifier.zIndex(2f).fillMaxHeight().onFocusChanged { railHasFocus = it.hasFocus }.focusProperties {
                // The open rail stands over the page, so Right goes back to where the viewer was on it.
                onExit = {
                    if (requestedFocusDirection == FocusDirection.Right) {
                        if (!pageVisited && enter != null) {
                            cancelFocusChange()
                            toPage()
                        } else if (!page.tryFocus()) {
                            cancelFocusChange()
                        }
                    }
                }
            },
        )
    }
}

/** The rail's items. Home is the page itself, so it only marks where the viewer is. */
@Composable
private fun Rail(
    focus: FocusMemory,
    open: Boolean,
    place: RailPlace,
    actions: RailActions,
    modifier: Modifier,
    current: FocusRequester? = null,
    /** After any choice, so the rail closes onto the page. */
    onChosen: () -> Unit,
) {
    val width by animateDpAsState(if (open) RailOpen else RailClosed, tween(160), label = "rail")
    val here = focus.of(place.key)
    // The item for this screen marks where the viewer is, and choosing it only closes the rail.
    fun item(at: RailPlace, action: () -> Unit): () -> Unit = if (at == place) onChosen else ({
        action()
        onChosen()
    })
    fun Modifier.current(at: RailPlace) = if (at == place && current != null) focusRequester(current) else this
    // A TV at 1080p is often only 540 dp tall, so the items are compact, the playlist's lines
    // short, and the middle scrolls rather than push Settings off the screen.
    Column(
        modifier = modifier
            .width(width)
            .background(Brush.horizontalGradient(listOf(Color(0xFF070C16), if (open) Color(0xFF0E1628) else Color(0xFF0B1220))))
            .padding(horizontal = 14.dp, vertical = 12.dp)
            .focusGroup()
            .focusRestorer(here),
    ) {
        LocalProfileBadge.current?.let { badge ->
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.height(48.dp)) {
                ProfileButton(badge, Modifier.offset(x = 4.dp))
                if (open) Text(badge.profile.name, color = TextColor, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 14.dp))
            }
            Spacer(Modifier.height(8.dp))
        }
        Column(
            verticalArrangement = Arrangement.spacedBy(4.dp),
            modifier = Modifier.weight(1f).verticalScroll(rememberScrollState()),
        ) {
            RailItem("Search", open, focus, "rail-search", icon = { SearchGlyph(it, RailIconSize / 0.86f) }) {
                actions.onSearch()
                onChosen()
            }
            RailItem("Home", open, focus, RailPlace.Home.key, place == RailPlace.Home, icon = { HomeGlyph(it, RailIconSize / 0.87f) }, modifier = Modifier.current(RailPlace.Home), onClick = item(RailPlace.Home, actions.onHome))
            RailItem("LiveTV", open, focus, RailPlace.Live.key, place == RailPlace.Live, icon = { RailAsset("LiveTV", it) }, modifier = Modifier.current(RailPlace.Live), onClick = item(RailPlace.Live) { actions.onSection(Kind.LIVE) })
            RailItem("Movies", open, focus, RailPlace.Movies.key, place == RailPlace.Movies, icon = { RailAsset("Movies", it) }, modifier = Modifier.current(RailPlace.Movies), onClick = item(RailPlace.Movies) { actions.onSection(Kind.MOVIE) })
            RailItem("Series", open, focus, RailPlace.Series.key, place == RailPlace.Series, icon = { RailAsset("Series", it) }, modifier = Modifier.current(RailPlace.Series), onClick = item(RailPlace.Series) { actions.onSection(Kind.SERIES) })
            RailItem("Catch Up", open, focus, RailPlace.CatchUp.key, place == RailPlace.CatchUp, star = actions.resumable, icon = { RailAsset("Catchup", it) }, modifier = Modifier.current(RailPlace.CatchUp), onClick = item(RailPlace.CatchUp, actions.onCatchUp))
            RailItem("Favourites", open, focus, RailPlace.Favourites.key, place == RailPlace.Favourites, icon = { RailAsset("Favorites", it) }, modifier = Modifier.current(RailPlace.Favourites), onClick = item(RailPlace.Favourites, actions.onFavourites))
            RailItem("Playlists", open, focus, RailPlace.Playlists.key, place == RailPlace.Playlists, icon = { RailAsset("Playlist", it) }, modifier = Modifier.current(RailPlace.Playlists), onClick = item(RailPlace.Playlists, actions.onPlaylists))
        }
        if (open) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp), modifier = Modifier.padding(start = 6.dp, top = 6.dp, bottom = 4.dp)) {
                Text(
                    if (actions.expires.isBlank()) actions.playlistName else "${actions.playlistName} · ${tf("Expires: {date}", "date" to actions.expires)}",
                    color = Teal, fontFamily = HeavyFont, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                val offer = Updates.offer
                if (offer != null) {
                    ActionButton(tf("Update to {version}", "version" to offer.version), Tone.Primary, Modifier.remembered(focus, "rail-update")) {
                        actions.onUpdate()
                        onChosen()
                    }
                } else {
                    Text(remember { versionLabel() }, color = Muted, fontFamily = HeavyFont, fontSize = 12.sp, maxLines = 1)
                }
            }
        }
        RailItem("Settings", open, focus, RailPlace.Settings.key, place == RailPlace.Settings, star = Updates.offer != null && !open, icon = { GearGlyph(it, RailIconSize) }, modifier = Modifier.current(RailPlace.Settings), onClick = item(RailPlace.Settings, actions.onSettings))
    }
}

@Composable
private fun RailItem(
    label: String,
    open: Boolean,
    focus: FocusMemory,
    key: String,
    selected: Boolean = false,
    star: Boolean = false,
    icon: @Composable (Color) -> Unit,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    FocusCard(
        onClick = onClick,
        modifier = modifier.fillMaxWidth().height(42.dp).remembered(focus, key).onFocusChanged { focused = it.hasFocus },
        shape = RoundedCornerShape(12.dp),
        container = if (selected) SurfaceRaised else Color.Transparent,
        focused = SurfaceColor,
        edge = Color.Transparent,
        focusScale = 1f,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(start = 9.dp)) {
            Box(Modifier.size(30.dp), contentAlignment = Alignment.Center) {
                // Teal on the item the viewer is on, and on the screen they are in (#104).
                icon(if (selected || focused) Teal else Muted)
            }
            if (open) {
                Text(label, color = if (selected || focused) Color.White else Muted, fontSize = 16.sp, maxLines = 1, modifier = Modifier.padding(start = 12.dp))
            }
        }
        // Something waits there: a title to carry on in Catch Up, or a newer build in Settings.
        if (star) Box(Modifier.align(Alignment.TopStart).padding(start = 30.dp, top = 5.dp).size(8.dp).background(HubYellow, CircleShape))
    }
}

/** How wide or tall every rail icon's drawing is, whatever its frame (#104). */
private val RailIconSize = 24.dp

/**
 * How much of each icon's frame its drawing fills, the larger of its width and height, measured
 * with the SVG's getBBox. The frames in assets/home_icons hold anything from 64% to all of it,
 * so drawn at one frame size they looked of different sizes.
 */
private val RailIconFill = mapOf(
    "LiveTV" to 0.644f,
    "Movies" to 0.709f,
    "Series" to 0.659f,
    "Catchup" to 1f,
    "Favorites" to 0.833f,
    "Playlist" to 0.813f,
)

/** An icon from assets/home_icons whose drawing is `RailIconSize` across. Its frame may spill
 * past the 30 dp slot, which is only empty space; the SVG is drawn at that size, so it stays sharp. */
@Composable
private fun RailAsset(name: String, tint: Color) {
    val frame = RailIconSize / (RailIconFill[name] ?: 1f)
    AssetIcon(name, frame, tint, Modifier.requiredSize(frame))
}

/** Titles per section on the search page; View All opens the section with the rest. */
private const val SEARCH_TITLES = 30

/**
 * Search, a page of its own: the box with voice and keyboard beside it, and what matches under
 * each section's heading as small posters. Asks only once the viewer has finished typing or speaking.
 */
@Composable
private fun SearchPage(store: PlaylistStore, search: TitleSearch, focus: FocusMemory, onFound: (Kind) -> Unit, onOpen: (Item) -> Unit, onClose: () -> Unit) {
    var problem by remember { mutableStateOf<String?>(null) }
    var note by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableStateOf(0) }
    var typing by remember { mutableStateOf(0) }
    BackHandler(onBack = onClose)
    val speech = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val said = result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()
        if (!said.isNullOrBlank()) {
            search.draft = said
            search.apply()
        }
    }
    val listenPrompt = tr("Say what to search for")
    val listen = {
        note = null
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PROMPT, listenPrompt)
        try {
            speech.launch(intent)
        } catch (_: ActivityNotFoundException) {
            note = "Voice search is not available on this device."
        }
    }
    LaunchedEffect(search.query, attempt) {
        problem = null
        val query = search.query
        if (query.isEmpty() || (search.titlesFor == query && attempt == 0)) return@LaunchedEffect
        search.titles = null
        try {
            search.titles = withContext(Dispatchers.IO) {
                val sections = store.searchSections(query).filter { it.count > 0u }.map { it.kind }
                listOf(Kind.LIVE, Kind.MOVIE, Kind.SERIES).filter { it in sections }.map { kind ->
                    kind to store.searchTitles(kind, query, null).take(SEARCH_TITLES)
                }.filter { it.second.isNotEmpty() }
            }
            search.titlesFor = query
        } catch (error: PlaylistException) {
            problem = tf("Could not search: {message}", "message" to error.message)
        }
    }
    val boxKey = "search-box"
    RestoreFocus(focus, boxKey)
    Column(Modifier.fillMaxSize().background(Panel).padding(start = 48.dp, top = 32.dp, end = 48.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            RoundButton("Voice search", Modifier.remembered(focus, "search-voice"), onClick = listen) { MicGlyph(it) }
            RoundButton("Keyboard", Modifier.remembered(focus, "search-keys"), onClick = { typing += 1 }) { KeyboardGlyph(it) }
            SearchField("Search", search.draft, { search.draft = it }, Modifier.width(560.dp).remembered(focus, boxKey), onDone = search::apply, editRequest = typing)
        }
        note?.let { Note(it, Muted, Modifier.padding(top = 10.dp)) }
        val titles = search.titles
        when {
            search.query.isEmpty() -> Note("Search LiveTV, Movies, and Series. Type, or press the microphone and speak.", Muted, Modifier.padding(top = 24.dp))
            problem != null -> Column(Modifier.padding(top = 24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Note(problem!!, Problem)
                ActionButton("Try again", modifier = Modifier.remembered(focus, "search-retry"), onClick = { attempt += 1 })
            }
            titles == null -> Note("Searching. The first search of a large playlist takes a little while.", Muted, Modifier.padding(top = 24.dp))
            titles.isEmpty() -> Note(tf("Nothing matches \"{query}\".", "query" to search.query), Muted, Modifier.padding(top = 24.dp))
            else -> LazyColumn(contentPadding = PaddingValues(top = 16.dp, bottom = 120.dp), modifier = Modifier.fillMaxSize()) {
                items(titles, key = { it.first.name }) { (kind, found) ->
                    FoundRow(kind, found, focus, onOpen = { item -> if (kind == Kind.LIVE) onFound(Kind.LIVE) else onOpen(item) }, onAll = { onFound(kind) })
                }
            }
        }
    }
}

/** One section's matches: its heading, then small posters (or logos), then View All. */
@Composable
private fun FoundRow(kind: Kind, found: List<Item>, focus: FocusMemory, onOpen: (Item) -> Unit, onAll: () -> Unit) {
    val heading = when (kind) {
        Kind.LIVE -> "LiveTV"
        Kind.MOVIE -> "Movies"
        Kind.SERIES -> "Series"
    }
    val shape = if (kind == Kind.LIVE) CardShape.SmallChannel else CardShape.SmallPoster
    Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
        Text(heading, color = Color.White, fontSize = 18.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(bottom = 2.dp))
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            contentPadding = PaddingValues(vertical = 8.dp, horizontal = 4.dp),
            modifier = Modifier.fillMaxWidth().focusRestorer(),
        ) {
            items(found, key = { it.id }) { item ->
                MediaCard(RowCard("f-${item.id}", item, shape), Modifier.remembered(focus, "found/$kind/${item.id}")) { onOpen(item) }
            }
            item(key = "view-all") { ViewAllCard(shape, Modifier.remembered(focus, "found/$kind/all"), onAll) }
        }
    }
}

/** A round icon button with its name for screen readers, as the details page's buttons. */
@Composable
private fun RoundButton(label: String, modifier: Modifier, onClick: () -> Unit, icon: @Composable (Color) -> Unit) {
    var focused by remember { mutableStateOf(false) }
    FocusCard(
        onClick = onClick,
        modifier = modifier.size(52.dp).onFocusChanged { focused = it.hasFocus }.semantics { contentDescription = label },
        shape = CircleShape,
        container = SurfaceRaised,
        focused = Teal,
        focusScale = 1.06f,
    ) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { icon(Color.White) }
    }
}

/** The top of Home: what the focused card is, over its art. */
@Composable
private fun Header(
    store: PlaylistStore,
    card: RowCard?,
    status: String?,
    statusIsProblem: Boolean,
    ready: Boolean,
    onRetry: () -> Unit,
    modifier: Modifier,
) {
    val app = LocalContext.current.openIptvApp()
    val item = card?.item?.takeIf { !it.blocked }
    // Asks TMDB once the focus has rested, if the viewer has a key. Never the panel.
    LaunchedEffect(item?.id) {
        if (item != null && item.kind != Kind.LIVE) {
            withContext(Dispatchers.IO) { store.requestArtwork(item.id, item.title, item.kind, false, item.tmdb) }
        }
    }
    var guide by remember { mutableStateOf<List<Programme>>(emptyList()) }
    LaunchedEffect(item?.id) {
        guide = emptyList()
        if (item != null && item.kind == Kind.LIVE) {
            guide = withContext(Dispatchers.IO) { runCatching { store.programmes(item) }.getOrDefault(emptyList()) }
        }
    }
    val art = item?.let { app.artwork[it.id] }
    Box(modifier) {
        if (item?.kind == Kind.LIVE) ChannelArt(item, Modifier.align(Alignment.TopEnd).padding(end = 48.dp, top = 76.dp))
        Column(Modifier.fillMaxWidth(0.56f).fillMaxHeight().padding(start = 36.dp, top = 36.dp, end = 12.dp)) {
            when {
                status != null && (statusIsProblem || item == null) -> {
                    Text(status, color = if (statusIsProblem) Problem else Muted, fontSize = 16.sp, maxLines = 3, lineHeight = WrappedLines)
                    if (statusIsProblem) {
                        Spacer(Modifier.height(10.dp))
                        ActionButton("Try again", onClick = onRetry)
                    }
                }
                card == null -> AssetIcon("OpenIPTV_logo", 72.dp, width = 170.dp)
                card.item.blocked -> {
                    Title(card.item.title)
                    Facts(listOf(tr("Locked")))
                }
                card.item.kind == Kind.LIVE -> {
                    Title(card.item.title)
                    val now = System.currentTimeMillis() / 1000
                    val onNow = guide.firstOrNull { it.start <= now && now < it.stop }
                    val next = guide.firstOrNull { it.start >= (onNow?.stop ?: now) }
                    Facts(listOfNotNull(card.item.group.takeIf { it.isNotBlank() }))
                    onNow?.let { Programme("Now", it) }
                    next?.let { Programme("Next", it) }
                    onNow?.description?.takeIf { it.isNotBlank() }?.let { Plot(it) }
                }
                else -> {
                    Title(card.item.title)
                    val facts = mutableListOf<String>()
                    if (card.item.rating > 0u) facts += "★ %.1f".format(card.item.rating.toInt() / 10f)
                    if (card.item.added > 0u) facts += tf("Added {date}", "date" to shortDate(card.item.added.toLong()))
                    facts += card.item.genres.take(3)
                    card.resume?.let { facts += tf("{remaining} left", "remaining" to it.remaining) }
                    Facts(facts)
                    art?.overview?.takeIf { it.isNotBlank() }?.let { Plot(it) }
                }
            }
        }
        Clock(store, Modifier.align(Alignment.TopEnd).padding(top = 18.dp, end = 28.dp))
    }
}

@Composable
private fun Title(text: String) {
    Text(text, color = Color.White, fontFamily = HeavyFont, fontSize = 30.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = WrappedLines)
}

@Composable
private fun Facts(facts: List<String>) {
    if (facts.isEmpty()) return
    Text(facts.joinToString("   ·   "), color = Muted, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 6.dp))
}

@Composable
private fun Plot(text: String) {
    Text(text, color = TextColor, fontSize = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = WrappedLines, modifier = Modifier.padding(top = 10.dp))
}

@Composable
private fun Programme(label: String, programme: Programme) {
    val time = java.text.SimpleDateFormat("h:mm", java.util.Locale.getDefault())
    Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(tr(label), color = Teal, fontFamily = HeavyFont, fontSize = 14.sp, modifier = Modifier.width(40.dp))
        Text(
            "${time.format(java.util.Date(programme.start * 1000))}–${time.format(java.util.Date(programme.stop * 1000))}   ${programme.title}",
            color = TextColor,
            fontSize = 14.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** The header's title's backdrop, behind the header and the first row. Channels have none: their logo sits in the header. */
@Composable
private fun HeaderBackdrop(card: RowCard?, modifier: Modifier) {
    val item = card?.item?.takeIf { !it.blocked && it.kind != Kind.LIVE } ?: return
    val art = LocalContext.current.openIptvApp().artwork[item.id]
    Backdrop(art?.backdrop ?: art?.poster ?: item.poster, blurred = art?.backdrop == null, modifier)
}

/** A title's backdrop, faded into the page from the left and the bottom. A poster standing in is blurred. */
@Composable
private fun Backdrop(image: String?, blurred: Boolean, modifier: Modifier) {
    if (image.isNullOrBlank()) return
    Box(modifier) {
        val blur = if (blurred && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) Modifier.blur(28.dp) else Modifier
        AsyncImage(
            model = image,
            contentDescription = null,
            contentScale = ContentScale.Crop,
            alpha = if (blurred) 0.45f else 0.85f,
            modifier = Modifier.fillMaxSize().then(blur),
        )
        Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(0f to Panel, 0.45f to Panel.copy(alpha = 0.55f), 1f to Color.Transparent)))
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.55f to Color.Transparent, 1f to Panel)))
    }
}

/** A channel's logo, large, on the teal that logos sit on everywhere. */
@Composable
private fun ChannelArt(item: Item, modifier: Modifier) {
    Box(modifier.size(200.dp, 112.dp).clip(RoundedCornerShape(14.dp)).background(LogoBackdrop), contentAlignment = Alignment.Center) {
        PosterArt(Kind.LIVE, item.poster, Modifier.fillMaxSize().padding(18.dp).background(Color.Transparent), iconSize = 64.dp)
    }
}

@Composable
private fun Clock(store: PlaylistStore, modifier: Modifier) {
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(60_000L - now % 60_000L)
            now = System.currentTimeMillis()
        }
    }
    val preferences = remember(now) { store.preferences() }
    val clock = java.text.SimpleDateFormat(if (preferences.time24h) "HH:mm" else "h:mm a", java.util.Locale.getDefault()).format(java.util.Date(now))
    val date = java.util.Calendar.getInstance().apply { timeInMillis = now }.let { day ->
        formatDate(preferences.dateStyle, day.get(java.util.Calendar.YEAR), (day.get(java.util.Calendar.MONTH) + 1).toUInt(), day.get(java.util.Calendar.DAY_OF_MONTH).toUInt())
    }
    // A shadow keeps them readable over a bright backdrop.
    val shadow = LocalTextStyle.current.copy(shadow = androidx.compose.ui.graphics.Shadow(Color.Black, blurRadius = 8f))
    Column(horizontalAlignment = Alignment.End, modifier = modifier) {
        Text(clock, fontFamily = HeavyFont, fontSize = 20.sp, color = Color.White, maxLines = 1, style = shadow)
        Text(date, fontFamily = HeavyFont, fontSize = 13.sp, color = Teal, maxLines = 1, style = shadow)
    }
}

private fun shortDate(seconds: Long): String =
    java.text.SimpleDateFormat("MMM yyyy", java.util.Locale.getDefault()).format(java.util.Date(seconds * 1000))

/** The rows under the header. The row with focus scrolls up to sit right under it. */
@Composable
private fun Rows(
    rows: List<HomeRow>?,
    list: androidx.compose.foundation.lazy.LazyListState,
    focus: FocusMemory,
    loaded: Map<String, List<RowCard>>,
    modifier: Modifier,
    load: suspend (HomeRow) -> Unit,
    onFocused: (HomeRow, RowCard?) -> Unit,
    onOpen: (HomeRow, RowCard?) -> Unit,
) {
    val scope = rememberCoroutineScope()
    if (rows == null) return
    if (rows.isEmpty()) {
        Text(
            "Favourite channels and the playlist's categories show here.",
            color = Muted,
            fontSize = 15.sp,
            modifier = modifier.padding(start = 36.dp, top = 12.dp),
        )
        return
    }
    LazyColumn(state = list, contentPadding = PaddingValues(bottom = 200.dp), modifier = modifier) {
        itemsIndexed(rows, key = { _, row -> row.key }) { index, row ->
            if (row.category != null) LaunchedEffect(row.key) { load(row) }
            val cards = if (row.category == null) row.cards else loaded[row.key]
            when {
                row.key == CUSTOMIZE_ROW -> CustomizeTile(Modifier.remembered(focus, "$CUSTOMIZE_ROW/view-all").onFocusChanged {
                    if (it.hasFocus) {
                        onFocused(row, null)
                        scope.launch { withFrameNanos {}; list.animateScrollToItem(index) }
                    }
                }) { onOpen(row, null) }
                // A category with nothing in it, or that failed to load, is left out.
                cards != null && cards.isEmpty() -> {}
                cards == null -> LoadingRow(row.title)
                else -> CardRow(row, cards, focus, onFocused = { card ->
                    onFocused(row, card)
                    // After a frame, so the row's own bring-into-view does not cut the scroll short.
                    scope.launch { withFrameNanos {}; list.animateScrollToItem(index) }
                }, onOpen = onOpen)
            }
        }
    }
}

/** A category row whose titles are on their way: its name over empty cards. */
@Composable
private fun LoadingRow(title: String) {
    val (width, height) = CardShape.Poster.size()
    Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
        Text(title, color = Color.White, fontSize = 18.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 36.dp, bottom = 2.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), modifier = Modifier.padding(horizontal = 36.dp, vertical = 10.dp)) {
            repeat(8) { Box(Modifier.size(width, height).background(SurfaceRaised, RoundedCornerShape(10.dp))) }
        }
    }
}

@Composable
private fun CardRow(row: HomeRow, cards: List<RowCard>, focus: FocusMemory, onFocused: (RowCard?) -> Unit, onOpen: (HomeRow, RowCard?) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
        Text(row.title, color = Color.White, fontSize = 18.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 36.dp, bottom = 2.dp))
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            contentPadding = PaddingValues(horizontal = 36.dp, vertical = 10.dp),
            // No fallback: a fallback would also take a request for a card, as the one coming back.
            modifier = Modifier.fillMaxWidth().focusRestorer(),
        ) {
            items(cards, key = { card -> card.key }) { card ->
                val modifier = Modifier.remembered(focus, "${row.key}/${card.key}").onFocusChanged { if (it.hasFocus) onFocused(card) }
                MediaCard(card, modifier) { onOpen(row, card) }
            }
            item(key = "view-all") {
                ViewAllCard(cards.firstOrNull()?.shape ?: CardShape.Poster, Modifier.remembered(focus, "${row.key}/view-all").onFocusChanged { if (it.hasFocus) onFocused(null) }) { onOpen(row, null) }
            }
        }
    }
}

private val CardShape.isChannel get() = this == CardShape.Channel || this == CardShape.SmallChannel

private fun CardShape.size(): Pair<Dp, Dp> = when (this) {
    CardShape.Poster -> 100.dp to 150.dp
    CardShape.Wide -> 224.dp to 126.dp
    CardShape.Channel -> 160.dp to 90.dp
    CardShape.SmallPoster -> 80.dp to 120.dp
    CardShape.SmallChannel -> 128.dp to 72.dp
}

/** A card with its state: Continue Watching's bar, and the padlock. Its name sits under it. */
@Composable
private fun MediaCard(card: RowCard, modifier: Modifier, onClick: () -> Unit) {
    val app = LocalContext.current.openIptvApp()
    val item = card.item
    val (width, height) = card.shape.size()
    LaunchedEffect(item.id) {
        if (!item.blocked && item.kind != Kind.LIVE) {
            withContext(Dispatchers.IO) { app.store.requestArtwork(item.id, item.title, item.kind, false, item.tmdb) }
        }
    }
    val art = if (item.blocked) null else app.artwork[item.id]
    val image = when {
        item.blocked -> null
        card.shape == CardShape.Wide -> art?.backdrop ?: art?.poster ?: item.poster
        else -> art?.poster ?: item.poster
    }
    Column(Modifier.width(width)) {
        FocusCard(
            onClick = onClick,
            modifier = modifier.size(width, height),
            shape = RoundedCornerShape(10.dp),
            container = if (card.shape.isChannel) LogoBackdrop else SurfaceRaised,
            edge = Color.Transparent,
            focusScale = 1.08f,
        ) {
            when (card.shape) {
                CardShape.Channel, CardShape.SmallChannel -> PosterArt(Kind.LIVE, image, Modifier.fillMaxSize().background(LogoBackdrop).padding(12.dp), iconSize = 40.dp)
                CardShape.Wide -> WideArt(item.kind, image)
                CardShape.Poster, CardShape.SmallPoster -> PosterArt(item.kind, image, Modifier.fillMaxSize())
            }
            if (item.locked) PosterLockMark(Modifier.align(Alignment.TopEnd).padding(6.dp))
            card.progress?.let { ProgressLine(it, Modifier.align(Alignment.BottomCenter)) }
        }
        Text(
            item.title,
            color = TextColor,
            fontSize = 13.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 8.dp, start = 2.dp, end = 2.dp),
        )
        card.resume?.let {
            Text(tf("{remaining} left", "remaining" to it.remaining), color = Muted, fontSize = 11.sp, maxLines = 1, modifier = Modifier.padding(start = 2.dp))
        }
    }
}

/** A wide card's art: a backdrop fills it; a poster sits whole on its own blurred self. */
@Composable
private fun BoxScope.WideArt(kind: Kind, image: String?) {
    if (image.isNullOrBlank()) {
        PosterArt(kind, null, Modifier.fillMaxSize(), iconSize = 48.dp)
        return
    }
    val blur = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) Modifier.blur(16.dp) else Modifier
    AsyncImage(model = image, contentDescription = null, contentScale = ContentScale.Crop, alpha = 0.5f, modifier = Modifier.fillMaxSize().then(blur))
    AsyncImage(model = image, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
}

/** How far along, as a thin teal line across the card's foot. */
@Composable
private fun ProgressLine(done: Float, modifier: Modifier) {
    Box(modifier.fillMaxWidth().height(4.dp).background(Color(0x99000000))) {
        Box(Modifier.fillMaxWidth(done).fillMaxHeight().background(Teal))
    }
}

@Composable
private fun ViewAllCard(shape: CardShape, modifier: Modifier, onClick: () -> Unit) {
    val (width, height) = shape.size()
    Column(Modifier.width(width)) {
        FocusCard(onClick = onClick, modifier = modifier.size(width, height), shape = RoundedCornerShape(10.dp), container = SurfaceRaised, edge = CardEdge, focusScale = 1.08f) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.align(Alignment.Center)) {
                Text("›", color = Color.White, fontSize = 34.sp)
                Text("View All", color = Color.White, fontSize = 14.sp)
            }
        }
    }
}

/** The last row: one tile that opens Customize Home Screen (#105). */
@Composable
private fun CustomizeTile(modifier: Modifier, onClick: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(top = 6.dp)) {
        Box(Modifier.padding(horizontal = 36.dp, vertical = 10.dp)) {
            FocusCard(onClick = onClick, modifier = modifier.size(224.dp, 72.dp), shape = RoundedCornerShape(10.dp), container = SurfaceRaised, edge = CardEdge, focusScale = 1.05f) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.Center).padding(horizontal = 16.dp)) {
                    GearGlyph(Teal, 22.dp)
                    Spacer(Modifier.width(12.dp))
                    Text("Customize Home Screen", color = Color.White, fontSize = 15.sp, maxLines = 2, lineHeight = WrappedLines)
                }
            }
        }
    }
}

/**
 * Customize Home Screen (#105): the order of Home's LiveTV, Movies, and Series rows, and which
 * three categories of Movies and of Series it shows, in what order. Each change is saved at once,
 * for the open playlist; a Sync Hub playlist's goes with the open profile.
 */
@Composable
private fun CustomizeHomePage(store: PlaylistStore, focus: FocusMemory, onClose: () -> Unit) {
    BackHandler(onBack = onClose)
    var layout by remember { mutableStateOf<HomeLayout?>(null) }
    var all by remember { mutableStateOf<Map<Kind, List<Category>>>(emptyMap()) }
    var version by remember { mutableStateOf(0) }
    // Where focus goes once the page has drawn the change: the button pressed, on the item it moved.
    var want by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(version) {
        val (fresh, categories) = withContext(Dispatchers.IO) {
            store.homeLayout() to (all.ifEmpty { listOf(Kind.MOVIE, Kind.SERIES).associateWith { runCatching { store.categories(it, false) }.getOrDefault(emptyList()) } })
        }
        layout = fresh
        all = categories
    }
    LaunchedEffect(layout) {
        val key = want ?: return@LaunchedEffect
        withFrameNanos {}
        withFrameNanos {}
        // A button that went with the change, as Pick at Random's, leaves focus on Done.
        if (!focus.of(key).tryFocus()) focus.of("cust-done").tryFocus()
        want = null
    }
    val shown = layout ?: return Box(Modifier.fillMaxSize().background(Panel))
    // The page opens on the first row's Down.
    key("customize-opened") { RestoreFocus(focus, "cust-sec-0-down") }
    val names = { kind: Kind -> (if (kind == Kind.MOVIE) shown.movie else shown.series).map { it.name } }
    val chosen = { kind: Kind -> (if (kind == Kind.MOVIE) shown.movieChosen else shown.seriesChosen).isNotEmpty() }
    fun save(sections: List<Kind> = shown.sections, movie: List<String> = shown.movieChosen, series: List<String> = shown.seriesChosen, then: String?) {
        store.setHomeChoice(sections, movie, series)
        want = then
        version++
    }
    // Changing a section's categories starts from those Home shows now, picked or chosen.
    fun saveCategories(kind: Kind, list: List<String>, then: String?) =
        if (kind == Kind.MOVIE) save(movie = list, series = if (chosen(Kind.SERIES)) shown.seriesChosen else emptyList(), then = then)
        else save(series = list, movie = if (chosen(Kind.MOVIE)) shown.movieChosen else emptyList(), then = then)

    Column(Modifier.fillMaxSize().background(Panel).padding(start = 48.dp, end = 48.dp, top = 28.dp, bottom = 20.dp)) {
        Text("Customize Home Screen", color = Color.White, fontFamily = HeavyFont, fontSize = 26.sp)
        Text("Home shows these rows, in this order, under Continue Watching.", color = Muted, fontSize = 14.sp, modifier = Modifier.padding(top = 4.dp, bottom = 18.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(32.dp), modifier = Modifier.fillMaxWidth().weight(1f)) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                ColumnHeading("Row Order")
                shown.sections.forEachIndexed { index, kind ->
                    val label = when (kind) { Kind.LIVE -> "LiveTV"; Kind.MOVIE -> "Movies"; else -> "Series" }
                    OrderLine(
                        label,
                        focus,
                        "cust-sec-$index",
                        up = (index > 0).takeIf { it }?.let { { save(sections = shown.sections.toMutableList().apply { add(index - 1, removeAt(index)) }, then = "cust-sec-${index - 1}-up") } },
                        down = (index < shown.sections.size - 1).takeIf { it }?.let { { save(sections = shown.sections.toMutableList().apply { add(index + 1, removeAt(index)) }, then = "cust-sec-${index + 1}-down") } },
                    )
                }
            }
            for (kind in listOf(Kind.MOVIE, Kind.SERIES)) {
                val list = names(kind)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    ColumnHeading(if (kind == Kind.MOVIE) "Movies on Home" else "Series on Home")
                    if (!chosen(kind)) Text("Picked at random from the first ten categories.", color = Muted, fontSize = 13.sp, lineHeight = WrappedLines)
                    list.forEachIndexed { index, name ->
                        val key = "cust-$kind-$name"
                        OrderLine(
                            name,
                            focus,
                            key,
                            up = (index > 0).takeIf { it }?.let { { saveCategories(kind, list.toMutableList().apply { add(index - 1, removeAt(index)) }, "$key-up") } },
                            down = (index < list.size - 1).takeIf { it }?.let { { saveCategories(kind, list.toMutableList().apply { add(index + 1, removeAt(index)) }, "$key-down") } },
                            remove = { saveCategories(kind, list - name, if (list.size > 1) "cust-$kind-${list.getOrElse(index + 1) { list[index - 1] }}-remove" else "cust-$kind-add") },
                        )
                    }
                    if (list.size < 3) {
                        // The column's width, so Down from any of its buttons reaches it.
                        AddCategory(all[kind].orEmpty().filter { it.name !in list }, Modifier.fillMaxWidth().remembered(focus, "cust-$kind-add")) { picked ->
                            saveCategories(kind, list + picked.name, if (list.size + 1 < 3) "cust-$kind-add" else "cust-$kind-${picked.name}-remove")
                        }
                    }
                    if (chosen(kind)) {
                        ActionButton("Pick at Random", modifier = Modifier.fillMaxWidth().remembered(focus, "cust-$kind-random")) {
                            saveCategories(kind, emptyList(), "cust-$kind-random-done")
                        }
                    }
                }
            }
        }
        ActionButton("Done", Tone.Primary, Modifier.align(Alignment.CenterHorizontally).remembered(focus, "cust-done"), onClose)
    }
}

@Composable
private fun ColumnHeading(text: String) {
    Text(text, color = Teal, fontFamily = HeavyFont, fontSize = 16.sp, modifier = Modifier.padding(bottom = 2.dp))
}

/** One line of Customize Home Screen: its name, then Up, Down, and Remove where they apply. */
@Composable
private fun OrderLine(label: String, focus: FocusMemory, key: String, up: (() -> Unit)?, down: (() -> Unit)?, remove: (() -> Unit)? = null) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f).height(40.dp).background(SurfaceRaised, RoundedCornerShape(8.dp)), contentAlignment = Alignment.CenterStart) {
            Text(label, color = Color.White, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 12.dp))
        }
        SmallSquare("▲", up, Modifier.remembered(focus, "$key-up"))
        SmallSquare("▼", down, Modifier.remembered(focus, "$key-down"))
        if (remove != null) SmallSquare("✕", remove, Modifier.remembered(focus, "$key-remove"))
    }
}

/** A square button, or the space for one when there is nothing to do. */
@Composable
private fun SmallSquare(text: String, onClick: (() -> Unit)?, modifier: Modifier) {
    if (onClick == null) {
        Spacer(Modifier.size(40.dp))
        return
    }
    FocusCard(onClick = onClick, modifier = modifier.size(40.dp), shape = RoundedCornerShape(8.dp), container = SurfaceRaised, focusScale = 1f) {
        Text(text, color = Color.White, fontSize = 15.sp, modifier = Modifier.align(Alignment.Center))
    }
}

/** "+ Add Category", opening the section's categories under it. */
@Composable
private fun AddCategory(categories: List<Category>, modifier: Modifier, onPick: (Category) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val first = remember { FocusRequester() }
    Box {
        ActionButton("+ Add Category", modifier = modifier) { if (categories.isNotEmpty()) open = true }
        if (open) {
            androidx.compose.ui.window.Popup(
                alignment = Alignment.TopStart,
                offset = androidx.compose.ui.unit.IntOffset(0, with(androidx.compose.ui.platform.LocalDensity.current) { 48.dp.roundToPx() }),
                onDismissRequest = { open = false },
                properties = androidx.compose.ui.window.PopupProperties(focusable = true),
            ) {
                LaunchedEffect(Unit) {
                    withFrameNanos {}
                    first.tryFocus()
                }
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    modifier = Modifier.width(260.dp).heightIn(max = 300.dp).background(Panel, RoundedCornerShape(8.dp)).border(1.dp, CardEdge, RoundedCornerShape(8.dp)).padding(4.dp),
                ) {
                    itemsIndexed(categories, key = { _, category -> category.id }) { index, category ->
                        FocusCard(
                            onClick = {
                                open = false
                                onPick(category)
                            },
                            modifier = Modifier.fillMaxWidth().height(40.dp).then(if (index == 0) Modifier.focusRequester(first) else Modifier),
                            shape = RoundedCornerShape(6.dp),
                            container = Panel,
                            focused = SurfaceRaised,
                            edge = Panel,
                            focusScale = 1f,
                        ) {
                            Text(category.name, fontSize = 15.sp, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                        }
                    }
                }
            }
        }
    }
}

// Icons the rail needs that assets/home_icons does not have, drawn plainly.

@Composable
private fun SearchGlyph(color: Color, side: Dp = 22.dp) = Canvas(Modifier.requiredSize(side)) {
    val unit = size.width / 22f
    drawCircle(color, radius = 6.5f * unit, center = Offset(9.5f * unit, 9.5f * unit), style = Stroke(2.2f * unit))
    drawLine(color, Offset(14.4f * unit, 14.4f * unit), Offset(19.5f * unit, 19.5f * unit), strokeWidth = 2.6f * unit, cap = StrokeCap.Round)
}

@Composable
private fun HomeGlyph(color: Color, side: Dp = 22.dp) = Canvas(Modifier.requiredSize(side)) {
    val unit = size.width / 22f
    val roof = androidx.compose.ui.graphics.Path().apply {
        moveTo(2.5f * unit, 10.5f * unit)
        lineTo(11f * unit, 3f * unit)
        lineTo(19.5f * unit, 10.5f * unit)
    }
    drawPath(roof, color, style = Stroke(2.2f * unit, cap = StrokeCap.Round))
    val walls = androidx.compose.ui.graphics.Path().apply {
        moveTo(5f * unit, 9f * unit)
        lineTo(5f * unit, 19f * unit)
        lineTo(17f * unit, 19f * unit)
        lineTo(17f * unit, 9f * unit)
    }
    drawPath(walls, color, style = Stroke(2.2f * unit))
    drawRect(color, topLeft = Offset(9.3f * unit, 13f * unit), size = Size(3.4f * unit, 6f * unit))
}

@Composable
private fun GearGlyph(color: Color, side: Dp = 22.dp) = Canvas(Modifier.requiredSize(side)) {
    val unit = size.width / 22f
    val middle = Offset(11f * unit, 11f * unit)
    repeat(8) { tooth ->
        val angle = Math.toRadians(tooth * 45.0)
        val from = middle + Offset((6f * unit * kotlin.math.cos(angle)).toFloat(), (6f * unit * kotlin.math.sin(angle)).toFloat())
        val to = middle + Offset((9.4f * unit * kotlin.math.cos(angle)).toFloat(), (9.4f * unit * kotlin.math.sin(angle)).toFloat())
        drawLine(color, from, to, strokeWidth = 3.2f * unit, cap = StrokeCap.Round)
    }
    drawCircle(color, radius = 6.2f * unit, center = middle, style = Stroke(2.4f * unit))
    drawCircle(color, radius = 2.2f * unit, center = middle)
}

@Composable
private fun MicGlyph(color: Color) = Canvas(Modifier.size(24.dp)) {
    val unit = size.width / 24f
    drawRoundRect(color, topLeft = Offset(8.5f * unit, 2.5f * unit), size = Size(7f * unit, 12f * unit), cornerRadius = CornerRadius(3.5f * unit))
    drawArc(color, startAngle = 0f, sweepAngle = 180f, useCenter = false, topLeft = Offset(5f * unit, 5f * unit), size = Size(14f * unit, 13f * unit), style = Stroke(2f * unit, cap = StrokeCap.Round))
    drawLine(color, Offset(12f * unit, 18f * unit), Offset(12f * unit, 21.5f * unit), 2f * unit, StrokeCap.Round)
}

@Composable
private fun KeyboardGlyph(color: Color) = Canvas(Modifier.size(24.dp)) {
    val unit = size.width / 24f
    drawRoundRect(color, topLeft = Offset(2f * unit, 6f * unit), size = Size(20f * unit, 13f * unit), cornerRadius = CornerRadius(2.5f * unit), style = Stroke(1.8f * unit))
    for (row in 0..1) for (col in 0..4) {
        drawRect(color, topLeft = Offset((4.6f + col * 3.2f) * unit, (8.6f + row * 3f) * unit), size = Size(1.8f * unit, 1.6f * unit))
    }
    drawLine(color, Offset(7.5f * unit, 15.8f * unit), Offset(16.5f * unit, 15.8f * unit), 1.8f * unit, StrokeCap.Round)
}
