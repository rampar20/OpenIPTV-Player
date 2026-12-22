package org.openiptv.player

import kotlinx.coroutines.delay
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import uniffi.openiptv_mobile.versionLabel
import uniffi.openiptv_mobile.episodeLabel
import uniffi.openiptv_mobile.DateStyle
import uniffi.openiptv_mobile.formatDate
import androidx.compose.foundation.layout.Arrangement
import uniffi.openiptv_mobile.Episode
import uniffi.openiptv_mobile.Fact
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.ui.window.PopupProperties
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.geometry.Offset
import androidx.compose.runtime.key
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.activity.compose.BackHandler
import coil.compose.AsyncImage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.Category
import uniffi.openiptv_mobile.CastMember
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.MovieDetails
import uniffi.openiptv_mobile.PlaylistException
import uniffi.openiptv_mobile.PlaylistFields
import uniffi.openiptv_mobile.PlaylistInfo
import uniffi.openiptv_mobile.PlaylistUse
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.layout.widthIn
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.Programme
import uniffi.openiptv_mobile.ResumeRow
import uniffi.openiptv_mobile.Season
import uniffi.openiptv_mobile.AudioLanguage
import uniffi.openiptv_mobile.SectionFound
import uniffi.openiptv_mobile.SeriesDetails

/**
 * The text in the search boxes on Home and in the sections. `query` is what was last searched for,
 * and while it is set, Home lists the sections holding it and a section shows only what matches.
 */
internal class TitleSearch {
    var draft by mutableStateOf("")
    var query by mutableStateOf("")
    /** What Home's list shows, kept so that coming back from a section finds it already there. */
    var found by mutableStateOf<List<SectionFound>?>(null)
    var foundFor: String? = null
    /** The viewer went from the box to its × (#93), so the results do not take focus this time. */
    var stayOnBox = false
    /** The new Home's search page is open, kept here so it is still open after a details page. */
    var pageOpen by mutableStateOf(false)
    /** The search page's titles per section, and what they were found for. */
    var titles by mutableStateOf<List<Pair<Kind, List<Item>>>?>(null)
    var titlesFor: String? = null

    fun apply() {
        draft = draft.trim()
        query = draft
    }

    fun clear() {
        draft = ""
        query = ""
        found = null
        foundFor = null
        titles = null
        titlesFor = null
    }
}

/** The sections holding what was searched for, under the search box. */
@Composable
internal fun FoundSections(found: List<SectionFound>?, problem: String?, query: String, focus: FocusMemory, onRetry: () -> Unit, onOpen: (Kind) -> Unit, modifier: Modifier) {
    Column(
        verticalArrangement = Arrangement.spacedBy(4.dp),
        modifier = modifier.background(Panel, RoundedCornerShape(10.dp)).border(1.dp, CardEdge, RoundedCornerShape(10.dp)).padding(6.dp),
    ) {
        when {
            problem != null -> {
                Note(problem, Problem, Modifier.padding(8.dp))
                ActionButton("Try again", modifier = Modifier.fillMaxWidth().remembered(focus, "found-retry"), onClick = onRetry)
            }
            found == null -> Note("Searching. The first search of a large playlist takes a little while.", Muted, Modifier.padding(8.dp))
            found.isEmpty() -> Note(tf("Nothing matches \"{query}\".", "query" to query), Muted, Modifier.padding(8.dp))
            else -> found.forEach { section ->
                FocusCard(
                    onClick = { onOpen(section.kind) },
                    modifier = Modifier.fillMaxWidth().height(40.dp).remembered(focus, foundKey(section.kind)),
                    shape = RoundedCornerShape(6.dp),
                    container = Panel,
                    edge = Panel,
                    focusScale = 1.01f,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                        modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp),
                    ) {
                        AssetIcon(sectionLabel(section.kind), 20.dp, Color.White)
                        Text(sectionLabel(section.kind), fontSize = 15.sp, color = TextColor, modifier = Modifier.weight(1f))
                        Text("${section.count}", fontSize = 13.sp, color = Muted)
                    }
                }
            }
        }
    }
}

private fun foundKey(kind: Kind) = "found-$kind"

/** The home screen, laid out like the desktop's. */
/** Home asks once a launch, while only the demo playlist is saved, whether to add one (#75). */
internal object FirstPlaylist {
    var asked = false
}

@Composable
internal fun FirstPlaylistDialog(onYes: () -> Unit, onNo: () -> Unit) {
    val yes = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        yes.tryFocus()
    }
    Dialog(onDismissRequest = onNo, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier.padding(16.dp).widthIn(max = 520.dp).fillMaxWidth()
                .background(HomeCard, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Text("Add a Playlist", color = TextColor, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines)
            Spacer(Modifier.height(6.dp))
            Text("Only the demo playlist is here. Would you like to add your own playlist?", color = Muted, fontSize = 15.sp, lineHeight = WrappedLines)
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.align(Alignment.End)) {
                ActionButton("Yes", Tone.Primary, Modifier.focusRequester(yes), onClick = onYes)
                ActionButton("No", onClick = onNo)
            }
        }
    }
}

/** Back on Home, on a TV: whether to close the app for good, rather than leave it running (#95). */
@Composable
internal fun QuitDialog(onQuit: () -> Unit, onStay: () -> Unit) {
    val cancel = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        cancel.tryFocus()
    }
    Dialog(onDismissRequest = onStay, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier.padding(16.dp).widthIn(max = 520.dp).fillMaxWidth()
                .background(HomeCard, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Text("Are you sure you want to quit?", color = TextColor, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines)
            Spacer(Modifier.height(6.dp))
            Text("OpenIPTV closes completely, and starts from the beginning next time.", color = Muted, fontSize = 15.sp, lineHeight = WrappedLines)
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.align(Alignment.End)) {
                ActionButton("Quit", Tone.Primary, onClick = onQuit)
                ActionButton("Cancel", modifier = Modifier.focusRequester(cancel), onClick = onStay)
            }
        }
    }
}

/**
 * "Are you still watching?" (#95), counting down a minute. Yes, or Back, which only someone
 * watching presses, keeps playing; the time running out closes the app.
 */
@Composable
internal fun StillWatchingPrompt(onYes: () -> Unit, onTimeUp: () -> Unit) {
    val yes = remember { FocusRequester() }
    var seconds by remember { mutableIntStateOf(StillWatching.ANSWER_SECONDS) }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        yes.tryFocus()
        while (seconds > 0) {
            delay(1_000)
            seconds -= 1
        }
        onTimeUp()
    }
    Dialog(onDismissRequest = onYes, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier.padding(16.dp).widthIn(max = 520.dp).fillMaxWidth()
                .background(HomeCard, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Text("Are you still watching?", color = TextColor, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines)
            Spacer(Modifier.height(6.dp))
            Text(tf("OpenIPTV closes in {seconds} seconds.", "seconds" to seconds), color = Muted, fontSize = 15.sp, lineHeight = WrappedLines)
            Spacer(Modifier.height(16.dp))
            ActionButton("Yes", Tone.Primary, Modifier.focusRequester(yes).align(Alignment.End), onClick = onYes)
        }
    }
}

@Composable
internal fun HomeScreen(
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
    onFound: (Kind) -> Unit,
    onSettings: () -> Unit,
    onPlaylists: () -> Unit,
    onCatchUp: () -> Unit,
    onFavourites: () -> Unit,
    onUpdate: () -> Unit,
) {
    val searching = search.query.isNotEmpty()
    // Whether Catch Up's Continue Watching holds anything, read again each time Home comes back.
    // A star on the Catch Up bar says so (#33). The TV archive does not count.
    val returned = resumeCount()
    var resumable by remember { mutableStateOf(false) }
    LaunchedEffect(ready, returned) {
        resumable = ready && withContext(Dispatchers.IO) { runCatching { store.resumeRows() }.getOrDefault(emptyList()) }.isNotEmpty()
    }
    var problem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableStateOf(0) }
    RestoreFocus(focus, if (searching) "search" else "live")
    BackHandler(enabled = searching) {
        search.clear()
        focus.last = "search"
        focus.of("search").tryFocus()
    }
    LaunchedEffect(search.query, attempt) {
        problem = null
        if (!searching) {
            store.endSearch()
            return@LaunchedEffect
        }
        val query = search.query
        val fresh = search.foundFor != query
        if (fresh) search.found = null
        try {
            // Asked again on coming back too, since settings may have hidden a category meanwhile.
            val found = withContext(Dispatchers.IO) { store.searchSections(query) }.filter { it.count > 0u }
            search.found = found
            search.foundFor = query
            withFrameNanos {}
            // Straight to the list, so the next press of OK opens a section.
            if (fresh && !search.stayOnBox) found.firstOrNull()?.let { focus.of(foundKey(it.kind)).tryFocus() }
            search.stayOnBox = false
        } catch (error: PlaylistException) {
            problem = tf("Could not search: {message}", "message" to error.message)
        }
    }
    if (isPhone()) {
        PhoneHome(
            search, focus, status, statusIsProblem, ready, resumable, problem,
            onRetry, { attempt += 1 }, onSection, onFound, onSettings, onPlaylists, onCatchUp, onFavourites, onUpdate,
        )
        return
    }
    // The list stands over Home, so while it is open a remote can only reach it and the search box.
    val behind = Modifier.focusProperties { canFocus = !searching }
    Box(Modifier.fillMaxSize()) {
    Screen {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.fillMaxWidth().height(84.dp).padding(horizontal = 32.dp),
        ) {
            AssetIcon("OpenIPTV_logo", 64.dp, width = 150.dp)
            Spacer(Modifier.weight(1f))
            SearchField("Search", search.draft, { search.draft = it }, Modifier.width(280.dp).remembered(focus, "search"), enabled = ready, onDone = search::apply, onToClear = { search.stayOnBox = true })
            RoundIcon(glyph = "⚙", modifier = behind.remembered(focus, "settings"), onClick = onSettings)
            // The Sync Hub's profile open now. Pressing it shows the profile list again.
            LocalProfileBadge.current?.let { ProfileButton(it, behind.remembered(focus, "profile")) }
        }
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
        Spacer(Modifier.weight(1f))
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), modifier = Modifier.fillMaxWidth().height(280.dp).padding(horizontal = 64.dp)) {
            HomeCardTile("LiveTV", "LiveTV", behind.weight(1f).fillMaxHeight().remembered(focus, "live")) { if (ready) onSection(Kind.LIVE) }
            Column(Modifier.weight(2f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp), modifier = Modifier.weight(1f).fillMaxWidth()) {
                    HomeCardTile("Movies", "Movies", behind.weight(1f).fillMaxHeight().remembered(focus, "movies")) { if (ready) onSection(Kind.MOVIE) }
                    HomeCardTile("Series", "Series", behind.weight(1f).fillMaxHeight().remembered(focus, "series")) { if (ready) onSection(Kind.SERIES) }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(16.dp), modifier = Modifier.height(50.dp).fillMaxWidth()) {
                    HomeBar("Playlist", "Playlists", behind.weight(1f).remembered(focus, "playlists"), onClick = onPlaylists)
                    HomeBar("Catchup", "Catch Up", behind.weight(1f).remembered(focus, "catchup"), star = resumable) { if (ready) onCatchUp() }
                    HomeBar("Favorites", "Favourites", behind.weight(1f).remembered(focus, "favourites")) { if (ready) onFavourites() }
                }
            }
        }
        Spacer(Modifier.weight(1f))
        Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.fillMaxWidth().padding(bottom = 18.dp)) {
            if (status != null) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Note(status, if (statusIsProblem) Problem else Muted, maxLines = 1)
                    if (statusIsProblem) ActionButton("Try again", modifier = behind, onClick = onRetry)
                }
                Spacer(Modifier.height(4.dp))
            }
            val preferences = store.preferences()
            HomeFooter(playlistName, expires, preferences.time24h, preferences.dateStyle) {
                UpdateButton(behind.remembered(focus, "update"), onUpdate)
            }
        }
    }
    if (searching) {
        FoundSections(
            search.found,
            problem,
            search.query,
            focus,
            onRetry = { attempt += 1 },
            onOpen = onFound,
            modifier = Modifier.align(Alignment.TopEnd).padding(top = 80.dp, end = 124.dp).width(280.dp),
        )
    }
    }
}

