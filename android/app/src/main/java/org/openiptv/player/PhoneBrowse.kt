package org.openiptv.player

import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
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

/** How small a poster may get before the grid takes one fewer a row. Three fit an ordinary phone. */
internal val PHONE_POSTER_WIDTH = 104.dp
/** Rows a thumb can hit. */
private val PHONE_ROW_HEIGHT = 48.dp

/**
 * A section on a phone, upright, over the same lists as the TV's: the sections along the top, one
 * button for the category, and the titles below. In Live TV the picture sits above the channels.
 * A tap on a channel shows it there, and a tap on the picture, or on the channel again, fills the
 * screen.
 */
@Composable
internal fun PhoneBrowse(
    store: PlaylistStore,
    kind: Kind,
    state: BrowseState,
    search: TitleSearch,
    time24h: Boolean,
    asList: Boolean,
    onToggleList: () -> Unit,
    order: TitleOrder,
    onOrder: (TitleOrder) -> Unit,
    onRetry: () -> Unit,
    onChanged: () -> Unit,
    onSection: (Kind) -> Unit,
    onSettings: () -> Unit,
    onPlaylists: () -> Unit,
    onHome: () -> Unit,
    onOpen: (Item) -> Unit,
    onArchive: (Item) -> Unit,
    onGuide: (String, List<Item>, Int) -> Unit,
    askPin: ((Boolean) -> Unit) -> Unit,
) {
    var picking by remember { mutableStateOf(false) }
    val titleFocus = remember { FocusRequester() }
    val query = search.query
    val finding = state.find.trim().takeIf { kind != Kind.LIVE && it.isNotEmpty() }
    // As on the TV: Favourites and Recently Viewed keep their own order.
    val savedList = state.titlesOf?.id == FAVOURITES_ID || state.titlesOf?.id == RECENT_ID
    val ordered = remember(state.titles, order, savedList) {
        if (kind == Kind.LIVE || savedList) state.titles else orderTitles(state.titles, order)
    }
    val found = if (finding == null) ordered else ordered.matching(finding)
    // The Genre choice, as on the TV (#78).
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
    val favourites = state.titlesOf?.id == FAVOURITES_ID && finding == null
    val move: ((Item, MoveStep) -> Unit)? = if (favourites) {
        { item, step ->
            store.moveFavorite(kind, item.id, step)
            onChanged()
        }
    } else null
    val recent = state.titlesOf?.id == RECENT_ID

    Screen {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            modifier = Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp),
        ) {
            BackArrow(onClick = onHome)
            // The three share what the buttons leave, so they fit a narrow phone without scrolling.
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp), modifier = Modifier.weight(1f)) {
                Kind.entries.forEach { section ->
                    SectionTab(sectionLabel(section), section == kind, Modifier.weight(1f)) { if (section != kind) onSection(section) }
                }
            }
            PhoneMenu(onPlaylists = onPlaylists, onSettings = onSettings)
        }
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 8.dp),
        ) {
            CategoryButton(state.category, state.found[state.category?.id], Modifier.weight(1f)) { picking = true }
            // Beside the category on a phone, where the row under it has no room (#78).
            if (genres.names.isNotEmpty() || genre != null) {
                GenreSelect(genres, genre, Modifier.widthIn(max = 150.dp), height = 40.dp) { state.genre = it }
            }
            // Movies and Series have Find below instead.
            if (kind == Kind.LIVE) {
                SearchField("Search", search.draft, { search.draft = it }, Modifier.weight(1f), onDone = search::apply)
            }
        }
        if (kind != Kind.LIVE) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, bottom = 8.dp),
            ) {
                ViewToggle(asList, onToggleList)
                if (!savedList) PhoneOrderButton(order, onOrder)
                SearchField(if (kind == Kind.MOVIE) "Find a Movie" else "Find a Series", state.find, { text ->
                    state.find = text
                    // Typing here ends a search begun on Home, and looks only in the category on screen.
                    if (search.query.isNotEmpty()) search.clear()
                }, Modifier.weight(1f))
            }
        }
        Column(Modifier.weight(1f).fillMaxWidth()) {
            if (status != null) {
                Note(status, if (state.problem != null) Problem else Muted, Modifier.padding(16.dp), maxLines = 4)
                if (state.problem != null) ActionButton("Try again", modifier = Modifier.padding(horizontal = 16.dp), onClick = onRetry)
                return@Column
            }
            if (query.isNotEmpty() && state.titles.size.toUInt() >= store.searchLimit()) {
                Note(tf("Showing the first {count}. Choose a category or search for more words to narrow it.", "count" to state.titles.size), Muted, Modifier.padding(horizontal = 14.dp, vertical = 4.dp))
            }
            val clearRecent: (@Composable () -> Unit)? = if (recent) {
                {
                    ClearRecentBar(onDone = {}) {
                        store.clearRecent(kind)
                        onChanged()
                    }
                }
            } else null
            if (kind == Kind.LIVE) {
                PhoneLivePane(store, state, time24h, askPin, onArchive, move, clearRecent, onChanged) {
                    onGuide(state.titlesOf?.name ?: "Live TV", state.titles, state.titles.indexOfFirst { it.id == state.channel?.id }.coerceAtLeast(0))
                }
            } else {
                clearRecent?.invoke()
                if (favourites && !asList && shown.size > 1) {
                    Note("Switch to rows with the button above to reorder favourites.", Muted, Modifier.padding(horizontal = 14.dp, vertical = 4.dp))
                }
                key(state.titlesOf, asList, finding, genre) {
                    val open = { index: Int, item: Item ->
                        state.returnToTitle = index
                        onOpen(item)
                    }
                    if (asList) {
                        PosterRows(shown, state.rows, titleFocus, null, null, open, move)
                    } else {
                        PosterGrid(shown, state.grid, titleFocus, null, null, open, GridCells.Adaptive(PHONE_POSTER_WIDTH))
                    }
                }
            }
        }
    }
    if (picking) {
        CategoryPicker(state, onPick = { category ->
            state.category = category
            picking = false
        }) { picking = false }
    }
}

