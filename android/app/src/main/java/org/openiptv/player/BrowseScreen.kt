package org.openiptv.player

import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.zIndex
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.Category
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.MoveStep
import uniffi.openiptv_mobile.PlaylistException
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.Programme
import uniffi.openiptv_mobile.TitleOrder
import uniffi.openiptv_mobile.orderTitles
import uniffi.openiptv_mobile.titleOrderLabel
import uniffi.openiptv_mobile.titleOrders

/** Moving through a list fetches only the row the viewer stops on. */
private const val SETTLE_MS = 200L
/** A list that needs no fetching still waits this long, so holding a key does not draw each one. */
private const val READY_SETTLE_MS = 80L
/** Stopped this long, the viewer may be about to move on, so the rows either side are fetched. */
private const val NEIGHBOUR_SETTLE_MS = 500L
internal const val PREVIEW_SETTLE_MS = 600L
/** A category's first channel waits this long, so going through categories opens no streams. */
internal const val CATEGORY_PREVIEW_MS = 2_500L
/** Resting this long on a series fetches its episodes, since a slow link took half a minute for one. */
private const val SERIES_AHEAD_MS = 700L
/** How long a section opened from Home waits for its first titles before leaving focus on the category. */
private const val ENTER_TITLES_WAIT_MS = 20_000L
/** A long channel name waits this long on focus before it starts to scroll. */
internal const val MARQUEE_DELAY_MS = 900
/** How many of a channel's programmes its info window lists, from the one on now. */
private const val INFO_PROGRAMMES = 8
private val GUIDE_TIME_WIDTH = 84.dp

internal const val RECENT_ID = "\u0000recent"
internal const val FAVOURITES_ID = "\u0000favourites"
/** Everything a search found in a section. A panel's whole list is not otherwise to hand. */
internal const val ALL_FOUND_ID = "\u0000all"

internal fun sectionLabel(kind: Kind) = when (kind) {
    Kind.LIVE -> "LiveTV"
    Kind.MOVIE -> "Movies"
    Kind.SERIES -> "Series"
}

/** One section's place, kept while the viewer opens something from it. */
internal class BrowseState {
    var categories by mutableStateOf<List<Category>>(emptyList())
    var category by mutableStateOf<Category?>(null)
    var titles by mutableStateOf<List<Item>>(emptyList())
    var titlesOf by mutableStateOf<Category?>(null)
    var problem by mutableStateOf<String?>(null)
    var channel by mutableStateOf<Item?>(null)
    var returnToTitle by mutableStateOf<Int?>(null)
    /** A channel went full screen from the list, so its row takes focus again on coming back. */
    var backToChannel = false
    /** Set as the TV Guide opens, so Back from it lands on its button again. */
    var backToGuide = false
    /** The search these lists were made for, with "" for none, and what it found in each row. */
    var searchedFor by mutableStateOf<String?>(null)
    var found by mutableStateOf<Map<String, Int>>(emptyMap())
    var railFilter by mutableStateOf("")
    /** Find a Movie or Find a Series: narrows the category on screen, with nothing downloaded. */
    var find by mutableStateOf("")
    /** Movies' and Series' Genre choice, null for every genre (#78). */
    var genre by mutableStateOf<String?>(null)
    /** The top bar button that opened Settings or Playlists, to highlight again on coming back. */
    var openedFrom: String? = null
    /** Raised when what is listed may have changed. The lists reload in place, keeping the viewer's spot. */
    var reload by mutableIntStateOf(0)
    var railLoaded = 0
    /** Opened from Home: focus goes to the opening category's first title once it is listed. */
    var enterTitles = false
    var titlesLoaded = 0
    val categoryList = LazyListState()
    val channelList = LazyListState()
    val grid = LazyGridState()
    val rows = LazyListState()

    /** The category rows on screen, narrowed by Search Category. */
    fun railRows(): List<Category> = if (railFilter.isBlank()) categories
    else categories.filter { it.name.contains(railFilter.trim(), ignoreCase = true) }
}

private fun railWith(kind: Kind, listed: List<Category>): List<Category> = listOf(
    Category(FAVOURITES_ID, "Favourites", kind, locked = false, hidden = false),
    Category(RECENT_ID, "Recently Viewed", kind, locked = false, hidden = false),
) + listed

/** A section opens on Favourites, then Recently Viewed, then its first category. */
private suspend fun openingCategory(store: PlaylistStore, kind: Kind, rail: List<Category>): Category {
    val saved = withContext(Dispatchers.IO) {
        try {
            when {
                store.favorites(kind).isNotEmpty() -> FAVOURITES_ID
                store.recentlyViewed(kind).isNotEmpty() -> RECENT_ID
                else -> null
            }
        } catch (error: PlaylistException) {
            null
        }
    }
    return rail.firstOrNull { it.id == saved } ?: rail.getOrNull(2) ?: rail.first()
}

internal fun List<Item>.matching(query: String) = filter { it.title.contains(query, ignoreCase = true) }

private fun loadTitles(store: PlaylistStore, category: Category, query: String): List<Item> = when {
    category.id == RECENT_ID -> store.recentlyViewed(category.kind).matching(query)
    category.id == FAVOURITES_ID -> store.favorites(category.kind).matching(query)
    category.id == ALL_FOUND_ID -> store.searchTitles(category.kind, query, null)
    query.isNotEmpty() -> store.searchTitles(category.kind, query, category.name)
    else -> store.items(category)
}