/**
 * Home on a phone, upright: the logo and buttons, the search box, Live TV across, Movies and
 * Series side by side, then Playlists, Catch Up, and Favourites, one a row.
 */
@Composable
private fun PhoneHome(
    search: TitleSearch,
    focus: FocusMemory,
    status: String?,
    statusIsProblem: Boolean,
    ready: Boolean,
    resumable: Boolean,
    problem: String?,
    onRetry: () -> Unit,
    onSearchRetry: () -> Unit,
    onSection: (Kind) -> Unit,
    onFound: (Kind) -> Unit,
    onSettings: () -> Unit,
    onPlaylists: () -> Unit,
    onCatchUp: () -> Unit,
    onFavourites: () -> Unit,
    onUpdate: () -> Unit,
) {
    Screen {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 16.dp),
        ) {
            AssetIcon("OpenIPTV_logo", 44.dp, width = 104.dp)
            Spacer(Modifier.weight(1f))
            PhoneMenu(onPlaylists = onPlaylists, onSettings = onSettings)
        }
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
        Column(
            verticalArrangement = Arrangement.spacedBy(12.dp),
            modifier = Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
        ) {
            SearchField("Search", search.draft, { search.draft = it }, Modifier.fillMaxWidth(), enabled = ready, onDone = search::apply)
            if (search.query.isNotEmpty()) {
                FoundSections(search.found, problem, search.query, focus, onSearchRetry, onFound, Modifier.fillMaxWidth())
            }
            HomeCardTile("LiveTV", "LiveTV", Modifier.fillMaxWidth().height(150.dp)) { if (ready) onSection(Kind.LIVE) }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth().height(150.dp)) {
                HomeCardTile("Movies", "Movies", Modifier.weight(1f).fillMaxHeight()) { if (ready) onSection(Kind.MOVIE) }
                HomeCardTile("Series", "Series", Modifier.weight(1f).fillMaxHeight()) { if (ready) onSection(Kind.SERIES) }
            }
            HomeBar("Playlist", "Playlists", Modifier.fillMaxWidth().height(52.dp), onClick = onPlaylists)
            HomeBar("Catchup", "Catch Up", Modifier.fillMaxWidth().height(52.dp), star = resumable) { if (ready) onCatchUp() }
            HomeBar("Favorites", "Favourites", Modifier.fillMaxWidth().height(52.dp)) { if (ready) onFavourites() }
        }
        // Only the version at the bottom of a phone's Home, with any message centred above it (#44),
        // and a newer build's button between them, as on Settings (#73).
        Column(Modifier.fillMaxWidth().padding(bottom = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            if (status != null) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 12.dp),
                ) {
                    Text(
                        status,
                        fontSize = 14.sp,
                        lineHeight = WrappedLines,
                        color = if (statusIsProblem) Problem else Muted,
                        textAlign = TextAlign.Center,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (statusIsProblem) ActionButton("Try again", onClick = onRetry)
                }
            }
            UpdateButton(Modifier.padding(bottom = 8.dp), onUpdate)
            VersionLine(Modifier.fillMaxWidth().padding(horizontal = 16.dp))
        }
    }
}

/** The version, in Home's own type. */
@Composable
private fun VersionLine(modifier: Modifier) {
    val version = remember { versionLabel() }
    Text(version, fontFamily = HeavyFont, fontSize = 12.sp, color = Muted, textAlign = TextAlign.Center, modifier = modifier)
}

/** A newer build from the Sync Hub, above the version as on Settings (#73). It opens the Update page. */
@Composable
private fun UpdateButton(modifier: Modifier, onUpdate: () -> Unit) {
    Updates.offer?.let { offer -> ActionButton(tf("Update to {version}", "version" to offer.version), Tone.Primary, modifier, onUpdate) }
}

/**
 * Home's last two lines: the playlist and when it expires at the left, the version in the
 * middle level with the second line, and the time over the date at the right.
 */
@Composable
private fun HomeFooter(playlistName: String, expires: String, time24h: Boolean, dateStyle: DateStyle, update: @Composable () -> Unit) {
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            // To the start of the next minute, so the clock turns over with the device's own.
            delay(60_000L - now % 60_000L)
            now = System.currentTimeMillis()
        }
    }
    val clock = java.text.SimpleDateFormat(if (time24h) "HH:mm" else "h:mm a", java.util.Locale.getDefault()).format(java.util.Date(now))
    val date = java.util.Calendar.getInstance().apply { timeInMillis = now }.let { day ->
        formatDate(dateStyle, day.get(java.util.Calendar.YEAR), (day.get(java.util.Calendar.MONTH) + 1).toUInt(), day.get(java.util.Calendar.DAY_OF_MONTH).toUInt())
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 48.dp)) {
        Row(verticalAlignment = Alignment.Bottom, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                FooterLine("Active Playlist:", playlistName)
                FooterLine("Playlist Expires:", expires)
            }
            Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                update()
                VersionLine(Modifier.fillMaxWidth())
            }
            Column(horizontalAlignment = Alignment.End, modifier = Modifier.weight(1f)) {
                Text(clock, fontFamily = HeavyFont, fontSize = 12.sp, color = TextColor, maxLines = 1)
                Text(date, fontFamily = HeavyFont, fontSize = 12.sp, color = Teal, maxLines = 1)
            }
        }
    }
}

@Composable
internal fun FooterLine(label: String, value: String) {
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, fontFamily = HeavyFont, fontSize = 12.sp, color = TextColor, maxLines = 1)
        Text(value, fontFamily = HeavyFont, fontSize = 12.sp, color = Teal, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun HomeCardTile(icon: String, label: String, modifier: Modifier, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier, shape = RoundedCornerShape(16.dp)) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.align(Alignment.Center)) {
            AssetIcon(icon, 76.dp, Teal)
            Spacer(Modifier.height(10.dp))
            Text(label, fontFamily = HeavyFont, fontSize = 28.sp, color = Color.White)
        }
    }
}

@Composable
private fun HomeBar(icon: String, label: String, modifier: Modifier, star: Boolean = false, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.fillMaxHeight(), shape = RoundedCornerShape(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.align(Alignment.Center)) {
            AssetIcon(icon, 20.dp, Color.White)
            Text(label, fontFamily = HeavyFont, fontSize = 18.sp, color = Color.White)
        }
        // Something is waiting to be carried on.
        if (star) Text("★", fontSize = 16.sp, color = HomeStar, modifier = Modifier.align(Alignment.TopEnd).padding(top = 3.dp, end = 8.dp))
    }
}

/** The yellow of Catch Up's star. */
private val HomeStar = Color(0xFFF5C518)