/** A section's name along the top. Narrower than a TV's pill, so the three fit beside the buttons. */
@Composable
private fun SectionTab(label: String, selected: Boolean, modifier: Modifier, onClick: () -> Unit) {
    FocusCard(
        onClick = onClick,
        modifier = modifier.height(36.dp),
        shape = RoundedCornerShape(18.dp),
        container = if (selected) Teal else SurfaceColor,
        focused = if (selected) TealFocused else SurfaceColor,
    ) {
        Text(label, color = Color.White, fontSize = 14.sp, maxLines = 1, softWrap = false, modifier = Modifier.align(Alignment.Center))
    }
}

/** The category on screen. A tap opens the list of them. */
@Composable
internal fun CategoryButton(category: Category?, count: Int?, modifier: Modifier, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.height(40.dp), shape = RoundedCornerShape(8.dp), container = SurfaceRaised, edge = SelectedEdge) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
            Text(category?.name ?: "Categories", fontSize = 15.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            if (category?.locked == true) LockMark()
            if (count != null) Text("$count", fontSize = 12.sp, color = Muted, modifier = Modifier.padding(start = 6.dp))
            Text("▾", fontSize = 15.sp, color = Color.White, modifier = Modifier.padding(start = 8.dp))
        }
    }
}

/** Every category of the section, over the whole screen, narrowed by Search Category as the viewer types. */
@Composable
private fun CategoryPicker(state: BrowseState, onPick: (Category) -> Unit, onClose: () -> Unit) {
    val rows = state.railRows()
    ChoiceList(
        rows,
        state.category?.id,
        { state.found[it.id] },
        onPick,
        onClose,
        search = { SearchField("Search Category", state.railFilter, { state.railFilter = it }, Modifier.padding(horizontal = 10.dp).fillMaxWidth()) },
        none = if (rows.isEmpty() && state.categories.isNotEmpty()) "No category matches." else null,
    )
}

/**
 * A phone's list of categories over the whole screen, opened from `CategoryButton`: a section's
 * categories, or Favourites' sections (#97), so every screen chooses the same way.
 */