/** What a section lists while searching: only the categories holding a match, with counts. */
private fun railFound(store: PlaylistStore, kind: Kind, query: String, listed: List<Category>): Pair<List<Category>, Map<String, Int>> {
    val section = store.searchSections(query).first { it.kind == kind }
    val inCategories = section.categories.associate { it.name to it.count.toInt() }
    val all = Category(ALL_FOUND_ID, "All", kind, locked = false, hidden = false)
    val rail = railWith(kind, emptyList()) + all + listed.filter { it.name in inCategories }
    val counts = rail.associate { category ->
        category.id to when (category.id) {
            FAVOURITES_ID -> store.favorites(kind).matching(query).size
            RECENT_ID -> store.recentlyViewed(kind).matching(query).size
            ALL_FOUND_ID -> section.count.toInt()
            else -> inCategories.getValue(category.name)
        }
    }
    return rail to counts
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun BrowseScreen(
    store: PlaylistStore,
    kind: Kind,
    states: Map<Kind, BrowseState>,
    search: TitleSearch,
    focus: FocusMemory,
    time24h: Boolean,
    onSection: (Kind) -> Unit,
    onSettings: () -> Unit,
    onPlaylists: () -> Unit,
    onHome: () -> Unit,
    onOpen: (Item) -> Unit,
    onArchive: (Item) -> Unit,
    /** The TV guide for this category's channels, under this heading. */
    onGuide: (String, List<Item>, Int) -> Unit,
    askPin: ((Boolean) -> Unit) -> Unit,
    /** The Modern Interface's rail (#108). Its item for this section stands in for the section's
     * tab, which goes with the others. */
    rail: RailActions? = null,
) {
    val state = states.getValue(kind)
    val touch = isTouch()
    var attempt by remember { mutableStateOf(0) }
    var inTitles by remember { mutableStateOf(false) }
    var inCategories by remember { mutableStateOf(false) }
    var changes by remember { mutableStateOf(0) }
    val ownTab = remember { FocusRequester() }
    val tabFocus = if (rail != null) focus.of(railPlaceOf(kind).key) else ownTab
    val categoryFocus = remember { FocusRequester() }
    val titleFocus = remember { FocusRequester() }
    val returnFocus = remember { FocusRequester() }
    val guideFocus = remember { FocusRequester() }
    val railSearchFocus = remember { FocusRequester() }
    val settingsFocus = remember { FocusRequester() }
    val playlistsFocus = remember { FocusRequester() }
    // Only on arriving, so a search changing underneath does not move the highlight.
    var arrived by remember { mutableStateOf(false) }
    // Each device keeps its own choice of posters or rows.
    var asList by remember { mutableStateOf(store.postersAsList()) }
    // And of the order of Movies' and Series' titles.
    var order by remember { mutableStateOf(store.titleOrder()) }

    val scope = rememberCoroutineScope()
    // Leaving the titles always lands on the category they belong to, scrolled into view if need
    // be, rather than on the search box or whichever row is level with the title.
    val focusActiveCategory: () -> Unit = {
        scope.launch {
            val at = state.railRows().indexOfFirst { it.id == state.category?.id }
            // Search Category may have filtered it out.
            if (at < 0) {
                railSearchFocus.tryFocus()
                return@launch
            }
            if (at !in state.categoryList.layoutInfo.visibleItemsInfo.map { it.index }) {
                state.categoryList.scrollToItem(at)
                withFrameNanos {}
            }
            categoryFocus.tryFocus() || railSearchFocus.tryFocus()
        }
    }

    // Back steps out one level. A long category list is a lot of presses of Up otherwise.
    BackHandler {
        when {
            inTitles -> focusActiveCategory()
            inCategories -> tabFocus.tryFocus()
            else -> onHome()
        }
    }

    LaunchedEffect(kind, search.query, state, state.reload) {
        val query = search.query
        val fresh = state.categories.isEmpty() || state.searchedFor != query
        if (fresh || state.railLoaded != state.reload) {
            state.railLoaded = state.reload
            // A reload keeps what is on screen until the new lists are in, so focus stays put.
            if (fresh) {
                state.titlesOf = null
                state.titles = emptyList()
                state.channel = null
            }
            state.problem = null
            val listed = try {
                store.categories(kind, false)
            } catch (error: PlaylistException) {
                state.problem = error.message
                emptyList()
            }
            var rail = railWith(kind, listed)
            var counts = emptyMap<String, Int>()
            if (query.isNotEmpty()) {
                if (fresh) state.find = query
                try {
                    val found = withContext(Dispatchers.IO) { railFound(store, kind, query, listed) }
                    rail = found.first
                    counts = found.second
                } catch (error: PlaylistException) {
                    // Asking for the titles fails too, and says so with a way to try again.
                    rail = railWith(kind, emptyList()) + Category(ALL_FOUND_ID, "All", kind, locked = false, hidden = false)
                }
            }
            val staying = rail.firstOrNull { it.id == state.category?.id }
            state.category = when {
                // A reload keeps the viewer's category.
                !fresh && staying != null -> staying
                // After Find ended a search from Home, the viewer stays on the category they were in.
                query.isEmpty() -> staying ?: openingCategory(store, kind, rail)
                else -> rail.first { it.id == ALL_FOUND_ID }
            }
            state.categories = rail
            state.found = counts
            state.searchedFor = query
            if (fresh) state.categoryList.scrollToItem(0)
        }
        withFrameNanos {}
        val back = state.returnToTitle
        val from = state.openedFrom
        when {
            back != null -> {
                returnFocus.tryFocus()
                state.returnToTitle = null
            }
            // Back from the TV Guide, on its button, as the viewer left Live TV.
            state.backToGuide -> {
                state.backToGuide = false
                arrived = true
                withTimeoutOrNull(ENTER_TITLES_WAIT_MS) { snapshotFlow { state.titles.isNotEmpty() }.first { it } }
                withFrameNanos {}
                guideFocus.tryFocus() || categoryFocus.tryFocus()
            }
            arrived -> {}
            // Back from Settings or Playlists, on the button that opened them.
            from != null -> {
                state.openedFrom = null
                (if (from == "settings") settingsFocus else playlistsFocus).tryFocus()
            }
            // From Home, Movies and Series start on their opening category, and the viewer moves
            // into the titles themselves.
            state.enterTitles && kind != Kind.LIVE -> {
                state.enterTitles = false
                categoryFocus.tryFocus() || tabFocus.tryFocus()
            }
            // Live TV starts on the opening category's first channel, so it starts on what they watch.
            state.enterTitles -> {
                state.enterTitles = false
                arrived = true
                categoryFocus.tryFocus() || tabFocus.tryFocus()
                val listed = withTimeoutOrNull(ENTER_TITLES_WAIT_MS) {
                    snapshotFlow { state.problem != null || (state.titlesOf != null && state.titlesOf?.id == state.category?.id) }.first { it }
                }
                // Only if the viewer has not moved off the category meanwhile.
                if (listed != null && state.problem == null && state.titles.isNotEmpty() && inCategories) {
                    withFrameNanos {}
                    titleFocus.tryFocus()
                }
            }
            // The section's own button stays highlighted, so the others are a step away.
            // With the rail (#108), the section's place in it would open the rail, so the category.
            else -> if (rail != null) categoryFocus.tryFocus() || tabFocus.tryFocus() else tabFocus.tryFocus() || categoryFocus.tryFocus()
        }
        arrived = true
    }

    // What is listed under Recently Viewed and Favourites changes while the viewer is away.
    val returned = resumeCount()
    val app = LocalContext.current.openIptvApp()
    LaunchedEffect(state.category, state.searchedFor, attempt, changes, returned, state.reload) {
        val category = state.category ?: return@LaunchedEffect
        val query = state.searchedFor ?: return@LaunchedEffect
        // Still working out the rail for a newer search.
        if (query != search.query) return@LaunchedEffect
        val saved = category.id == RECENT_ID || category.id == FAVOURITES_ID
        // Only a plain category is worth keeping or fetching ahead. A search holds its whole list.
        val fixed = !saved && query.isEmpty()
        if (state.titlesOf == category && !saved && changes == 0 && state.titlesLoaded == state.reload) return@LaunchedEffect
        state.titlesLoaded = state.reload
        state.problem = null
        // A reload of this same list, as after pressing the star, keeps the viewer on their channel.
        // Or the channel the full-screen player changed to, which it hands back to the preview.
        val stayingOn = (app.switchedTo ?: state.channel)?.takeIf { state.titlesOf?.id == category.id }
        delay(READY_SETTLE_MS)
        try {
            val known = withContext(Dispatchers.IO) { if (fixed) store.cachedItems(category) else loadTitles(store, category, query) }
            if (known == null) {
                state.titles = emptyList()
                state.titlesOf = null
                state.channel = null
                delay(SETTLE_MS - READY_SETTLE_MS)
            }
            val titles = known ?: withContext(Dispatchers.IO) { loadTitles(store, category, query) }
            state.channel = titles.firstOrNull { it.id == stayingOn?.id }
            state.titles = titles
            state.titlesOf = category
            // Only the one on screen, and not waited on: scrolling a list that is never drawn never returns.
            launch {
                // The same list again keeps the channel being previewed in view, so Left from its
                // buttons and coming back from full screen still find its row.
                val keep = titles.indexOfFirst { it.id == stayingOn?.id }
                val visible = state.channelList.layoutInfo.visibleItemsInfo.map { it.index }
                when {
                    kind == Kind.LIVE && keep >= 0 -> if (keep !in visible) state.channelList.scrollToItem(keep)
                    kind == Kind.LIVE -> state.channelList.scrollToItem(0)
                    asList -> state.rows.scrollToItem(0)
                    else -> state.grid.scrollToItem(0)
                }
            }
        } catch (error: PlaylistException) {
            state.titles = emptyList()
            state.titlesOf = null
            state.problem = tf("Could not load: {message}", "message" to error.message)
        }
        if (fixed) {
            delay(NEIGHBOUR_SETTLE_MS)
            val at = state.categories.indexOf(category)
            listOfNotNull(state.categories.getOrNull(at + 1), state.categories.getOrNull(at - 1))
                .filter { it.id != RECENT_ID && it.id != FAVOURITES_ID && it.id != ALL_FOUND_ID }
                .forEach { withContext(Dispatchers.IO) { store.prefetch(it) } }
        }
    }

    if (isPhone()) {
        PhoneBrowse(
            store = store,
            kind = kind,
            state = state,
            search = search,
            time24h = time24h,
            asList = asList,
            onToggleList = {
                asList = !asList
                store.setPostersAsList(asList)
            },
            order = order,
            onOrder = { chosen ->
                order = chosen
                store.setTitleOrder(chosen)
            },
            onRetry = { attempt += 1 },
            onChanged = { changes += 1 },
            onSection = onSection,
            onSettings = onSettings,
            onPlaylists = onPlaylists,
            onHome = onHome,
            onOpen = onOpen,
            onArchive = onArchive,
            onGuide = onGuide,
            askPin = askPin,
        )
        return
    }
    val page = @Composable {
        Screen {
            // With the rail, the sections, Settings, and Playlists are in it, and the top bar names the section.
            if (rail != null) TopBar(sectionLabel(kind)) {
                Spacer(Modifier.weight(1f))
                if (kind == Kind.LIVE) {
                    SearchField("Search", search.draft, { search.draft = it }, Modifier.width(280.dp), onDone = search::apply)
                }
            } else TopBar {
                Spacer(Modifier.width(8.dp))
                Kind.entries.forEach { section ->
                    Pill(
                        sectionLabel(section),
                        selected = section == kind,
                        modifier = (if (section == kind) Modifier.focusRequester(tabFocus) else Modifier)
                            // Down goes to the category in use, not whatever sits below the button.
                            .onPreviewKeyEvent { event ->
                                if (event.type == KeyEventType.KeyDown && event.key == Key.DirectionDown) {
                                    focusActiveCategory()
                                    true
                                } else {
                                    false
                                }
                            },
                        onClick = { if (section != kind) onSection(section) },
                    )
                }
                Spacer(Modifier.weight(1f))
                // Movies and Series have their own Find above their list instead.
                if (kind == Kind.LIVE) {
                    SearchField("Search", search.draft, { search.draft = it }, Modifier.width(280.dp), onDone = search::apply)
                }
                RoundIcon(glyph = "⚙", modifier = Modifier.focusRequester(settingsFocus)) {
                    state.openedFrom = "settings"
                    onSettings()
                }
                RoundIcon(asset = "Playlist", modifier = Modifier.focusRequester(playlistsFocus)) {
                    state.openedFrom = "playlists"
                    onPlaylists()
                }
            }
            Row(Modifier.fillMaxSize()) {
                // Each column stands alone, so a button atop one never pushes another down.
                Column(Modifier.weight(1f).fillMaxHeight().onFocusChanged { inCategories = it.hasFocus }) {
                    key(kind) {
                        SearchField(
                            "Search Category",
                            state.railFilter,
                            { state.railFilter = it },
                            Modifier.padding(start = 8.dp, end = 8.dp, top = 10.dp).fillMaxWidth().focusRequester(railSearchFocus),
                        )
                        // The rows narrow as the viewer types. Unlike the desktop's, the first three go too,
                        // so that Down from the box lands on a match instead of opening Favourites on the way.
                        val rows = state.railRows()
                        if (rows.isEmpty() && state.categories.isNotEmpty()) {
                            Note("No category matches.", Muted, Modifier.padding(12.dp))
                        }
                        // A new list starts afresh, or `focusRestorer` sends focus back to the row it last held.
                        key(state.searchedFor) {
                            LazyColumn(
                                state = state.categoryList,
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                                contentPadding = PaddingValues(vertical = 10.dp, horizontal = 8.dp),
                                modifier = Modifier.weight(1f).fillMaxWidth().focusRestorer(),
                            ) {
                                itemsIndexed(rows) { _, category ->
                                    CategoryRow(
                                        category = category,
                                        selected = state.category == category,
                                        count = state.found[category.id],
                                        modifier = Modifier
                                            .then(if (state.category == category) Modifier.focusRequester(categoryFocus) else Modifier)
                                            // Right goes back to the last title, or the first. With this row's titles not there yet, it would jump up to the tabs.
                                            // Left goes up to this section's tab in the top bar (#71).
                                            .focusProperties {
                                                right = if (state.titlesOf != state.category || state.titles.isEmpty()) FocusRequester.Cancel else titleFocus
                                                left = tabFocus
                                            }
                                            .onFocusChanged { focused ->
                                                if (focused.hasFocus && state.category != category) {
                                                    state.category = category
                                                }
                                            },
                                        onClick = {
                                            when {
                                                touch && state.category != category -> state.category = category
                                                state.problem != null -> attempt += 1
                                                state.titlesOf == category && state.titles.isNotEmpty() -> titleFocus.tryFocus()
                                            }
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
                Spacer(Modifier.width(1.dp).fillMaxHeight().background(CardEdge))
                Box(
                    Modifier.weight(3f).fillMaxHeight()
                        .onFocusChanged { inTitles = it.hasFocus }
                        .focusProperties {
                            onExit = {
                                if (requestedFocusDirection == FocusDirection.Left) {
                                    val at = state.railRows().indexOfFirst { it.id == state.category?.id }
                                    val shown = at in state.categoryList.layoutInfo.visibleItemsInfo.map { it.index }
                                    // Requesting focus here redirects the move. A row scrolled away is not
                                    // there to take it, so the move stops and the row is brought back first.
                                    if (!(shown && categoryFocus.tryFocus())) {
                                        cancelFocusChange()
                                        focusActiveCategory()
                                    }
                                }
                            }
                        }
                        .focusGroup(),
                ) {
                    val query = search.query
                    val finding = state.find.trim().takeIf { kind != Kind.LIVE && it.isNotEmpty() }
                    // Favourites and Recently Viewed keep their own order. Other categories follow the
                    // order chosen above the list.
                    val savedList = state.titlesOf?.id == FAVOURITES_ID || state.titlesOf?.id == RECENT_ID
                    val ordered = remember(state.titles, order, savedList) {
                        if (kind == Kind.LIVE || savedList) state.titles else orderTitles(state.titles, order)
                    }
                    val found = if (finding == null) ordered else ordered.matching(finding)
                    // The Genre choice, like the order, leaves Favourites and Recently Viewed alone (#78).
                    val genres = rememberGenres(store, kind, state.titles, found, kind != Kind.LIVE && !savedList)
                    val genre = state.genre.takeIf { kind != Kind.LIVE && !savedList }
                    val shown = remember(found, genre, genres.answered) { if (genre == null) found else store.withGenre(found, genre) }
                    val status = when {
                        state.problem != null -> state.problem
                        state.titlesOf == null && query.isNotEmpty() -> "Searching. The first search of a large playlist takes a little while."
                        state.titlesOf == null -> "Loading..."
                        shown.isEmpty() && finding != null -> tf("Nothing here matches \"{finding}\".", "finding" to finding)
                        shown.isEmpty() && genre != null && state.titles.isNotEmpty() -> if (genres.waiting > 0) tf("Finding {genre} titles here.", "genre" to genre) else tf("Nothing here is {genre}.", "genre" to genre)
                        state.titles.isEmpty() && query.isNotEmpty() -> tf("Nothing here matches \"{query}\".", "query" to query)
                        state.titles.isEmpty() -> emptyLabel(state.titlesOf)
                        else -> null
                    }
                    Column(Modifier.fillMaxSize()) {
                    // Above Movies' and Series' list, in its own column: posters or rows, the order, and Find.
                    if (kind != Kind.LIVE) {
                        VodToolbar(
                            asList = asList,
                            onToggle = {
                                asList = !asList
                                store.setPostersAsList(asList)
                            },
                            order = order.takeIf { !savedList },
                            onOrder = { chosen ->
                                order = chosen
                                store.setTitleOrder(chosen)
                            },
                            genres = genres,
                            genre = genre,
                            onGenre = { state.genre = it },
                            findLabel = if (kind == Kind.MOVIE) "Find a Movie" else "Find a Series",
                            find = state.find,
                            onFind = { text ->
                                state.find = text
                                // Typing here ends a search begun on Home, and looks only in the category on screen.
                                if (search.query.isNotEmpty()) search.clear()
                            },
                        )
                    }
                    val clearRecent: (@Composable () -> Unit)? = if (state.titlesOf?.id == RECENT_ID) {
                        {
                            ClearRecentBar(onDone = focusActiveCategory) {
                                store.clearRecent(kind)
                                changes += 1
                            }
                        }
                    } else null
                    if (status != null) {
                        Note(status, if (state.problem != null) Problem else Muted, Modifier.padding(20.dp))
                    } else Column(Modifier.fillMaxSize()) {
                        // Live TV's sits atop the channel column only, so the preview beside it stays put.
                        if (kind != Kind.LIVE) clearRecent?.invoke()
                        val favourites = state.titlesOf?.id == FAVOURITES_ID && finding == null
                        val move = { item: Item, step: MoveStep ->
                            store.moveFavorite(kind, item.id, step)
                            changes += 1
                        }
                        if (favourites && kind != Kind.LIVE && !asList && shown.size > 1) {
                            Note("Switch to rows with the button above to reorder favourites.", Muted, Modifier.padding(start = 14.dp, top = 8.dp))
                        }
                        if (query.isNotEmpty() && state.titles.size.toUInt() >= store.searchLimit()) {
                            Note(tf("Showing the first {count}. Choose a category or search for more words to narrow it.", "count" to state.titles.size), Muted, Modifier.padding(start = 14.dp, top = 8.dp))
                        }
                        if (kind == Kind.LIVE) {
                            LivePane(store, state, time24h, titleFocus, returnFocus, guideFocus, askPin, onArchive, if (favourites) move else null, clearRecent, {
                                state.backToGuide = true
                                onGuide(state.titlesOf?.name ?: "Live TV", state.titles, state.titles.indexOfFirst { it.id == state.channel?.id }.coerceAtLeast(0)) }) { changes += 1 }
                        } else {
                            key(state.titlesOf, asList, finding, genre) {
                                val open = { index: Int, item: Item ->
                                    state.returnToTitle = index
                                    onOpen(item)
                                }
                                if (asList) {
                                    PosterRows(shown, state.rows, titleFocus, returnFocus, state.returnToTitle, open, if (favourites) move else null)
                                } else {
                                    PosterGrid(
                                        titles = shown,
                                        grid = state.grid,
                                        titleFocus = titleFocus,
                                        returnFocus = returnFocus,
                                        returnIndex = state.returnToTitle,
                                        onOpen = open,
                                    )
                                }
                            }
                        }
                    }
                    }
                }
            }
        }
    }
    if (rail != null) WithRail(railPlaceOf(kind), rail, focus, enterPage = focusActiveCategory, content = page) else page()
}

internal fun emptyLabel(category: Category?): String = when (category?.id) {
    RECENT_ID -> "Nothing watched here yet."
    FAVOURITES_ID -> "No favourites here yet."
    else -> "Nothing in this category."
}

@Composable
internal fun CategoryRow(category: Category, selected: Boolean, count: Int?, modifier: Modifier, height: Dp = 36.dp, onClick: () -> Unit) {
    FocusCard(
        onClick = onClick,
        modifier = modifier.fillMaxWidth().height(height),
        shape = RoundedCornerShape(6.dp),
        container = SurfaceRaised,
        edge = if (selected) SelectedEdge else SurfaceRaised,
        focusScale = 1.01f,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(horizontal = 10.dp)) {
            Text(category.name, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextColor, modifier = Modifier.weight(1f))
            if (category.locked) LockMark()
            if (count != null) Text("$count", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(start = 6.dp))
        }
    }
}

/**
 * Above Movies' and Series' list: posters or rows, the order (None for a list that keeps its
 * own), and Find. Pressing the order shows its choices beside it, and picking one folds them.
 */
@Composable
private fun VodToolbar(
    asList: Boolean,
    onToggle: () -> Unit,
    order: TitleOrder?,
    onOrder: (TitleOrder) -> Unit,
    findLabel: String,
    find: String,
    onFind: (String) -> Unit,
    genres: GenreInfo,
    genre: String?,
    onGenre: (String?) -> Unit,
) {
    var choosing by remember { mutableStateOf(false) }
    val orderFocus = remember { FocusRequester() }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        // The gap below stays when the list scrolls, so titles never run up against the toolbar.
        modifier = Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, top = 10.dp, bottom = 10.dp),
    ) {
        ViewToggle(asList, onToggle)
        if (order != null) {
            OrderButton(titleOrderLabel(order), choosing, Modifier.focusRequester(orderFocus)) { choosing = !choosing }
            if (choosing) {
                titleOrders().forEach { choice ->
                    Pill(titleOrderLabel(choice), selected = choice == order, onClick = {
                        // Back to the order button before the choices go, or focus falls to the top.
                        orderFocus.tryFocus()
                        choosing = false
                        onOrder(choice)
                    })
                }
            }
            // The Genre choice follows the order (#78), once any title here has a genre.
            if (genres.names.isNotEmpty() || genre != null) GenreSelect(genres, genre, onGenre = onGenre)
        }
        SearchField(findLabel, find, onFind, Modifier.width(260.dp))
    }
}

/** The genres among a category's titles, and how many TMDB lookups are still to come (#78). */
internal class GenreInfo(val names: List<String>, val waiting: Int, val answered: ULong)

/**
 * Asks TMDB for the genres of `titles`' movies while `active`, and lists the genres among
 * `listed` (the titles after Find) as the answers come in.
 */
@Composable
internal fun rememberGenres(store: PlaylistStore, kind: Kind, titles: List<Item>, listed: List<Item>, active: Boolean): GenreInfo {
    var answered by remember { mutableStateOf(store.genresAnswered()) }
    var waiting by remember { mutableIntStateOf(0) }
    LaunchedEffect(titles, active) {
        if (!active) {
            waiting = 0
            return@LaunchedEffect
        }
        if (kind == Kind.MOVIE) withContext(Dispatchers.IO) { store.wantGenres(titles) }
        while (true) {
            waiting = store.genresWaiting().toInt()
            answered = store.genresAnswered()
            if (waiting == 0) break
            delay(800)
        }
    }
    val names by produceState(emptyList<String>(), listed, answered, active) {
        value = if (active) withContext(Dispatchers.IO) { store.genresOfTitles(listed) } else emptyList()
    }
    return GenreInfo(names, waiting, answered)
}

/**
 * Movies' and Series' Genre choice (#78): the genre shown, opening a list of them under it with
 * the one chosen focused, as the season box does.
 */
@Composable
internal fun GenreSelect(genres: GenreInfo, genre: String?, modifier: Modifier = Modifier, height: Dp = 36.dp, onGenre: (String?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val button = remember { FocusRequester() }
    val chosen = remember { FocusRequester() }
    // A genre chosen in another category stays listed, so it can be changed here.
    val kept = genre?.takeIf { wanted -> genres.names.none { it.equals(wanted, ignoreCase = true) } }
    val names: List<String?> = listOf<String?>(null) + listOfNotNull(kept) + genres.names
    val at = names.indexOfFirst { if (genre == null) it == null else it.equals(genre, ignoreCase = true) }.coerceAtLeast(0)
    Box {
        FocusCard(
            onClick = { open = true },
            modifier = modifier.height(height).focusRequester(button),
            shape = RoundedCornerShape(height / 2),
            container = if (open) SurfaceColor else SurfaceRaised,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.Center).padding(horizontal = 14.dp)) {
                Text(genre ?: "All Genres", color = Color.White, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                Spacer(Modifier.width(8.dp))
                Text("▾", color = Color.White, fontSize = 14.sp, maxLines = 1)
            }
        }
        if (open) {
            Popup(
                alignment = Alignment.TopStart,
                offset = IntOffset(0, with(LocalDensity.current) { (height + 4.dp).roundToPx() }),
                onDismissRequest = { open = false },
                properties = PopupProperties(focusable = true),
            ) {
                LaunchedEffect(Unit) {
                    withFrameNanos {}
                    chosen.tryFocus()
                }
                Column(
                    Modifier.width(230.dp)
                        .background(Panel, RoundedCornerShape(8.dp))
                        .border(1.dp, CardEdge, RoundedCornerShape(8.dp))
                        .padding(4.dp),
                ) {
                    if (genres.waiting > 0) {
                        Text(tf("Finding genres on TMDB, {waiting} left", "waiting" to genres.waiting), fontSize = 12.sp, color = Muted, modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp))
                    }
                    LazyColumn(
                        state = rememberLazyListState(initialFirstVisibleItemIndex = at),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                        modifier = Modifier.heightIn(max = 320.dp),
                    ) {
                        items(names) { name ->
                            val selected = if (name == null) genre == null else name.equals(genre, ignoreCase = true)
                            FocusCard(
                                onClick = {
                                    button.tryFocus()
                                    open = false
                                    onGenre(name)
                                },
                                modifier = Modifier.fillMaxWidth().height(40.dp).then(if (selected) Modifier.focusRequester(chosen) else Modifier),
                                shape = RoundedCornerShape(6.dp),
                                container = if (selected) Teal else Panel,
                                focused = if (selected) TealFocused else SurfaceRaised,
                                edge = Panel,
                                focusScale = 1f,
                            ) {
                                Text(name ?: "All Genres", fontSize = 15.sp, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                            }
                        }
                    }
                }
            }
        }
    }
}

/** The order's pill: three bars, longest first, and the order's name. */
@Composable
internal fun OrderButton(label: String, open: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.height(36.dp), shape = RoundedCornerShape(18.dp), container = if (open) SurfaceColor else SurfaceRaised) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.Center).padding(horizontal = 14.dp)) {
            Canvas(Modifier.size(14.dp)) {
                val unit = size.width / 14f
                listOf(14f, 10f, 6f).forEachIndexed { row, length ->
                    drawRoundRect(Color.White, topLeft = Offset(0f, (2f + row * 4.5f) * unit), size = Size(length * unit, 2.2f * unit), cornerRadius = CornerRadius(unit))
                }
            }
            Spacer(Modifier.width(8.dp))
            Text(label, color = Color.White, fontSize = 14.sp)
        }
    }
}

/**
 * A favourite's down, up, and to-the-top buttons, folded into a handle at the right end of its
 * row so they take no room. OK on the handle opens them beside it, over the row's end, and the
 * first of them takes focus. They fold away again once focus leaves them and the handle, or on
 * OK on the handle again. `handle` is where Right from the row goes, and `right` where Right
 * from the handle goes.
 */
@Composable
internal fun BoxScope.ReorderSlot(
    index: Int,
    last: Int,
    open: Boolean,
    onOpen: (Boolean) -> Unit,
    handle: FocusRequester,
    right: FocusRequester?,
    /** The row being reordered, which focus goes back to as the buttons close. */
    row: FocusRequester,
    onMove: (MoveStep) -> Unit,
) {
    val first = remember { FocusRequester() }
    // Back closes the buttons onto the row, rather than leaving for the categories.
    BackHandler(enabled = open) {
        row.tryFocus()
        onOpen(false)
    }
    // The handle stays while they are open, so focus has somewhere to move from: taking the
    // handle away first leaves nothing focused, and no request then lands.
    LaunchedEffect(open) {
        if (open) {
            withFrameNanos {}
            first.tryFocus()
        }
    }
    val steps = listOf(Triple("▼", MoveStep.DOWN, index < last), Triple("▲", MoveStep.UP, index > 0), Triple("Top", MoveStep.TOP, index > 0))
    val firstEnabled = steps.indexOfFirst { it.third }
    Row(
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
        // Above the row, which TV Material raises while it has focus.
        modifier = Modifier.align(Alignment.CenterEnd).zIndex(10f).padding(end = 4.dp)
            .then(
                if (open) {
                    Modifier.background(Color(0xE60A101C), RoundedCornerShape(6.dp)).border(1.dp, Teal, RoundedCornerShape(6.dp)).padding(2.dp)
                } else {
                    Modifier
                },
            )
            .onFocusChanged { focus -> if (open && !focus.hasFocus) onOpen(false) }
            .focusGroup(),
    ) {
        if (open) {
            steps.forEachIndexed { at, (label, step, enabled) ->
                FocusCard(
                    onClick = { if (enabled) onMove(step) },
                    modifier = (if (at == firstEnabled) Modifier.focusRequester(first) else Modifier)
                        // Left from the first goes back to the row it lies over, not past it.
                        .then(if (at == 0) Modifier.focusProperties { left = row } else Modifier)
                        .size(if (label == "Top") 40.dp else 30.dp, 30.dp),
                    shape = RoundedCornerShape(6.dp),
                    container = SurfaceRaised,
                ) {
                    Text(label, fontSize = 11.sp, color = if (enabled) Color.White else CardEdge, modifier = Modifier.align(Alignment.Center))
                }
            }
        }
        FocusCard(
            onClick = { onOpen(!open) },
            modifier = Modifier.size(30.dp, 30.dp).focusRequester(handle)
                .then(if (right != null) Modifier.focusProperties { this.right = right } else Modifier),
            shape = RoundedCornerShape(6.dp),
            container = if (open) Teal else SurfaceColor,
            focused = Teal,
        ) {
            Canvas(Modifier.size(14.dp).align(Alignment.Center)) {
                val w = size.width
                val up = Path().apply { moveTo(w / 2, 0f); lineTo(w * 0.85f, w * 0.38f); lineTo(w * 0.15f, w * 0.38f); close() }
                val down = Path().apply { moveTo(w / 2, w); lineTo(w * 0.85f, w * 0.62f); lineTo(w * 0.15f, w * 0.62f); close() }
                drawPath(up, Color.White)
                drawPath(down, Color.White)
            }
        }
    }
}

/** Switches between posters and rows. It shows the layout it switches to, as on the desktop. */
@Composable
internal fun ViewToggle(asList: Boolean, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = Modifier.size(36.dp), shape = RoundedCornerShape(18.dp)) {
        Canvas(Modifier.size(18.dp).align(Alignment.Center)) {
            val unit = size.width / 18f
            if (asList) {
                for (dx in listOf(-1f, 1f)) for (dy in listOf(-1f, 1f)) {
                    drawRoundRect(
                        Color.White,
                        topLeft = center + Offset((dx * 4.5f - 3.5f) * unit, (dy * 4.5f - 3.5f) * unit),
                        size = Size(7f * unit, 7f * unit),
                        cornerRadius = CornerRadius(unit),
                    )
                }
            } else {
                for (dy in listOf(-6f, 0f, 6f)) {
                    drawRoundRect(Color.White, topLeft = center + Offset(-8.5f * unit, (dy - 2f) * unit), size = Size(4f * unit, 4f * unit), cornerRadius = CornerRadius(unit))
                    drawRoundRect(Color.White, topLeft = center + Offset(-3f * unit, (dy - 1.2f) * unit), size = Size(12f * unit, 2.4f * unit), cornerRadius = CornerRadius(unit))
                }
            }
        }
    }
}