/**
 * Movie and series details, laid out as on the desktop: the poster, then the title, genre, and
 * plot, one row of buttons, and for a series a row of episodes along the bottom.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun DetailScreen(store: PlaylistStore, item: Item, focus: FocusMemory, askPin: ((Boolean) -> Unit) -> Unit) {
    val context = LocalContext.current
    var details by remember { mutableStateOf<SeriesDetails?>(null) }
    var movie by remember { mutableStateOf<MovieDetails?>(null) }
    var seasonIndex by remember { mutableStateOf(0) }
    var episodeIndex by remember { mutableStateOf(0) }
    var problem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableStateOf(0) }
    var favorite by remember { mutableStateOf(store.isFavorite(item.id)) }
    var autoPlayNext by remember { mutableStateOf(store.autoPlayNext()) }
    var itemLocked by remember { mutableStateOf(store.isItemLocked(item.id)) }
    var unlocked by remember { mutableStateOf(!item.blocked) }
    var marks by remember { mutableStateOf(0) }
    val isSeries = item.kind == Kind.SERIES
    val art = LocalContext.current.openIptvApp().artwork[item.id]
    val poster = if (unlocked) art?.poster ?: item.poster else null
    // Read again whenever this screen comes back, since playing moves it.
    val returned = resumeCount()
    val resumeAt = remember(returned, marks) { store.resumePosition(item.id) }
    val seasons = details?.seasons.orEmpty()
    val season = seasons.getOrNull(seasonIndex)
    val episode = season?.episodes?.getOrNull(episodeIndex)
    val allEpisodes = remember(details) { seasons.flatMap { it.episodes } }
    // The episode tile with focus, whose plot shows in place of the series' (#43).
    var highlighted by remember { mutableStateOf<Episode?>(null) }
    // The window with everything about the title, from its text (#79).
    var showInfo by remember { mutableStateOf(false) }
    // Where the picked episode stopped, for Resume and Start Over as a movie has (#41).
    val episodeResumeAt = remember(returned, marks, episode) { episode?.let { store.resumePosition("${item.id}|${it.code}") } }
    // The languages this title's audio comes in, read again after playing, which finds them (#113).
    val audioLanguages = remember(returned) { store.audioLanguages(item.id) }
    var audioChoice by remember(returned) { mutableStateOf(store.audioChoice(item.id)) }
    // The poster's tick is the whole title's; a series page's Mark Watched is the season on screen's (#114).
    val titleWatched = remember(returned, marks, details) {
        store.isWatched(item.id, if (isSeries && allEpisodes.isNotEmpty()) allEpisodes.size.toUInt() else null)
    }
    val watched = remember(returned, marks, details, season) {
        if (isSeries && season != null) store.seasonWatched(item.id, season) else titleWatched
    }
    val guarded = { action: () -> Unit ->
        if (unlocked) {
            action()
        } else {
            askPin { open ->
                if (open) {
                    unlocked = true
                    action()
                }
            }
        }
    }
    // What started the last episode, and which it was, so that coming back from the player
    // focuses that button or tile again, or the next episode once that one was finished (#52).
    var startedFrom by remember { mutableStateOf<String?>(null) }
    var playedCode by remember { mutableStateOf<String?>(null) }
    val playEpisodeFrom = { chosen: Episode, startSeconds: Double, from: String ->
        val watchId = "${item.id}|${chosen.code}"
        guarded {
            startedFrom = from
            playedCode = chosen.code
            playTitle(context, item, url = chosen.playUrl, watchId = watchId, parentId = item.id, startSeconds = startSeconds, label = episodeLabel(item.title, chosen))
        }
    }
    val tileKey = { seasonNumber: Any, code: String -> "ep-$seasonNumber-$code" }

    RestoreFocus(focus, "play")
    LaunchedEffect(returned) {
        val from = startedFrom ?: return@LaunchedEffect
        val code = playedCode ?: return@LaunchedEffect
        val loaded = details ?: return@LaunchedEffect
        startedFrom = null
        // Finished: watched, and nothing to resume. Up next may have played on from it.
        val finished = withContext(Dispatchers.IO) { store.resumePosition("${item.id}|$code") == null && store.episodeWatched(item.id, code) }
        var wanted = from
        if (finished) {
            val spot = withContext(Dispatchers.IO) { store.firstUnfinished(item.id, loaded.seasons) }
            seasonIndex = spot.season.toInt()
            episodeIndex = spot.episode.toInt()
            val next = loaded.seasons.getOrNull(seasonIndex)?.let { season -> season.episodes.getOrNull(episodeIndex)?.let { tileKey(season.number, it.code) } }
            // A tile hands focus to the next one; a button stays, now naming the next episode.
            wanted = if (from.startsWith("ep-")) next ?: "play" else "play"
        }
        // The row may first have to bring the tile into view.
        repeat(6) {
            withFrameNanos {}
            if (it >= 1 && focus.of(wanted).tryFocus()) return@LaunchedEffect
        }
        focus.of("play").tryFocus()
    }
    // TMDB's cast and pictures, asked for once the panel has answered, with the panel's id for
    // the title when it gives one. Without it, TMDB is searched by the title.
    val askTmdb: suspend (ULong?) -> Unit = { tmdbId ->
        withContext(Dispatchers.IO) { store.requestArtwork(item.id, item.title, item.kind, true, tmdbId) }
    }
    // A movie's plot and backdrop come from its panel. Without them the page is only plainer.
    LaunchedEffect(unlocked) {
        if (isSeries || !unlocked) return@LaunchedEffect
        movie = withContext(Dispatchers.IO) { runCatching { store.movie(item) }.getOrNull() }
        askTmdb(movie?.tmdbId)
    }
    LaunchedEffect(attempt, unlocked) {
        if (!isSeries || !unlocked) return@LaunchedEffect
        problem = null
        try {
            val loaded = withContext(Dispatchers.IO) { store.series(item) }
            // The first episode not watched to the end, as on the desktop: one stopped part way, or
            // not started. It is picked before the episodes show, so their row opens on it (#52).
            val spot = withContext(Dispatchers.IO) { store.firstUnfinished(item.id, loaded.seasons) }
            seasonIndex = spot.season.toInt()
            episodeIndex = spot.episode.toInt()
            details = loaded
            askTmdb(loaded.tmdbId)
            if (loaded.seasons.isEmpty()) problem = "This series has no episodes yet."
        } catch (error: PlaylistException) {
            problem = tf("Could not load episodes: {message}", "message" to error.message)
            askTmdb(null)
        }
    }

    val seriesPlot = (details?.plot ?: movie?.plot)?.takeIf { it.isNotEmpty() } ?: art?.overview?.takeIf { unlocked && it.isNotEmpty() }
    // While an episode tile has focus, its own information takes the series' place.
    val plot = highlighted?.let { shown ->
        val name = shown.title.takeIf { it.isNotEmpty() && it != shown.code }?.let { "${shown.code} - $it" } ?: shown.code
        "$name\n${shown.plot.ifEmpty { "No description for this episode." }}"
    } ?: seriesPlot
    // The title's own genres when known (#78), else the category it is listed in.
    val genres = (details?.genres ?: movie?.genres)?.takeIf { it.isNotEmpty() }
        ?: remember(item.id) { store.titleGenres(item) }.takeIf { it.isNotEmpty() }
    val genreLine = genres?.joinToString(", ") ?: item.group
    // What the information window lists (#79): the panel's lines, with the genres and TMDB's
    // cast when the panel gives none.
    val infoFacts = buildList {
        val panel = details?.facts ?: movie?.facts.orEmpty()
        if (panel.none { it.label == "Genre" }) add(Fact("Genre", genreLine))
        addAll(panel)
        val names = art?.cast.orEmpty().map { it.name }
        if (panel.none { it.label == "Cast" } && names.isNotEmpty()) add(Fact("Cast", names.joinToString(", ")))
    }
    // The text answers OK or a tap, opening that window.
    val plotCard = @Composable { text: String?, lines: Int ->
        FocusCard(
            onClick = { showInfo = true },
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(8.dp),
            container = Color.Transparent,
            focused = SurfaceRaised,
            edge = Color.Transparent,
            focusScale = 1f,
        ) {
            Column(Modifier.padding(horizontal = 8.dp, vertical = 6.dp)) {
                text?.let { Text(it, fontSize = 15.sp, lineHeight = WrappedLines, color = TextColor, maxLines = lines, overflow = TextOverflow.Ellipsis) }
                Text("More Information", fontSize = 13.sp, color = Teal, modifier = Modifier.padding(top = 4.dp))
            }
        }
    }
    if (showInfo) {
        TitleInfoDialog(item.title, infoFacts, seriesPlot ?: "No description for this title.") { showInfo = false }
    }
    val posterBox = @Composable { modifier: Modifier ->
        Box(modifier.aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp))) {
            PosterArt(item.kind, poster, Modifier.fillMaxSize(), iconSize = 76.dp)
            if (item.locked) PosterLockMark(Modifier.align(Alignment.TopEnd).padding(6.dp))
            if (titleWatched) WatchedMark(Modifier.align(Alignment.BottomEnd).padding(8.dp))
            if (!isSeries && resumeAt != null) ContinueLabel(Modifier.align(Alignment.BottomStart).padding(6.dp))
        }
    }
    // Round buttons whose words slide out on the one in use (#66).
    val reveal = rememberRevealGroup()
    val buttons = @Composable {
        // One Play button whose word changes, so focus stays on it when coming back from the
        // player. Restart beside it while the title or episode is part way through.
        if (isSeries) {
            RevealButton(
                "play",
                episode?.let { (if (episodeResumeAt != null) "Resume - " else "Play - ") + it.code } ?: "Play",
                reveal,
                Modifier.remembered(focus, "play"),
                primary = true,
                onClick = { episode?.let { playEpisodeFrom(it, episodeResumeAt ?: 0.0, "play") } ?: guarded {} },
            ) { PlayIcon() }
            if (episode != null && episodeResumeAt != null) {
                SmallRevealButton("over", tf("Restart - {code}", "code" to episode.code), reveal, Modifier.remembered(focus, "over"), { playEpisodeFrom(episode, 0.0, "over") }) { RestartIcon(18.dp) }
            }
            // The season stays a drop-down, after Play and Restart, before the icons.
            if (seasons.isNotEmpty()) {
                SeasonSelect(seasons, seasonIndex, Modifier.remembered(focus, "season")) {
                    seasonIndex = it
                    episodeIndex = 0
                }
            }
        } else {
            RevealButton(
                "play",
                if (resumeAt != null) "Resume" else "Play",
                reveal,
                Modifier.remembered(focus, "play"),
                primary = true,
                onClick = { guarded { playTitle(context, item, startSeconds = resumeAt ?: 0.0) } },
            ) { PlayIcon() }
            if (resumeAt != null) {
                SmallRevealButton("over", "Restart", reveal, Modifier.remembered(focus, "over"), { guarded { playTitle(context, item) } }) { RestartIcon(18.dp) }
            }
        }
        // The audio languages, once playing it has found more than one (#113).
        if (audioLanguages.size > 1) {
            AudioSelect(audioLanguages, audioChoice, reveal, Modifier.remembered(focus, "audio")) { code ->
                store.chooseAudio(item.id, code)
                audioChoice = code
            }
        }
        RevealButton("watched", if (watched) "Mark Unwatched" else "Mark Watched", reveal, Modifier.remembered(focus, "watched"), onClick = {
            if (isSeries && season != null) store.toggleSeasonWatched(item, season, allEpisodes) else store.toggleWatched(item, allEpisodes)
            ProfileNudge.changed()
            marks += 1
        }) { EyeIcon(watched) }
        RevealButton("fav", "Favourite", reveal, Modifier.remembered(focus, "fav"), onClick = {
            favorite = store.toggleFavorite(item)
            ProfileNudge.changed()
        }) { AssetIcon("Favorites", 20.dp, if (favorite) Teal else Color.White) }
        // Locks on a synced playlist are set on the Sync Hub.
        if (!store.activeIsSynced()) {
            RevealButton("lock", if (itemLocked) "Unlock" else "Lock", reveal, Modifier.remembered(focus, "lock"), onClick = {
                val toggle = { itemLocked = store.toggleItemLock(item.id) }
                if (store.parentalStatus().blocking) askPin { open -> if (open) toggle() } else toggle()
            }) { Padlock(22.dp, if (itemLocked) Teal else Color.White) }
        }
        // Whether an episode's end plays the next one, or comes back here (#59).
        if (isSeries) {
            RevealButton("autoplay", "Auto Play Next", reveal, Modifier.remembered(focus, "autoplay"), onClick = {
                autoPlayNext = !autoPlayNext
                store.setAutoPlayNext(autoPlayNext)
            }) { CheckSquare(autoPlayNext) }
        }
        if (problem != null) ActionButton("Try again") { attempt += 1 }
        if (isSeries && !unlocked) ActionButton("Enter PIN", modifier = Modifier.remembered(focus, "pin")) { guarded {} }
    }
    // The cast, as on the desktop: TMDB's, else the panel's names. Shown only, never picked.
    val cast = art?.cast?.takeIf { it.isNotEmpty() } ?: movie?.cast?.map { CastMember(it, null) }.orEmpty()
    val castRow = @Composable {
        if (!isSeries && unlocked && cast.isNotEmpty()) {
            Spacer(Modifier.height(18.dp))
            Text("Cast", fontSize = 16.sp, color = TextColor)
            Spacer(Modifier.height(8.dp))
            // A phone shows fewer at once, and the rest a swipe away.
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                cast.take(8).forEach { CastTile(it.name, it.photo) }
            }
        }
    }
    val episodes = @Composable {
        if (isSeries) {
            Spacer(Modifier.height(10.dp))
            when {
                problem != null -> Note(problem.orEmpty(), Problem)
                !unlocked -> {}
                details == null -> Note("Loading episodes...")
                season != null -> EpisodeRow(store, item, season, episodeIndex, focus, marks, returned, { episodeIndex = it }, { highlighted = it }, { chosen, at -> playEpisodeFrom(chosen, at, tileKey(season.number, chosen.code)) }, { episode ->
                    store.markEpisodeWatched(item, episode.code, allEpisodes)
                    marks += 1
                }) { episode ->
                    store.toggleEpisodeWatched(item, episode.code, allEpisodes)
                    marks += 1
                }
            }
        }
    }

    Screen {
        TopBar(if (isSeries) "Series Details" else "Movie Details")
        Box(Modifier.fillMaxSize()) {
            // TMDB's backdrop first, then the panel's, dimmed behind the page as on the desktop.
            val backdrop = art?.backdrop ?: details?.backdrop ?: movie?.backdrop
            if (unlocked && backdrop != null) {
                AsyncImage(model = backdrop, contentDescription = null, contentScale = ContentScale.Crop, alpha = 0.33f, modifier = Modifier.fillMaxSize())
            }
            if (isPhone()) {
                // Down the page: the poster beside the title, the plot whole, then the buttons wrapping.
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        posterBox(Modifier.width(110.dp))
                        Column(Modifier.weight(1f)) {
                            Text(item.title, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines, color = TextColor, maxLines = 4, overflow = TextOverflow.Ellipsis)
                            Spacer(Modifier.height(4.dp))
                            Note(tf("Genre: {genreLine}", "genreLine" to genreLine), Muted, maxLines = 2)
                        }
                    }
                    Spacer(Modifier.height(8.dp))
                    plotCard(plot, 8)
                    Spacer(Modifier.height(14.dp))
                    WrappingButtons { buttons() }
                    castRow()
                    episodes()
                }
            // Scrolls, for when the buttons wrap and push the episodes down.
            } else Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 12.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    posterBox(Modifier.width(128.dp))
                    Column(Modifier.weight(1f)) {
                        Text(item.title, fontSize = 24.sp, fontWeight = FontWeight.Bold, color = TextColor, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        Note(tf("Genre: {genreLine}", "genreLine" to genreLine), Muted, maxLines = 1)
                        // The panel's plot comes first, then TMDB's, as on the desktop. A series
                        // keeps the same room for it, so the buttons stay put as an episode's
                        // own text takes its place. OK on it opens everything (#79).
                        Column(if (isSeries) Modifier.heightIn(min = 112.dp) else Modifier) {
                            Spacer(Modifier.height(6.dp))
                            plotCard(plot, if (highlighted != null) 4 else 3)
                        }
                        Spacer(Modifier.height(14.dp))
                        WrappingButtons { buttons() }
                    }
                }
                castRow()
                episodes()
            }
        }
    }
}

/**
 * Everything about a movie or series (#79): its title, the panel's lines such as Director and
 * Cast, and the whole plot, in a box that scrolls. Up and Down scroll it on a TV, where Close
 * keeps the focus, and Back closes it.
 */