@Composable
internal fun ChoiceList(
    rows: List<Category>,
    selectedId: String?,
    count: (Category) -> Int?,
    onPick: (Category) -> Unit,
    onClose: () -> Unit,
    search: (@Composable () -> Unit)? = null,
    none: String? = null,
) {
    Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.fillMaxSize().background(Panel)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 6.dp),
            ) {
                BackArrow(onClick = onClose)
                Text("Categories", fontSize = 17.sp, color = TextColor)
            }
            search?.invoke()
            if (none != null) Note(none, Muted, Modifier.padding(16.dp))
            // Opens on the category in use.
            val list = rememberLazyListState(initialFirstVisibleItemIndex = rows.indexOfFirst { it.id == selectedId }.coerceAtLeast(0))
            LazyColumn(
                state = list,
                verticalArrangement = Arrangement.spacedBy(6.dp),
                contentPadding = PaddingValues(10.dp),
                modifier = Modifier.weight(1f).fillMaxWidth(),
            ) {
                itemsIndexed(rows, key = { _, category -> category.id }) { _, category ->
                    CategoryRow(category, selectedId == category.id, count(category), Modifier, PHONE_ROW_HEIGHT) { onPick(category) }
                }
            }
        }
    }
}

/** The order of Movies' and Series' titles. A tap shows the choices beneath it. */
@Composable
private fun PhoneOrderButton(order: TitleOrder, onOrder: (TitleOrder) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        OrderButton(titleOrderLabel(order), open) { open = !open }
        if (open) {
            Popup(
                alignment = Alignment.TopStart,
                offset = IntOffset(0, with(LocalDensity.current) { 42.dp.roundToPx() }),
                onDismissRequest = { open = false },
                properties = PopupProperties(focusable = true),
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    modifier = Modifier.width(160.dp).background(Panel, RoundedCornerShape(8.dp)).border(1.dp, CardEdge, RoundedCornerShape(8.dp)).padding(4.dp),
                ) {
                    titleOrders().forEach { choice ->
                        FocusCard(
                            onClick = {
                                open = false
                                onOrder(choice)
                            },
                            modifier = Modifier.fillMaxWidth().height(44.dp),
                            shape = RoundedCornerShape(6.dp),
                            container = if (choice == order) Teal else Panel,
                            edge = Panel,
                        ) {
                            Text(titleOrderLabel(choice), fontSize = 15.sp, color = Color.White, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                        }
                    }
                }
            }
        }
    }
}

/**
 * Live TV on a phone: the picture across the top, the channel's name and buttons, what is on now
 * and next, then the channels. A tapped channel shows at once. A category's first channel waits
 * as on every platform, so trying categories opens no streams.
 */