/** Starts fetching a series' episodes once the viewer rests on it. */
@Composable
private fun rememberSeriesAhead(): (Item) -> Unit {
    val store = LocalContext.current.openIptvApp().store
    var resting by remember { mutableStateOf<Item?>(null) }
    LaunchedEffect(resting) {
        val item = resting?.takeIf { it.kind == Kind.SERIES && !it.blocked } ?: return@LaunchedEffect
        delay(SERIES_AHEAD_MS)
        withContext(Dispatchers.IO) { store.prefetchSeries(item) }
    }
    return { resting = it }
}

/** Movies or series as a column of rows, as the desktop's list shows them. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun PosterRows(
    titles: List<Item>,
    rows: LazyListState,
    titleFocus: FocusRequester,
    returnFocus: FocusRequester?,
    returnIndex: Int?,
    onOpen: (Int, Item) -> Unit,
    /** Favourites can be reordered from their rows. Null leaves rows as they are. */
    onMove: ((Item, MoveStep) -> Unit)? = null,
) {
    val rest = rememberSeriesAhead()
    val app = LocalContext.current.openIptvApp()
    val first = remember { FocusRequester() }
    val continuing = rememberContinuing()
    // The favourite whose reorder buttons are open, if any.
    var reordering by remember { mutableStateOf<String?>(null) }
    LazyColumn(
        state = rows,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        contentPadding = PaddingValues(14.dp),
        // A new category's titles start at the first, not the one nearest the category row.
        modifier = Modifier.fillMaxSize().focusRequester(titleFocus).focusRestorer(first),
    ) {
        itemsIndexed(titles) { index, item ->
            var modifier: Modifier = if (index == 0) Modifier.focusRequester(first) else Modifier
            if (index == returnIndex && returnFocus != null) modifier = modifier.focusRequester(returnFocus)
            LaunchedEffect(item.id, item.blocked) {
                if (!item.blocked) withContext(Dispatchers.IO) { app.store.requestArtwork(item.id, item.title, item.kind, false, null) }
            }
            val poster = if (item.blocked) null else app.artwork[item.id]?.poster ?: item.poster
            val handle = remember { FocusRequester() }
            val rowFocus = remember { FocusRequester() }
            Box {
            FocusCard(
                onClick = { onOpen(index, item) },
                modifier = modifier.focusRequester(rowFocus).fillMaxWidth().height(76.dp).onFocusChanged { if (it.hasFocus) rest(item) }
                    .then(if (onMove != null) Modifier.focusProperties { right = handle } else Modifier),
                shape = RoundedCornerShape(8.dp),
                container = SurfaceRaised,
                focusScale = 1.01f,
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxSize().padding(horizontal = 8.dp)) {
                    Box(Modifier.width(45.dp).height(60.dp).clip(RoundedCornerShape(3.dp))) {
                        PosterArt(item.kind, poster, Modifier.fillMaxSize(), iconSize = 28.dp)
                        if (item.locked) PosterLockMark(Modifier.align(Alignment.TopEnd))
                    }
                    Column(Modifier.weight(1f)) {
                        Text(item.title, fontSize = 16.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text("${sectionLabel(item.kind)} · ${item.group}", fontSize = 13.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    if (item.id in continuing && !item.blocked) ContinueLabel()
                    // Clear of the reorder handle.
                    if (onMove != null) Spacer(Modifier.width(32.dp))
                }
            }
            if (onMove != null) {
                ReorderSlot(index, titles.lastIndex, reordering == item.id, { open -> reordering = if (open) item.id else null }, handle, null, rowFocus) { step -> onMove(item, step) }
            }
            }
        }
    }
}

/**
 * Above Recently Viewed: clears it after asking, and leaves favourites alone. Asking focuses
 * Keep, the safe answer, and either answer returns focus to the category (`onDone`), since the
 * button that had it goes away.
 */
@Composable
internal fun ClearRecentBar(onDone: () -> Unit, onClear: () -> Unit) {
    var asking by remember { mutableStateOf(false) }
    val keep = remember { FocusRequester() }
    LaunchedEffect(asking) {
        if (asking) {
            withFrameNanos {}
            keep.tryFocus()
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.padding(start = 14.dp, top = 10.dp, end = 14.dp)) {
        if (asking) {
            Note("Clear everything in Recently Viewed here?", Muted, Modifier.weight(1f, fill = false))
            ActionButton("Keep", modifier = Modifier.focusRequester(keep)) {
                asking = false
                onDone()
            }
            ActionButton("Clear", Tone.Warning) {
                asking = false
                onClear()
                onDone()
            }
        } else {
            // A dustpan and brush, then Clear.
            FocusCard(onClick = { asking = true }, modifier = Modifier.height(40.dp), shape = RoundedCornerShape(8.dp), container = SurfaceColor) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.Center).padding(horizontal = 16.dp)) {
                    AssetIcon("Clear", 20.dp, tint = Color.White)
                    Spacer(Modifier.width(8.dp))
                    Text("Clear", color = Color.White, fontSize = 15.sp)
                }
            }
        }
    }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun PosterGrid(
    titles: List<Item>,
    grid: LazyGridState,
    titleFocus: FocusRequester,
    returnFocus: FocusRequester?,
    returnIndex: Int?,
    onOpen: (Int, Item) -> Unit,
    columns: GridCells = GridCells.Fixed(5),
) {
    val rest = rememberSeriesAhead()
    val first = remember { FocusRequester() }
    val continuing = rememberContinuing()
    LazyVerticalGrid(
        columns = columns,
        state = grid,
        verticalArrangement = Arrangement.spacedBy(12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        contentPadding = PaddingValues(14.dp),
        // On the list, not a row: the last title may have scrolled the first out of existence.
        // A new category's titles start at the first, not the one nearest the category row.
        modifier = Modifier.fillMaxSize().focusRequester(titleFocus).focusRestorer(first),
    ) {
        itemsIndexed(titles) { index, item ->
            var modifier: Modifier = if (index == 0) Modifier.focusRequester(first) else Modifier
            if (index == returnIndex && returnFocus != null) modifier = modifier.focusRequester(returnFocus)
            PosterCard(item, modifier.onFocusChanged { if (it.hasFocus) rest(item) }, item.id in continuing) { onOpen(index, item) }
        }
    }
}

/** The ids to mark "Continue Watching" (#42), read again whenever the screen comes back. */
@Composable
internal fun rememberContinuing(): Set<String> {
    val store = LocalContext.current.openIptvApp().store
    val returned = resumeCount()
    var ids by remember { mutableStateOf(emptySet<String>()) }
    LaunchedEffect(returned) {
        ids = withContext(Dispatchers.IO) { runCatching { store.continuingIds().toSet() }.getOrDefault(emptySet()) }
    }
    return ids
}

@Composable
internal fun PosterCard(item: Item, modifier: Modifier = Modifier, continuing: Boolean = false, onClick: () -> Unit) {
    val app = LocalContext.current.openIptvApp()
    // Nothing is looked up for what is locked.
    LaunchedEffect(item.id, item.blocked) {
        if (!item.blocked && item.kind != Kind.LIVE) {
            withContext(Dispatchers.IO) { app.store.requestArtwork(item.id, item.title, item.kind, false, null) }
        }
    }
    val poster = if (item.blocked) null else app.artwork[item.id]?.poster ?: item.poster
    FocusCard(onClick = onClick, modifier = modifier.fillMaxWidth(), shape = RoundedCornerShape(8.dp), container = SurfaceRaised, focusScale = 1.05f) {
        Column {
            Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(RoundedCornerShape(topStart = 8.dp, topEnd = 8.dp))) {
                PosterArt(item.kind, poster, Modifier.fillMaxSize())
                if (item.locked) PosterLockMark(Modifier.align(Alignment.TopEnd).padding(6.dp))
                if (continuing && !item.blocked) ContinueLabel(Modifier.align(Alignment.BottomStart).padding(6.dp))
            }
            Text(
                item.title,
                fontSize = 12.sp,
                color = TextColor,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 6.dp),
            )
        }
    }
}