@Composable
private fun TitleInfoDialog(title: String, facts: List<Fact>, plot: String, onClose: () -> Unit) {
    val close = remember { FocusRequester() }
    val scroll = rememberScrollState()
    val scope = rememberCoroutineScope()
    val phone = isPhone()
    LaunchedEffect(Unit) {
        withFrameNanos {}
        close.tryFocus()
    }
    Popup(alignment = Alignment.Center, onDismissRequest = onClose, properties = PopupProperties(focusable = true)) {
        Column(
            Modifier
                .onPreviewKeyEvent { event ->
                    val step = when (event.nativeKeyEvent.keyCode) {
                        android.view.KeyEvent.KEYCODE_DPAD_DOWN -> 160f
                        android.view.KeyEvent.KEYCODE_DPAD_UP -> -160f
                        else -> return@onPreviewKeyEvent false
                    }
                    if (event.type == KeyEventType.KeyDown) scope.launch { scroll.animateScrollBy(step) }
                    true
                }
                .then(if (phone) Modifier.fillMaxWidth(0.92f) else Modifier.width(680.dp))
                .heightIn(max = if (phone) 560.dp else 440.dp)
                .background(HomeCard, RoundedCornerShape(10.dp))
                .border(1.dp, CardEdge, RoundedCornerShape(10.dp))
                .padding(16.dp),
        ) {
            Text("Information", fontSize = 15.sp, color = Muted)
            Spacer(Modifier.height(8.dp))
            Column(Modifier.weight(1f, fill = false).background(Panel, RoundedCornerShape(8.dp)).verticalScroll(scroll).padding(14.dp)) {
                Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines, color = Color.White)
                Spacer(Modifier.height(8.dp))
                facts.forEach { fact ->
                    Text(
                        androidx.compose.ui.text.buildAnnotatedString {
                            pushStyle(androidx.compose.ui.text.SpanStyle(fontWeight = FontWeight.Bold, color = Color.White))
                            append("${fact.label}:  ")
                            pop()
                            append(fact.value)
                        },
                        fontSize = 15.sp,
                        lineHeight = WrappedLines,
                        color = TextColor,
                        modifier = Modifier.padding(bottom = 6.dp),
                    )
                }
                Spacer(Modifier.height(6.dp))
                Text(plot, fontSize = 15.sp, lineHeight = WrappedLines, color = TextColor)
            }
            Spacer(Modifier.height(12.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                ActionButton("Close", modifier = Modifier.focusRequester(close), onClick = onClose)
            }
        }
    }
}

/** A row of buttons, wrapping onto a second line when they do not fit, as a TV's does with
 * Start Over and Auto Play Next both showing. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WrappingButtons(content: @Composable () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) { content() }
}

/** One of the cast, with TMDB's photo or the desktop's silhouette. It takes no focus. */
@Composable
private fun CastTile(name: String, photo: String?) {
    Box(Modifier.width(100.dp).height(140.dp).clip(RoundedCornerShape(8.dp)).background(Color(0xFF2A243A))) {
        Canvas(Modifier.fillMaxSize()) {
            val person = Color(0xFFC4C4CE)
            val unit = size.width / 112f
            drawCircle(person, radius = 16f * unit, center = center + Offset(0f, -18f * unit))
            drawCircle(person, radius = 28f * unit, center = center + Offset(0f, 36f * unit))
        }
        if (photo != null) {
            AsyncImage(model = photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        }
        Text(
            name,
            fontSize = 12.sp,
            color = Color.White,
            lineHeight = WrappedLines,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Color(0xBE000000)).padding(horizontal = 6.dp, vertical = 5.dp),
        )
    }
}

/**
 * The title's audio languages (#113): a round speaker button whose word, "Audio - English",
 * slides out as the others' do, and OK opens the languages beneath it.
 */