@Composable
private fun PhoneLivePane(
    store: PlaylistStore,
    state: BrowseState,
    time24h: Boolean,
    askPin: ((Boolean) -> Unit) -> Unit,
    onArchive: (Item) -> Unit,
    onMove: ((Item, MoveStep) -> Unit)?,
    header: (@Composable () -> Unit)?,
    onListChanged: () -> Unit,
    onGuide: () -> Unit,
) {
    val context = LocalContext.current
    val previewed = state.channel ?: state.titles.first()
    val chosen = state.channel != null
    val playFullScreen = { channel: Item ->
        val play = {
            state.backToChannel = true
            playTitle(context, channel, continueLive = true, channels = state.titles)
        }
        if (channel.blocked) askPin { open -> if (open) play() } else play()
    }
    var settled by remember { mutableStateOf<Item?>(null) }
    var programmes by remember { mutableStateOf<List<Programme>>(emptyList()) }
    LaunchedEffect(previewed.id, chosen) {
        // Already showing, so a category that starts with it must not restart it.
        if (settled?.id == previewed.id) return@LaunchedEffect
        settled = null
        if (!chosen) delay(CATEGORY_PREVIEW_MS)
        settled = previewed
    }
    // The guide follows the channel showing, so tapping a channel the category started by itself
    // does not drop its guide while it loads.
    LaunchedEffect(settled?.id) {
        programmes = emptyList()
        val showing = settled ?: return@LaunchedEffect
        programmes = try {
            withContext(Dispatchers.IO) { store.programmes(showing) }
        } catch (_: PlaylistException) {
            emptyList()
        }
    }
    // The full-screen player may have changed channel, and hands back the one it ended on.
    val returned = resumeCount()
    LaunchedEffect(returned) {
        if (!state.backToChannel) return@LaunchedEffect
        state.backToChannel = false
        val app = context.openIptvApp()
        app.switchedTo?.let { switched -> state.titles.firstOrNull { it.id == switched.id }?.let { state.channel = it } }
        app.switchedTo = null
    }
    var favorite by remember(previewed.id) { mutableStateOf(store.isFavorite(previewed.id)) }
    var itemLocked by remember(previewed.id) { mutableStateOf(store.isItemLocked(previewed.id)) }
    // The favourite whose reorder buttons are open, if any.
    var reordering by remember { mutableStateOf<String?>(null) }
    val keys = remember(state.titles) {
        val seen = HashMap<String, Int>()
        state.titles.map { item -> val n = seen.merge(item.id, 1, Int::plus)!!; if (n == 1) item.id else "${item.id}#$n" }
    }

    Column(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxWidth().aspectRatio(16f / 9f).background(Color.Black)) {
            val showing = settled
            if (showing != null && !showing.blocked) {
                LivePreview(showing.playUrl, showing.title, showing.userAgent, showing.referrer, Modifier.fillMaxSize())
            }
            if (previewed.blocked) Note("This channel is locked.", Muted, Modifier.align(Alignment.Center))
            Box(Modifier.matchParentSize().clickable { playFullScreen(previewed) })
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 10.dp, top = 8.dp, bottom = 4.dp),
        ) {
            Text(
                previewed.title,
                color = TextColor,
                fontSize = 16.sp,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                modifier = Modifier.weight(1f).basicMarquee(iterations = Int.MAX_VALUE, initialDelayMillis = MARQUEE_DELAY_MS),
            )
            if (previewed.archiveDays > 0u) MarkButton("Catch Up", asset = "Catchup") { onArchive(previewed) }
            // Locks on a synced playlist are set on the Sync Hub.
            if (!store.activeIsSynced()) MarkButton(if (itemLocked) "Unlock" else "Lock", itemLocked) {
                val toggle = {
                    itemLocked = store.toggleItemLock(previewed.id)
                    onListChanged()
                }
                if (store.parentalStatus().blocking) askPin { open -> if (open) toggle() } else toggle()
            }
            MarkButton(if (favorite) "Unfavourite" else "Favourite", favorite, asset = "Favorites") {
                favorite = store.toggleFavorite(previewed)
                ProfileNudge.changed()
                onListChanged()
            }
        }
        val now = System.currentTimeMillis() / 1000
        val onNow = programmes.firstOrNull { it.start <= now && now < it.stop }
        val next = programmes.firstOrNull { it.start > now }
        Column(Modifier.padding(horizontal = 4.dp)) {
            if (onNow == null && next == null) {
                Note(if (settled == null) "" else "No program information", Muted, Modifier.padding(horizontal = 8.dp))
            }
            onNow?.let { GuideRow(timeLabel(it.start, time24h), it.title, "", current = true) }
            next?.let { GuideRow(timeLabel(it.start, time24h), it.title, "", current = false) }
        }
        FocusCard(
            onClick = onGuide,
            modifier = Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp).fillMaxWidth().height(40.dp),
            shape = RoundedCornerShape(8.dp),
            container = SurfaceColor,
        ) {
            Text("TV Guide", color = Color.White, fontSize = 15.sp, modifier = Modifier.align(Alignment.Center))
        }
        header?.invoke()
        key(state.titlesOf) {
            LazyColumn(
                state = state.channelList,
                verticalArrangement = Arrangement.spacedBy(2.dp),
                contentPadding = PaddingValues(8.dp),
                modifier = Modifier.fillMaxWidth().weight(1f),
            ) {
                itemsIndexed(state.titles, key = { index, _ -> "${state.titlesOf?.id}|${keys.getOrElse(index) { "$index" }}" }) { index, channel ->
                    val handle = remember { FocusRequester() }
                    val rowFocus = remember { FocusRequester() }
                    Box {
                        ChannelRow(
                            number = index + 1,
                            channel = channel,
                            current = previewed.id == channel.id,
                            reserveEnd = onMove != null,
                            height = PHONE_ROW_HEIGHT,
                            modifier = Modifier.fillMaxWidth(),
                            onClick = { if (state.channel?.id != channel.id) state.channel = channel else playFullScreen(channel) },
                        )
                        if (onMove != null) {
                            ReorderSlot(index, state.titles.lastIndex, reordering == channel.id, { open -> reordering = if (open) channel.id else null }, handle, null, rowFocus) { step -> onMove(channel, step) }
                        }
                    }
                }
            }
        }
    }
}