/**
 * The whole poster, as on the desktop, because a playlist's art is often a square logo that
 * cropping would zoom. With no poster, or one that fails, the section's icon on teal.
 */
@Composable
internal fun PosterArt(kind: Kind, poster: String?, modifier: Modifier = Modifier, iconSize: Dp = 72.dp) {
    var failed by remember(poster) { mutableStateOf(false) }
    val none = poster.isNullOrBlank() || failed
    Box(modifier.background(if (none) Teal else HomeCard), contentAlignment = Alignment.Center) {
        if (none) {
            val icon = when (kind) {
                Kind.LIVE -> "LiveTV"
                Kind.MOVIE -> "Movies"
                Kind.SERIES -> "Series"
            }
            AssetIcon(icon, iconSize, tint = Color.White)
        } else {
            AsyncImage(
                model = poster,
                contentDescription = null,
                contentScale = ContentScale.Fit,
                onError = { failed = true },
                modifier = Modifier.fillMaxSize(),
            )
        }
    }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun LivePane(
    store: PlaylistStore,
    state: BrowseState,
    time24h: Boolean,
    titleFocus: FocusRequester,
    returnFocus: FocusRequester,
    guideFocus: FocusRequester,
    askPin: ((Boolean) -> Unit) -> Unit,
    onArchive: (Item) -> Unit,
    /** Favourites can be reordered from their rows. Null leaves rows as they are. */
    onMove: ((Item, MoveStep) -> Unit)?,
    /** Recently Viewed's Clear, atop the channel column only. */
    header: (@Composable () -> Unit)?,
    /** Opens the TV guide on this category's channels. */
    onGuide: () -> Unit,
    onListChanged: () -> Unit,
) {
    val context = LocalContext.current
    val touch = isTouch()
    val playFullScreen = { channel: Item ->
        val play = {
            state.backToChannel = true
            playTitle(context, channel, continueLive = true, channels = state.titles)
        }
        if (channel.blocked) askPin { open -> if (open) play() } else play()
    }
    val actionsFocus = remember { FocusRequester() }
    // The favourite whose reorder buttons are open, if any.
    var reordering by remember { mutableStateOf<String?>(null) }
    // The row of the channel in the picture, which Left from its buttons and coming back from
    // full screen go to, rather than whichever row is level with them.
    val channelFocus = remember { FocusRequester() }
    // Whether that row is drawn. One scrolled away cannot take focus, so Left then moves as usual.
    var channelRowShown by remember { mutableIntStateOf(0) }
    val channelTarget = { if (channelRowShown > 0) channelFocus else FocusRequester.Default }
    val previewed = state.channel ?: state.titles.firstOrNull()
    val returned = resumeCount()
    LaunchedEffect(returned) {
        if (!state.backToChannel) return@LaunchedEffect
        state.backToChannel = false
        // The full-screen player may have changed channel, and handed back that one.
        val app = context.openIptvApp()
        app.switchedTo?.let { switched -> state.titles.firstOrNull { it.id == switched.id }?.let { state.channel = it } }
        app.switchedTo = null
        val at = state.titles.indexOfFirst { it.id == (state.channel ?: previewed)?.id }
        if (at < 0) return@LaunchedEffect
        if (at !in state.channelList.layoutInfo.visibleItemsInfo.map { it.index }) state.channelList.scrollToItem(at)
        withFrameNanos {}
        channelFocus.tryFocus()
    }
    // Keyed by channel, so focus stays with a channel when Recently Viewed or Favourites reorder.
    // A list may hold the same channel twice, so repeats get a count.
    val keys = remember(state.titles) {
        val seen = HashMap<String, Int>()
        state.titles.map { item -> val n = seen.merge(item.id, 1, Int::plus)!!; if (n == 1) item.id else "${item.id}#$n" }
    }
    // Channels a third of the screen, and the preview and guide the rest, each its own column.
    Row(Modifier.fillMaxSize()) {
        Column(Modifier.weight(0.44f).fillMaxHeight()) {
        if (state.titles.isNotEmpty()) {
            // The guide for every channel listed here, above the channels.
            FocusCard(onClick = onGuide, modifier = Modifier.padding(start = 10.dp, top = 10.dp, end = 10.dp).fillMaxWidth().height(40.dp).focusRequester(guideFocus), shape = RoundedCornerShape(8.dp), container = SurfaceColor) {
                Text("TV Guide", color = Color.White, fontSize = 15.sp, modifier = Modifier.align(Alignment.Center))
            }
        }
        header?.invoke()
        key(state.titlesOf) {
            val first = remember { FocusRequester() }
            LazyColumn(
                state = state.channelList,
                verticalArrangement = Arrangement.spacedBy(2.dp),
                contentPadding = PaddingValues(10.dp),
                // A new category's channels start at the first, not the one nearest the category row.
                modifier = Modifier.fillMaxWidth().weight(1f).focusRequester(titleFocus).focusRestorer(first),
            ) {
                // With the category in it too, so a new category does not keep its place by a channel the
                // last one also had.
                itemsIndexed(state.titles, key = { index, _ -> "${state.titlesOf?.id}|${keys.getOrElse(index) { "$index" }}" }) { index, channel ->
                    var modifier: Modifier = if (index == 0) Modifier.focusRequester(first) else Modifier
                    if (index == state.returnToTitle) modifier = modifier.focusRequester(returnFocus)
                    if (channel.id == previewed?.id && keys.getOrNull(index) == channel.id) {
                        modifier = modifier.focusRequester(channelFocus)
                        DisposableEffect(Unit) {
                            channelRowShown += 1
                            onDispose { channelRowShown -= 1 }
                        }
                    }
                    val handle = remember { FocusRequester() }
                    val rowFocus = remember { FocusRequester() }
                    Box {
                        ChannelRow(
                            number = index + 1,
                            channel = channel,
                            current = state.channel?.id == channel.id,
                            reserveEnd = onMove != null,
                            // Named, because the gear in the top bar is otherwise the nearest thing to the right.
                            // A favourite's Right goes to its reorder handle first.
                            modifier = modifier.focusRequester(rowFocus).fillMaxWidth()
                                .focusProperties { right = if (onMove != null) handle else actionsFocus }
                                .onFocusChanged { if (it.hasFocus) state.channel = channel },
                            onClick = {
                                if (touch && state.channel?.id != channel.id) {
                                    state.channel = channel
                                } else {
                                    playFullScreen(channel)
                                }
                            },
                        )
                        if (onMove != null) {
                            ReorderSlot(index, state.titles.lastIndex, reordering == channel.id, { open -> reordering = if (open) channel.id else null }, handle, actionsFocus, rowFocus) { step -> onMove(channel, step) }
                        }
                    }
                }
            }
        }
        }
        Spacer(Modifier.width(1.dp).fillMaxHeight().background(CardEdge))
        val shown = state.channel ?: state.titles.first()
        ChannelPanel(store, shown, state.channel != null, actionsFocus, channelTarget, time24h, askPin, onArchive, onListChanged, Modifier.weight(0.56f)) { playFullScreen(shown) }
    }
}

@Composable
internal fun ChannelRow(number: Int, channel: Item, current: Boolean, modifier: Modifier, reserveEnd: Boolean = false, height: Dp = 40.dp, onClick: () -> Unit) {
    var focused by remember { mutableStateOf(false) }
    FocusCard(
        onClick = onClick,
        modifier = modifier.fillMaxWidth().height(height).onFocusChanged { focused = it.hasFocus },
        shape = RoundedCornerShape(4.dp),
        container = if (current) SurfaceRaised else Panel,
        edge = Panel,
        focusScale = 1.01f,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(horizontal = 8.dp)) {
            Text("$number", fontSize = 12.sp, color = Muted, modifier = Modifier.width(32.dp))
            Box(Modifier.size(24.dp)) {
                if (channel.poster != null) {
                    AsyncImage(
                        model = channel.poster,
                        contentDescription = null,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier.fillMaxSize().background(LogoBackdrop, RoundedCornerShape(3.dp)).padding(1.dp),
                    )
                }
            }
            Spacer(Modifier.width(8.dp))
            // A name too long for the row scrolls while the row has focus, so it can be read whole.
            Text(
                channel.title,
                fontSize = 14.sp,
                color = TextColor,
                maxLines = 1,
                overflow = if (focused) TextOverflow.Clip else TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).then(if (focused) Modifier.basicMarquee(iterations = Int.MAX_VALUE, initialDelayMillis = MARQUEE_DELAY_MS) else Modifier),
            )
            if (channel.locked) LockMark()
            // Clear of a favourite's reorder handle.
            if (reserveEnd) Spacer(Modifier.width(32.dp))
        }
    }
}