@Composable
private fun AudioSelect(languages: List<AudioLanguage>, chosen: String, group: RevealGroup, modifier: Modifier, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val current = remember { FocusRequester() }
    val shown = languages.firstOrNull { it.code == chosen } ?: languages.first()
    Box {
        RevealButton("audio", tf("Audio - {language}", "language" to shown.label), group, modifier, onClick = { open = true }) { SpeakerIcon() }
        if (open) {
            Popup(
                alignment = Alignment.TopStart,
                offset = IntOffset(0, with(LocalDensity.current) { 48.dp.roundToPx() }),
                onDismissRequest = { open = false },
                properties = PopupProperties(focusable = true),
            ) {
                LaunchedEffect(Unit) {
                    withFrameNanos {}
                    current.tryFocus()
                }
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    modifier = Modifier
                        .width(200.dp)
                        .heightIn(max = 240.dp)
                        .background(Panel, RoundedCornerShape(8.dp))
                        .border(1.dp, CardEdge, RoundedCornerShape(8.dp))
                        .padding(4.dp),
                ) {
                    items(languages, key = { it.code }) { language ->
                        val selected = language.code == shown.code
                        FocusCard(
                            onClick = {
                                open = false
                                onPick(language.code)
                            },
                            modifier = Modifier.fillMaxWidth().height(38.dp).then(if (selected) Modifier.focusRequester(current) else Modifier),
                            shape = RoundedCornerShape(6.dp),
                            container = if (selected) Teal else Panel,
                            focused = if (selected) TealFocused else SurfaceRaised,
                            edge = Panel,
                            focusScale = 1f,
                        ) {
                            // A language's own name, never translated.
                            androidx.tv.material3.Text(language.label, fontSize = 15.sp, color = Color.White, maxLines = 1, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                        }
                    }
                }
            }
        }
    }
}

/** The desktop's season select box. OK opens the list of seasons beneath it. */
@Composable
private fun SeasonSelect(seasons: List<Season>, selected: Int, modifier: Modifier, onPick: (Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val chosen = remember { FocusRequester() }
    // As tall as the round buttons' row and as wide as its words need (#69): a phone's larger
    // font wrapped "Season 1" inside a fixed width.
    Box(Modifier.height(44.dp), contentAlignment = Alignment.CenterStart) {
        FocusCard(
            onClick = { open = true },
            modifier = modifier.height(40.dp),
            shape = RoundedCornerShape(8.dp),
            container = SurfaceColor,
            edge = SurfaceColor,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.fillMaxHeight().widthIn(min = 120.dp).padding(horizontal = 16.dp),
            ) {
                Text(tf("Season {number}", "number" to (seasons.getOrNull(selected)?.number ?: "")), fontSize = 15.sp, color = Color.White, maxLines = 1, softWrap = false, modifier = Modifier.weight(1f, fill = false))
                Text("▾", fontSize = 15.sp, color = Color.White, maxLines = 1)
            }
        }
        if (open) {
            Popup(
                alignment = Alignment.TopStart,
                offset = IntOffset(0, with(LocalDensity.current) { 46.dp.roundToPx() }),
                onDismissRequest = { open = false },
                properties = PopupProperties(focusable = true),
            ) {
                LaunchedEffect(Unit) {
                    withFrameNanos {}
                    chosen.tryFocus()
                }
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    modifier = Modifier
                        .width(170.dp)
                        .heightIn(max = 200.dp)
                        .background(Panel, RoundedCornerShape(8.dp))
                        .border(1.dp, CardEdge, RoundedCornerShape(8.dp))
                        .padding(4.dp),
                ) {
                    itemsIndexed(seasons) { index, season ->
                        FocusCard(
                            onClick = {
                                open = false
                                onPick(index)
                            },
                            modifier = Modifier.fillMaxWidth().height(38.dp).then(if (index == selected) Modifier.focusRequester(chosen) else Modifier),
                            shape = RoundedCornerShape(6.dp),
                            container = if (index == selected) Teal else Panel,
                            focused = if (index == selected) TealFocused else SurfaceRaised,
                            edge = Panel,
                            focusScale = 1f,
                        ) {
                            Text(tf("Season {number}", "number" to season.number), fontSize = 15.sp, color = Color.White, maxLines = 1, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                        }
                    }
                }
            }
        }
    }
}

private val WatchedGreen = Color(0xFF22C55E)

/** The desktop's green tick on a watched poster or episode. */
@Composable
internal fun WatchedMark(modifier: Modifier = Modifier) {
    Canvas(modifier.size(20.dp)) {
        drawCircle(WatchedGreen)
        val unit = size.width / 20f
        val tick = Stroke(width = 2f * unit)
        drawLine(Color.White, center + Offset(-3.8f * unit, 0.4f * unit), center + Offset(-1f * unit, 3.2f * unit), strokeWidth = tick.width)
        drawLine(Color.White, center + Offset(-1f * unit, 3.2f * unit), center + Offset(4.2f * unit, -3.2f * unit), strokeWidth = tick.width)
    }
}

/** "Episodes (n)" and a row of episode tiles, as on the desktop. Moving onto one picks it, OK plays it. */
@Composable
private fun EpisodeRow(
    store: PlaylistStore,
    item: Item,
    season: Season,
    selected: Int,
    focus: FocusMemory,
    marks: Int,
    returned: Int,
    onSelect: (Int) -> Unit,
    onHighlight: (Episode?) -> Unit,
    onPlay: (Episode, Double) -> Unit,
    onMarkWatched: (Episode) -> Unit,
    onToggleWatched: (Episode) -> Unit,
) {
    // The episode whose menu a long press of OK opened.
    var menuFor by remember { mutableStateOf<String?>(null) }
    // The episode asking Resume or Start Over, as a movie does (#41).
    var resumeFor by remember { mutableStateOf<String?>(null) }
    val resumeOf = { episode: Episode -> store.resumePosition("${item.id}|${episode.code}") }
    // Leaving the row puts the series' information back.
    Column(Modifier.fillMaxWidth().onFocusChanged { if (!it.hasFocus) onHighlight(null) }) {
        Text(tf("Episodes ({count})", "count" to season.episodes.size), fontSize = 18.sp, color = TextColor)
        Spacer(Modifier.height(8.dp))
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
        Spacer(Modifier.height(10.dp))
        key(season.number) {
            val row = rememberLazyListState(initialFirstVisibleItemIndex = (selected - 1).coerceAtLeast(0))
            val tiles = remember { HashMap<Int, FocusRequester>() }
            // The picked episode comes into view when it is picked from outside the row, as after
            // the player (#52). Moving along the row keeps its tiles in view by itself.
            LaunchedEffect(selected) {
                if (row.layoutInfo.visibleItemsInfo.none { it.index == selected }) row.scrollToItem((selected - 1).coerceAtLeast(0))
            }
            LazyRow(
                state = row,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                contentPadding = PaddingValues(vertical = 6.dp, horizontal = 4.dp),
                // Coming down into the row lands on the picked episode, not the nearest tile (#52).
                modifier = Modifier.focusProperties {
                    onEnter = {
                        val shown = row.layoutInfo.visibleItemsInfo.any { it.index == selected }
                        if (shown) tiles[selected]?.tryFocus()
                    }
                }.focusGroup(),
            ) {
                itemsIndexed(season.episodes) { index, episode ->
                    val watched = remember(marks, returned, episode.code) { store.episodeWatched(item.id, episode.code) }
                    val stoppedAt = remember(marks, returned, episode.code) { resumeOf(episode) }
                    val tile = remember { FocusRequester() }
                    tiles[index] = tile
                    Box {
                        EpisodeTile(
                            episode = episode,
                            selected = index == selected,
                            watched = watched,
                            resumable = stoppedAt != null,
                            modifier = Modifier.remembered(focus, "ep-${season.number}-${episode.code}").focusRequester(tile).onFocusChanged {
                                if (it.hasFocus) {
                                    onSelect(index)
                                    onHighlight(episode)
                                }
                            },
                            onClick = {
                                onSelect(index)
                                if (stoppedAt != null) resumeFor = episode.code else onPlay(episode, 0.0)
                            },
                            onLongClick = { menuFor = episode.code },
                        )
                        if (resumeFor == episode.code && stoppedAt != null) {
                            ResumeMenu(
                                at = stoppedAt,
                                onResume = {
                                    resumeFor = null
                                    onPlay(episode, stoppedAt)
                                },
                                onStartOver = {
                                    resumeFor = null
                                    onPlay(episode, 0.0)
                                },
                                // Watched without playing: it leaves Continue Watching (#66).
                                onWatched = {
                                    resumeFor = null
                                    onMarkWatched(episode)
                                    tile.tryFocus()
                                },
                                onDismiss = {
                                    resumeFor = null
                                    tile.tryFocus()
                                },
                            )
                        }
                        if (menuFor == episode.code) {
                            val close: () -> Unit = {
                                menuFor = null
                                tile.tryFocus()
                            }
                            EpisodeMenu(
                                watched = watched,
                                onPlay = {
                                    menuFor = null
                                    onPlay(episode, stoppedAt ?: 0.0)
                                },
                                onToggleWatched = {
                                    onToggleWatched(episode)
                                    close()
                                },
                                onDismiss = close,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun EpisodeTile(episode: Episode, selected: Boolean, watched: Boolean, resumable: Boolean, modifier: Modifier, onClick: () -> Unit, onLongClick: () -> Unit) {
    val shape = RoundedCornerShape(8.dp)
    FocusCard(
        onClick = onClick,
        onLongClick = onLongClick,
        modifier = modifier.width(140.dp).height(182.dp),
        shape = shape,
        container = Color(0xFF0C1220),
        edge = if (selected) Teal else CardEdge,
        focusScale = 1.04f,
    ) {
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxWidth().height(124.dp).clip(RoundedCornerShape(topStart = 8.dp, topEnd = 8.dp)).background(Teal)) {
                if (episode.image != null) {
                    AsyncImage(model = episode.image, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
                }
                if (episode.duration.isNotEmpty()) {
                    Text(
                        episode.duration,
                        fontSize = 11.sp,
                        color = Color.White,
                        modifier = Modifier.align(Alignment.TopEnd).padding(6.dp).background(Color(0xB4000000), RoundedCornerShape(4.dp)).padding(horizontal = 5.dp, vertical = 2.dp),
                    )
                }
                if (watched) WatchedMark(Modifier.align(Alignment.BottomEnd).padding(6.dp))
                if (resumable) ContinueLabel(Modifier.align(Alignment.BottomStart).padding(5.dp))
            }
            Column(Modifier.padding(horizontal = 8.dp, vertical = 5.dp)) {
                Text(episode.code, fontSize = 12.sp, color = Color.White, maxLines = 1)
                Text(episode.title.ifEmpty { episode.code }, fontSize = 12.sp, color = Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/**
 * A small menu over an episode, from a long press of OK: Play, and Mark Watched or Mark
 * Unwatched, which turns the green tick on or off. Back, Left, or Right closes it.
 *
 * The long press opens it while OK is still held, so the rest of that press (its repeats and
 * its release) must not reach Play. OK counts only once a new press starts inside the menu.
 */
@Composable
private fun EpisodeMenu(watched: Boolean, onPlay: () -> Unit, onToggleWatched: () -> Unit, onDismiss: () -> Unit) {
    val first = remember { FocusRequester() }
    var armed by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        first.tryFocus()
    }
    Popup(alignment = Alignment.Center, onDismissRequest = onDismiss, properties = PopupProperties(focusable = true)) {
        Column(
            verticalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier
                .onPreviewKeyEvent { event ->
                    val native = event.nativeKeyEvent
                    when (native.keyCode) {
                        android.view.KeyEvent.KEYCODE_DPAD_CENTER, android.view.KeyEvent.KEYCODE_ENTER, android.view.KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                            if (event.type == KeyEventType.KeyDown && native.repeatCount == 0) armed = true
                            !armed
                        }
                        android.view.KeyEvent.KEYCODE_DPAD_LEFT, android.view.KeyEvent.KEYCODE_DPAD_RIGHT -> {
                            if (event.type == KeyEventType.KeyUp) onDismiss()
                            true
                        }
                        else -> false
                    }
                }
                .width(240.dp).background(HomeCard, RoundedCornerShape(8.dp)).border(1.dp, CardEdge, RoundedCornerShape(8.dp)).padding(8.dp)
        ) {
            ActionButton("Play", Tone.Primary, Modifier.fillMaxWidth().focusRequester(first), onPlay)
            ActionButton(if (watched) "Mark Unwatched" else "Mark Watched", modifier = Modifier.fillMaxWidth(), onClick = onToggleWatched)
        }
    }
}

/**
 * Resume or Start Over, over an episode stopped part way through, as a movie offers (#41).
 * Back closes it.
 */
@Composable
private fun ResumeMenu(at: Double, onResume: () -> Unit, onStartOver: () -> Unit, onWatched: () -> Unit, onDismiss: () -> Unit) {
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        first.tryFocus()
    }
    val seconds = at.toLong()
    val clock = if (seconds >= 3600) "%d:%02d:%02d".format(seconds / 3600, (seconds / 60) % 60, seconds % 60) else "%d:%02d".format(seconds / 60, seconds % 60)
    Popup(alignment = Alignment.Center, onDismissRequest = onDismiss, properties = PopupProperties(focusable = true)) {
        Column(
            verticalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.width(260.dp).background(HomeCard, RoundedCornerShape(8.dp)).border(1.dp, CardEdge, RoundedCornerShape(8.dp)).padding(8.dp),
        ) {
            // Each says what it does (#66).
            ActionButton(tf("Resume from {clock}", "clock" to clock), Tone.Primary, Modifier.fillMaxWidth().focusRequester(first), onResume)
            ActionButton("Restart from Beginning", modifier = Modifier.fillMaxWidth(), onClick = onStartOver)
            ActionButton("Mark as Watched", modifier = Modifier.fillMaxWidth(), onClick = onWatched)
        }
    }
}

/** Everything the viewer marked, across the three sections. */
@Composable
internal fun FavouritesScreen(store: PlaylistStore, focus: FocusMemory, onOpen: (Item) -> Unit, askPin: ((Boolean) -> Unit) -> Unit) {
    val context = LocalContext.current
    // As on the desktop (#97): All, LiveTV, Movies, and Series with their counts choose what
    // shows, and the board has LiveTV's channels in rows, then Movies' and Series' posters, each
    // under a heading with its count, leaving out a section with none. Posters are the size each
    // section shows them.
    val all = remember {
        Kind.entries.map { kind -> kind to runCatching { store.favorites(kind) }.getOrDefault(emptyList()) }
    }
    var chosenName by focus::chosen
    val chosen = chosenName?.let { name -> Kind.entries.firstOrNull { it.name == name } }
    val groups = all.filter { (kind, items) -> items.isNotEmpty() && (chosen == null || kind == chosen) }
    val firstKey = groups.firstOrNull()?.let { (kind, _) -> "${kind.name}0" } ?: "fav-All"
    RestoreFocus(focus, firstKey)
    val continuing = rememberContinuing()
    val phone = isPhone()
    val tabs = listOf<Pair<Kind?, String>>(null to "All", Kind.LIVE to "LiveTV", Kind.MOVIE to "Movies", Kind.SERIES to "Series")
    val count = { kind: Kind? -> all.filter { kind == null || it.first == kind }.sumOf { it.second.size } }
    // As categories, so the rail and a phone's list draw them as every section draws its own.
    val categories = tabs.map { (kind, label) -> Category(id = "fav-${kind?.name ?: "All"}", name = label, kind = kind ?: Kind.LIVE, locked = false, hidden = false) }
    val counts = tabs.associate { (kind, _) -> "fav-${kind?.name ?: "All"}" to count(kind) }
    val board: @Composable (Modifier) -> Unit = { modifier ->
        if (groups.isEmpty()) {
            val empty = if (chosen == null) "No favourites yet. Use the favourite button on a channel, movie, or series." else "No favourites here yet."
            Note(empty, Muted, modifier.padding(24.dp))
        } else {
            LazyVerticalGrid(
                columns = if (phone) GridCells.Adaptive(PHONE_POSTER_WIDTH) else GridCells.Fixed(5),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                contentPadding = PaddingValues(14.dp),
                modifier = modifier,
            ) {
                groups.forEachIndexed { groupIndex, (kind, items) ->
                    item(key = "heading-${kind.name}", span = { GridItemSpan(maxLineSpan) }) {
                        val label = when (kind) {
                            Kind.LIVE -> tr("LiveTV")
                            Kind.MOVIE -> tr("Movies")
                            Kind.SERIES -> tr("Series")
                        }
                        Heading("$label  ${items.size}", Modifier.padding(top = if (groupIndex == 0) 0.dp else 12.dp))
                    }
                    if (kind == Kind.LIVE) {
                        itemsIndexed(items, key = { _, item -> "live-${item.id}" }, span = { _, _ -> GridItemSpan(maxLineSpan) }) { index, item ->
                            ChannelRow(index + 1, item, current = false, modifier = Modifier.remembered(focus, "${kind.name}$index"), height = 44.dp) {
                                val play = { playTitle(context, item) }
                                if (item.blocked) askPin { open -> if (open) play() } else play()
                            }
                        }
                    } else {
                        itemsIndexed(items, key = { _, item -> "${kind.name}-${item.id}" }) { index, item ->
                            PosterCard(item, Modifier.remembered(focus, "${kind.name}$index"), item.id in continuing) { onOpen(item) }
                        }
                    }
                }
            }
        }
    }
    Screen {
        TopBar("Favourites")
        if (phone) {
            // A phone chooses as its sections do: the category button, opening the list (#97).
            var picking by remember { mutableStateOf(false) }
            val shown = categories.first { it.id == "fav-${chosenName ?: "All"}" }
            CategoryButton(shown, counts[shown.id], Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 8.dp).remembered(focus, "fav-All")) { picking = true }
            board(Modifier.fillMaxSize())
            if (picking) {
                ChoiceList(categories, shown.id, { counts[it.id] }, onPick = { category ->
                    chosenName = tabs.first { "fav-${it.first?.name ?: "All"}" == category.id }.first?.name
                    picking = false
                }, onClose = { picking = false })
            }
        } else {
            Row(Modifier.fillMaxSize()) {
                Column(Modifier.weight(1f).fillMaxHeight().padding(start = 14.dp, top = 14.dp, end = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Heading("Favourites", Modifier.padding(bottom = 4.dp))
                    categories.forEachIndexed { index, category ->
                        val kind = tabs[index].first
                        CategoryRow(category, kind == chosen, counts[category.id], Modifier.remembered(focus, category.id)) { chosenName = kind?.name }
                    }
                }
                board(Modifier.weight(3f).fillMaxHeight())
            }
        }
    }
}

/** Continue Watching and channel archives. */
@Composable
internal fun CatchUpScreen(store: PlaylistStore, focus: FocusMemory, onOpen: (ResumeRow) -> Unit, onArchive: (Item) -> Unit) {
    var rows by remember { mutableStateOf(runCatching { store.resumeRows() }.getOrDefault(emptyList())) }
    val returned = resumeCount()
    LaunchedEffect(returned) { rows = runCatching { store.resumeRows() }.getOrDefault(emptyList()) }
    var channels by remember { mutableStateOf<List<Item>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    RestoreFocus(focus, "resume0")
    LaunchedEffect(Unit) {
        try {
            channels = withContext(Dispatchers.IO) { store.archiveChannels() }
        } catch (error: PlaylistException) {
            channels = emptyList()
            problem = tf("Could not load archives: {message}", "message" to error.message)
        }
        withFrameNanos {}
        if (rows.isEmpty()) focus.of("channel0").tryFocus()
    }
    Screen {
        TopBar("Catch Up")
        SideBySide(Modifier.fillMaxSize().padding(16.dp), first = {
            Column(Modifier.fillMaxSize()) {
                Heading("Continue Watching")
                Spacer(Modifier.height(8.dp))
                if (rows.isEmpty()) Note("Movies and episodes you stop part way through appear here.")
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    itemsIndexed(rows) { index, row ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            FocusCard(
                                onClick = { onOpen(row) },
                                modifier = Modifier.weight(1f).height(48.dp).remembered(focus, "resume$index"),
                                shape = RoundedCornerShape(6.dp),
                                container = SurfaceRaised,
                                focusScale = 1.01f,
                            ) {
                                Column(Modifier.align(Alignment.CenterStart).padding(horizontal = 12.dp)) {
                                    Text(row.item.title, fontSize = 14.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(tf("{remaining} left", "remaining" to row.remaining), fontSize = 11.sp, color = Muted)
                                }
                            }
                            ActionButton("Remove") {
                                store.dismissResume(row.watchId)
                                rows = runCatching { store.resumeRows() }.getOrDefault(emptyList())
                            }
                        }
                    }
                }
            }
        }, second = {
            Column(Modifier.fillMaxSize()) {
                Heading("TV Archive")
                Spacer(Modifier.height(8.dp))
                val found = channels
                when {
                    problem != null -> Note(problem.orEmpty(), Problem)
                    found == null -> Note("Looking for channels with an archive...")
                    found.isEmpty() -> Note("No channel in this playlist has an archive.")
                }
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    itemsIndexed(found.orEmpty()) { index, channel ->
                        FocusCard(
                            onClick = { onArchive(channel) },
                            modifier = Modifier.fillMaxWidth().height(40.dp).remembered(focus, "channel$index"),
                            shape = RoundedCornerShape(6.dp),
                            container = SurfaceRaised,
                            focusScale = 1.01f,
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
                                Text(channel.title, fontSize = 14.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                                Text(tf("{archiveDays} days", "archiveDays" to channel.archiveDays), fontSize = 11.sp, color = Muted)
                                if (channel.locked) LockMark()
                            }
                        }
                    }
                }
            }
        })
    }
}

/** Two halves, side by side, or one above the other on a phone. */
@Composable
private fun SideBySide(modifier: Modifier, first: @Composable () -> Unit, second: @Composable () -> Unit) {
    if (isPhone()) {
        Column(modifier, verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Box(Modifier.weight(1f).fillMaxWidth()) { first() }
            Box(Modifier.weight(1f).fillMaxWidth()) { second() }
        }
    } else {
        Row(modifier, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Box(Modifier.weight(1f).fillMaxHeight()) { first() }
            Box(Modifier.weight(1f).fillMaxHeight()) { second() }
        }
    }
}

/** Past programmes of one channel. */
@Composable
internal fun ArchiveScreen(store: PlaylistStore, channel: Item, time24h: Boolean, focus: FocusMemory, askPin: ((Boolean) -> Unit) -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<Programme>?>(null) }
    var unlocked by remember { mutableStateOf(!channel.blocked) }
    var problem by remember { mutableStateOf<String?>(null) }
    RestoreFocus(focus, "row0")
    LaunchedEffect(unlocked) {
        if (!unlocked) {
            askPin { open -> if (open) unlocked = true }
            return@LaunchedEffect
        }
        try {
            rows = withContext(Dispatchers.IO) { store.archiveProgrammes(channel.copy(blocked = false)) }
            withFrameNanos {}
            focus.of("row0").tryFocus()
        } catch (error: PlaylistException) {
            rows = emptyList()
            problem = error.message
        }
    }
    Screen {
        TopBar(tf("Catch Up  |  {title}", "title" to channel.title))
        Column(Modifier.fillMaxSize().padding(16.dp)) {
            when {
                !unlocked -> Note("This channel is locked.")
                problem != null -> Note(problem.orEmpty(), Problem)
                rows == null -> Note("Loading guide...")
            }
            LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                itemsIndexed(rows.orEmpty()) { index, row ->
                    FocusCard(
                        onClick = {
                            scope.launch {
                                val url = runCatching { withContext(Dispatchers.IO) { store.archiveUrl(channel, row.start, row.stop) } }.getOrNull()
                                if (url == null) {
                                    problem = "This programme cannot be played."
                                } else {
                                    withConnection(context, "${channel.title} - ${row.title}") {
                                        context.startActivity(playerIntent(context, url, channel.userAgent, channel.referrer))
                                    }
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth().height(40.dp).remembered(focus, "row$index"),
                        shape = RoundedCornerShape(6.dp),
                        container = SurfaceRaised,
                        focusScale = 1.01f,
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
                            Text(dayLabel(row.start), fontSize = 12.sp, color = Muted, modifier = Modifier.width(90.dp))
                            Text(timeLabel(row.start, time24h), fontSize = 12.sp, color = Muted, modifier = Modifier.width(70.dp))
                            Text(row.title, fontSize = 14.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        }
                    }
                }
            }
        }
    }
}

private val AddPlaylistWidth = 216.dp
private val PlaylistGap = 24.dp
private val PlaylistListWidth = 600.dp
private val PlaylistRowHeight = 72.dp
private val PlaylistHeadingHeight = 34.dp
private val PlaylistButtonWidth = 104.dp

/**
 * Saved playlists as on the desktop, in two columns: Add Playlist, then this device's own
 * playlists and the Sync Hub's, each under a heading, one a row with Edit and Delete at its right.
 */
@Composable
internal fun PlaylistsScreen(
    store: PlaylistStore,
    focus: FocusMemory,
    notice: String?,
    onOpen: (PlaylistInfo) -> Unit,
    onAdd: () -> Unit,
    onAddHub: () -> Unit,
    onEdit: (PlaylistInfo) -> Unit,
    onDeleted: () -> Unit,
    opening: Boolean,
    opened: Int,
    ready: Boolean,
    problem: String?,
) {
    var playlists by remember { mutableStateOf(store.playlists()) }
    val hubPaired = remember(opening, opened) { store.syncStatus().paired }
    // What it knows about a playlist, such as when it expires, comes from opening it.
    LaunchedEffect(opening, opened) { playlists = store.playlists() }
    // Who uses each playlist on other devices, from the Sync Hub, asked again now and then (#40).
    var users by remember { mutableStateOf(emptyMap<String, PlaylistUse>()) }
    LaunchedEffect(Unit) {
        while (true) {
            users = withContext(Dispatchers.IO) { runCatching { store.playlistUsers() }.getOrDefault(emptyList()) }.associateBy { it.id }
            kotlinx.coroutines.delay(10_000)
        }
    }
    var confirmDelete by remember { mutableStateOf<String?>(null) }
    // A playlist someone else uses, or used in the last two minutes, cannot be chosen (#64).
    var refused by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(refused) {
        if (refused != null) {
            kotlinx.coroutines.delay(6_000)
            refused = null
        }
    }
    val scope = rememberCoroutineScope()
    // The playlist in use has focus as the page opens, and again once one opens (#49).
    val activeId = playlists.firstOrNull { it.active }?.id
    RestoreFocus(focus, activeId ?: "add")
    val activeInView = remember { androidx.compose.foundation.relocation.BringIntoViewRequester() }
    val openedAtStart = remember { opened }
    LaunchedEffect(opened, ready) {
        if (opened == openedAtStart || !ready || activeId == null) return@LaunchedEffect
        withFrameNanos {}
        activeInView.bringIntoView()
        focus.of(activeId).tryFocus()
    }
    // The playlist in use leads its group, and among the Sync Hub's, those in use elsewhere follow it (#49).
    val (fromHub, local) = playlists
        .sortedWith(compareByDescending<PlaylistInfo> { it.active }.thenByDescending { it.fromHub && users.containsKey(it.id) })
        .partition { it.fromHub }
    Screen {
        TopBar("Change Playlist")
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            // Room around the rows, which would otherwise cut off the edge of a focused one.
            modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
        ) {
            notice?.let { Note(it, Problem) }
            problem?.let { Note(it, Problem, maxLines = 2) }
            refused?.let { Note(it, Problem, maxLines = 2) }
            if (notice != null || problem != null || refused != null) Spacer(Modifier.height(10.dp))
            // A phone has the two columns one above the other.
            val phone = isPhone()
            StackOnPhone(phone, PlaylistGap) {
                Column(if (phone) Modifier.fillMaxWidth() else Modifier.width(AddPlaylistWidth)) {
                    // Level with the first playlist, below its heading.
                    if (playlists.isNotEmpty() && !phone) Spacer(Modifier.height(PlaylistHeadingHeight))
                    FocusCard(
                        onClick = onAdd,
                        modifier = Modifier.fillMaxWidth().height(PlaylistRowHeight).remembered(focus, "add"),
                        shape = RoundedCornerShape(10.dp),
                        container = SurfaceRaised,
                        focusScale = 1.03f,
                    ) {
                        Text("+ Add Playlist", fontSize = 16.sp, color = Color.White, modifier = Modifier.align(Alignment.Center))
                    }
                    // The Sync page, as Settings' Sync opens it (#75).
                    Spacer(Modifier.height(10.dp))
                    FocusCard(
                        onClick = onAddHub,
                        modifier = Modifier.fillMaxWidth().height(PlaylistRowHeight).remembered(focus, "add-hub"),
                        shape = RoundedCornerShape(10.dp),
                        container = SurfaceRaised,
                        focusScale = 1.03f,
                    ) {
                        // Paired, it opens the same page to change or leave the hub (#85).
                        Text(if (hubPaired) "Edit Sync Hub" else "+ Add Sync Hub", fontSize = 16.sp, color = Color.White, modifier = Modifier.align(Alignment.Center))
                    }
                }
                Column(if (phone) Modifier.fillMaxWidth() else Modifier.width(PlaylistListWidth), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    listOf("Local Playlists" to local, "Sync Hub Playlists" to fromHub).forEach { (heading, rows) ->
                        if (rows.isEmpty()) return@forEach
                        Box(Modifier.height(PlaylistHeadingHeight - 10.dp), contentAlignment = Alignment.CenterStart) {
                            Text(heading, fontSize = 15.sp, color = Muted)
                        }
                        // Keyed, so the highlight follows a playlist when the one in use moves to the top.
                        rows.forEach { playlist -> key(playlist.id) {
                            PlaylistRow(
                                playlist = playlist,
                                inUseBy = users[playlist.id],
                                focus = focus,
                                modifier = if (playlist.active) Modifier.bringIntoViewRequester(activeInView) else Modifier,
                                confirming = confirmDelete == playlist.id,
                                showLink = playlist.active && !opening && (ready || problem != null),
                                ready = ready,
                                onOpen = {
                                    val use = users[playlist.id]
                                    if (!playlist.active && use?.full == true) {
                                        refused = tf("In use by {users}. It is free two minutes after they stop watching.", "users" to use.users)
                                    } else {
                                        onOpen(playlist)
                                    }
                                },
                                onEdit = { onEdit(playlist) },
                                onAskDelete = { confirmDelete = playlist.id },
                                onKeep = { confirmDelete = null },
                                onDelete = {
                                    confirmDelete = null
                                    scope.launch {
                                        withContext(Dispatchers.IO) { store.deletePlaylist(playlist.id) }
                                        playlists = store.playlists()
                                        onDeleted()
                                        focus.last = null
                                        focus.of("add").tryFocus()
                                    }
                                },
                            )
                        } }
                        Spacer(Modifier.height(6.dp))
                    }
                }
            }
        }
    }
}

/** One playlist: its name over where it comes from, and Edit and Delete at the right when it is this device's own. */
@Composable
private fun PlaylistRow(
    playlist: PlaylistInfo,
    inUseBy: PlaylistUse?,
    focus: FocusMemory,
    modifier: Modifier,
    confirming: Boolean,
    showLink: Boolean,
    ready: Boolean,
    onOpen: () -> Unit,
    onEdit: () -> Unit,
    onAskDelete: () -> Unit,
    onKeep: () -> Unit,
    onDelete: () -> Unit,
) {
    val deleteFocus = remember { FocusRequester() }
    val keepFocus = remember { FocusRequester() }
    var asked by remember { mutableStateOf(false) }
    // The button with focus disappears, so choose where focus goes. Keep is the safe choice.
    LaunchedEffect(confirming) {
        withFrameNanos {}
        if (confirming) {
            asked = true
            keepFocus.tryFocus()
        } else if (asked) {
            asked = false
            deleteFocus.tryFocus()
        }
    }
    val phone = isPhone()
    val card = @Composable { modifier: Modifier ->
        FocusCard(
            onClick = onOpen,
            modifier = modifier.height(PlaylistRowHeight).remembered(focus, playlist.id),
            shape = RoundedCornerShape(10.dp),
            container = SurfaceRaised,
            edge = if (playlist.active) TextColor else SurfaceRaised,
            focusScale = 1.02f,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxSize().padding(horizontal = 14.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(playlist.name, fontSize = 16.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Note(
                        if (confirming) "Delete this playlist?" else playlistDetail(playlist),
                        when {
                            confirming -> Problem
                            playlist.fromHub -> HubYellow
                            else -> Muted
                        },
                        maxLines = 1,
                    )
                }
                // Who uses it elsewhere, in red at the right, beside the connection (#49).
                inUseBy?.let {
                    InUsePill(
                        if (phone) tf("In-Use by: {names}", "names" to it.names) else tf("In use by {users}", "users" to it.users),
                        Modifier.padding(start = 10.dp).widthIn(max = if (phone) 190.dp else 300.dp),
                    )
                }
                if (showLink) LinkPill(ready, Modifier.padding(start = 10.dp))
            }
        }
    }
    val actions = @Composable {
        if (!playlist.isDemo && !playlist.fromHub) {
            if (confirming) {
                ActionButton("Delete", Tone.Warning, Modifier.width(PlaylistButtonWidth), onDelete)
                ActionButton("Keep", modifier = Modifier.width(PlaylistButtonWidth).focusRequester(keepFocus), onClick = onKeep)
            } else {
                ActionButton("Edit", modifier = Modifier.width(PlaylistButtonWidth), onClick = onEdit)
                ActionButton("Delete", Tone.Warning, Modifier.width(PlaylistButtonWidth).focusRequester(deleteFocus), onAskDelete)
            }
        }
    }
    if (phone) {
        // Under the row on a phone, which has no room beside it.
        Column(verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = Alignment.End, modifier = modifier.fillMaxWidth()) {
            card(Modifier.fillMaxWidth())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { actions() }
        }
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically, modifier = modifier.fillMaxWidth()) {
            card(Modifier.weight(1f))
            actions()
        }
    }
}

/** Side by side, or one above the other on a phone. */
@Composable
private fun StackOnPhone(phone: Boolean, gap: androidx.compose.ui.unit.Dp, content: @Composable () -> Unit) {
    if (phone) {
        Column(verticalArrangement = Arrangement.spacedBy(gap), modifier = Modifier.fillMaxWidth()) { content() }
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(gap)) { content() }
    }
}

private fun playlistDetail(playlist: PlaylistInfo): String = when {
    playlist.isDemo -> "Built-in demo"
    playlist.fromHub -> "From the Sync Hub"
    playlist.expires != null -> tf("Expires {expires}", "expires" to playlist.expires)
    else -> "Your playlist"
}

/** Add a playlist, or change one when `editing` is set. */
@Composable
internal fun PlaylistFormScreen(store: PlaylistStore, editing: PlaylistInfo?, focus: FocusMemory, onSaved: (PlaylistInfo) -> Unit) {
    val saved = remember { editing?.let { store.playlistFields(it.id) } }
    var xtream by remember { mutableStateOf(saved?.xtream ?: true) }
    var name by remember { mutableStateOf(saved?.name.orEmpty()) }
    var host by remember { mutableStateOf(saved?.host.orEmpty()) }
    var username by remember { mutableStateOf(saved?.username.orEmpty()) }
    var password by remember { mutableStateOf(saved?.password.orEmpty()) }
    var m3uUrl by remember { mutableStateOf(saved?.m3uUrl.orEmpty()) }
    var epgUrl by remember { mutableStateOf(saved?.epgUrl.orEmpty()) }
    var problem by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    // Starting on the type this playlist already is. Anywhere else, the ring looks like the selection.
    RestoreFocus(focus, if (xtream) "xtream" else "m3u")
    // An old message must not sit there after the viewer has fixed what it was about.
    LaunchedEffect(xtream, name, host, username, password, m3uUrl, epgUrl) { problem = null }

    Screen {
        TopBar(if (editing == null) "Add Playlist" else "Edit Playlist")
        // The padding is inside the scrolling, which would otherwise cut off the top of a focused pill.
        Column(Modifier.fillMaxSize().padding(horizontal = 32.dp).verticalScroll(rememberScrollState()).padding(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Pill("Xtream Codes", selected = xtream, modifier = Modifier.remembered(focus, "xtream")) { xtream = true }
                Pill("M3U Link", selected = !xtream, modifier = Modifier.remembered(focus, "m3u")) { xtream = false }
            }
            TvTextField("Playlist Name", name, { name = it })
            if (xtream) {
                TvTextField("Host", host, { host = it }, keyboardType = KeyboardType.Uri)
                TvTextField("Username", username, { username = it })
                TvTextField("Password", password, { password = it }, secret = true)
            } else {
                TvTextField("M3U Link", m3uUrl, { m3uUrl = it }, keyboardType = KeyboardType.Uri)
            }
            TvTextField("Guide (EPG) Link, optional", epgUrl, { epgUrl = it }, keyboardType = KeyboardType.Uri)
            problem?.let { Note(it, Problem) }
            ActionButton("Save and Open", Tone.Primary) {
                val fields = PlaylistFields(name, xtream, host, username, password, m3uUrl, epgUrl)
                scope.launch {
                    try {
                        val id = withContext(Dispatchers.IO) {
                            if (editing == null) {
                                store.addPlaylist(fields)
                            } else {
                                store.updatePlaylist(editing.id, fields)
                                editing.id
                            }
                        }
                        store.playlists().firstOrNull { it.id == id }?.let(onSaved)
                    } catch (error: PlaylistException) {
                        problem = error.message
                    }
                }
            }
        }
    }
}

/**
 * A field the remote can pass over without opening the keyboard. Moving focus onto a
 * text field opens the keyboard straight away, so this only becomes one when OK is pressed.
 */
@Composable
internal fun TvTextField(
    label: String,
    value: String,
    onChange: (String) -> Unit,
    secret: Boolean = false,
    keyboardType: KeyboardType = KeyboardType.Text,
    modifier: Modifier = Modifier,
    onDone: () -> Unit = {},
) {
    val touch = isTouch()
    var editing by remember { mutableStateOf(false) }
    var returnFocus by remember { mutableStateOf(false) }
    val fieldFocus = remember { FocusRequester() }
    val rowFocus = remember { FocusRequester() }
    val shape = RoundedCornerShape(18.dp)

    if (editing) {
        val finish = {
            editing = false
            returnFocus = true
        }
        BackHandler(onBack = finish)
        LaunchedEffect(Unit) { fieldFocus.tryFocus() }
        var held by remember { mutableStateOf(false) }
        Column {
            Note(label)
            BasicTextField(
                value = value,
                onValueChange = onChange,
                singleLine = true,
                textStyle = FieldText,
                cursorBrush = SolidColor(Color.White),
                visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
                keyboardOptions = KeyboardOptions(
                    autoCorrectEnabled = false,
                    keyboardType = if (secret) KeyboardType.Password else keyboardType,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = {
                    finish()
                    onDone()
                }),
                modifier = Modifier
                    .fillMaxWidth()
                    .focusRequester(fieldFocus)
                    // A tap on another field moves on, which finishes this one.
                    .onFocusChanged {
                        if (touch && held && !it.isFocused) editing = false
                        held = it.isFocused
                    }
                    .background(FieldFill, shape)
                    .border(2.dp, FocusRing, shape)
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }
    } else {
        LaunchedEffect(returnFocus) {
            if (returnFocus) {
                rowFocus.tryFocus()
                returnFocus = false
            }
        }
        val shown = when {
            value.isEmpty() -> if (touch) "Tap to enter" else "Press OK to enter"
            secret -> "•".repeat(value.length)
            else -> value
        }
        FocusCard(
            onClick = { editing = true },
            modifier = modifier.fillMaxWidth().height(50.dp).focusRequester(rowFocus),
            shape = RoundedCornerShape(12.dp),
            container = FieldFill,
            focusScale = 1.01f,
        ) {
            Column(Modifier.align(Alignment.CenterStart).padding(horizontal = 16.dp)) {
                Text(label, fontSize = 11.sp, color = Muted)
                Text(shown, fontSize = 15.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