/** The small picture, the channel's actions, and what is on. */
@Composable
private fun ChannelPanel(
    store: PlaylistStore,
    channel: Item,
    /** The viewer moved onto this channel, rather than it being first in the category they are on. */
    chosen: Boolean,
    actionsFocus: FocusRequester,
    /** The channel's row in the list, where Left from the first button goes. */
    channelFocus: () -> FocusRequester,
    time24h: Boolean,
    askPin: ((Boolean) -> Unit) -> Unit,
    onArchive: (Item) -> Unit,
    onListChanged: () -> Unit,
    modifier: Modifier,
    /** A tap on the picture, on a touch screen. */
    onFullScreen: () -> Unit,
) {
    var settled by remember { mutableStateOf<Item?>(null) }
    var programmes by remember { mutableStateOf<List<Programme>>(emptyList()) }
    var favorite by remember(channel.id) { mutableStateOf(store.isFavorite(channel.id)) }
    var itemLocked by remember(channel.id) { mutableStateOf(store.isItemLocked(channel.id)) }

    // Pressing through channels should not start a stream for each of them.
    LaunchedEffect(channel.id, chosen) {
        // Already showing, so moving onto it, or a category that starts with it, must not restart it.
        if (settled?.id == channel.id) return@LaunchedEffect
        settled = null
        delay(if (chosen) PREVIEW_SETTLE_MS else CATEGORY_PREVIEW_MS)
        settled = channel
    }
    // The guide follows the channel showing, apart from the effect above: moving onto a channel
    // that a category started by itself restarts that effect, and must not drop a guide still loading.
    LaunchedEffect(settled?.id) {
        programmes = emptyList()
        val showing = settled ?: return@LaunchedEffect
        programmes = try {
            withContext(Dispatchers.IO) { store.programmes(showing) }
        } catch (_: PlaylistException) {
            emptyList()
        }
    }

    Column(modifier.fillMaxHeight().padding(14.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).background(Color.Black)) {
            val showing = settled
            if (showing != null && !showing.blocked) {
                LivePreview(showing.playUrl, showing.title, showing.userAgent, showing.referrer, Modifier.fillMaxSize())
            }
            if (channel.blocked) {
                Note("This channel is locked.", Muted, Modifier.align(Alignment.Center))
            }
            if (isTouch()) Box(Modifier.matchParentSize().clickable(onClick = onFullScreen))
        }
        Spacer(Modifier.height(10.dp))
        // The title with its buttons at the far side, as on the desktop.
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            // The title, which scrolls when it is too long. The TV Guide shows the rest.
            Text(
                channel.title,
                color = TextColor,
                fontSize = 18.sp,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                modifier = Modifier.weight(1f).padding(horizontal = 8.dp).basicMarquee(iterations = Int.MAX_VALUE, initialDelayMillis = MARQUEE_DELAY_MS),
            )
            val hasCatchUp = channel.archiveDays > 0u
            // Locks on a synced playlist are set on the Sync Hub.
            val hasLock = !store.activeIsSynced()
            // The first button comes first from the list, and Left from it goes back to this channel.
            val first = Modifier.focusRequester(actionsFocus).focusProperties { left = channelFocus() }
            if (hasCatchUp) {
                MarkButton("Catch Up", modifier = first, asset = "Catchup") { onArchive(channel) }
            }
            if (hasLock) MarkButton(if (itemLocked) "Unlock" else "Lock", itemLocked, if (hasCatchUp) Modifier else first) {
                val toggle = {
                    itemLocked = store.toggleItemLock(channel.id)
                    onListChanged()
                }
                if (store.parentalStatus().blocking) askPin { open -> if (open) toggle() } else toggle()
            }
            MarkButton(if (favorite) "Unfavourite" else "Favourite", favorite, if (hasCatchUp || hasLock) Modifier else first, "Favorites") {
                favorite = store.toggleFavorite(channel)
                ProfileNudge.changed()
                onListChanged()
            }
        }
        Spacer(Modifier.height(8.dp))
        val now = System.currentTimeMillis() / 1000
        val onNow = programmes.firstOrNull { it.start <= now && now < it.stop }
        val upcoming = programmes.filter { it.start > now }.take(3)
        if (onNow == null && upcoming.isEmpty()) {
            Note(if (settled == null) "" else "No program information")
        }
        onNow?.let { GuideRow(timeLabel(it.start, time24h), it.title, it.description, current = true) }
        upcoming.forEach { GuideRow(timeLabel(it.start, time24h), it.title, "", current = false) }
    }
}

/** One row of the guide table, with the time and the listing in their own columns. */
@Composable
internal fun GuideRow(time: String, title: String, description: String, current: Boolean) {
    Row(
        Modifier
            .fillMaxWidth()
            .background(if (current) SurfaceRaised else Color.Transparent, RoundedCornerShape(4.dp))
            .padding(horizontal = 8.dp, vertical = 3.dp),
    ) {
        Text(time, fontSize = 14.sp, color = if (current) TextColor else Muted, maxLines = 1, modifier = Modifier.width(GUIDE_TIME_WIDTH))
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 14.sp, color = if (current) TextColor else Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (description.isNotEmpty()) {
                Text(description, fontSize = 12.sp, lineHeight = WrappedLines, color = Muted, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

internal fun timeLabel(seconds: Long, time24h: Boolean): String =
    java.text.SimpleDateFormat(if (time24h) "HH:mm" else "h:mm a", java.util.Locale.getDefault()).format(java.util.Date(seconds * 1000))

internal fun dayLabel(seconds: Long): String =
    java.text.SimpleDateFormat("EEE d MMM", java.util.Locale.getDefault()).format(java.util.Date(seconds * 1000))
