package org.openiptv.player

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.imageLoader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import kotlinx.coroutines.launch
import uniffi.openiptv_mobile.Category
import uniffi.openiptv_mobile.languageChoices
import uniffi.openiptv_mobile.AboutSpan
import uniffi.openiptv_mobile.AboutBlock
import uniffi.openiptv_mobile.aboutPage
import uniffi.openiptv_mobile.versionLabel
import uniffi.openiptv_mobile.releasesPage
import uniffi.openiptv_mobile.dateStyleLabel
import uniffi.openiptv_mobile.dateStyles
import uniffi.openiptv_mobile.ChannelOrder
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.LiveFormat
import uniffi.openiptv_mobile.MoveStep
import uniffi.openiptv_mobile.PlaylistException
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.SyncCheck
import uniffi.openiptv_mobile.syncDefaults
import uniffi.openiptv_mobile.syncIsWholeAddress
import uniffi.openiptv_mobile.Preferences
import uniffi.openiptv_mobile.RefreshChoice

/** Names and wording follow the desktop's settings. */
internal enum class SettingsPage(val label: String) {
    Language("Language"),
    Live("Live Channel Settings"),
    ClearCache("Clear Cache"),
    Parental("Parental Control"),
    /** LiveTV, Movies, and Series in tabs (#45). */
    Hide("Hide & Reorder Categories"),
    History("Watch History"),
    Subtitles("Subtitle Settings"),
    Time("Date & Time"),
    Refresh("Refresh Playlists"),
    Tmdb("TMDB API"),
    Sync("Sync"),
    About("About"),
    Backup("Backup"),
    Update("Update"),
}

private const val ABOUT_SCROLL_STEP = 120f

/** The settings a Sync Hub sets, by their tiles' labels. */
private val HUB_PAGES = setOf(
    SettingsPage.Language.label, SettingsPage.Parental.label, SettingsPage.Time.label, SettingsPage.Refresh.label,
    SettingsPage.Live.label, SettingsPage.Subtitles.label, SettingsPage.Tmdb.label,
)

/** The same twelve tiles as the desktop, in the same places (#44, #45). */
@Composable
internal fun SettingsScreen(
    focus: FocusMemory,
    note: String?,
    onPage: (SettingsPage) -> Unit,
    onPlaylists: () -> Unit,
    onUpdate: () -> Unit,
    /** The Sync Hub sets this device's settings, so the tiles it manages show in its yellow. */
    managed: Boolean = false,
    /** "Skip profiles screen", shown while a Sync Hub profile is open. */
    skipProfiles: Boolean? = null,
    onSkipProfiles: (Boolean) -> Unit = {},
    /** The Home screen's layout (#106): the Modern Home Screen's rail and rows, or the classic tiles. Null on phones and tablets, which only have the classic Home. */
    modernHome: Boolean? = null,
    onModernHome: (Boolean) -> Unit = {},
) {
    RestoreFocus(focus, SettingsPage.Language.label)
    val page = { choice: SettingsPage -> choice.label to { onPage(choice) } }
    val playlists = "Change Playlists" to onPlaylists
    val update = "Update Now" to onUpdate
    if (isPhone()) {
        // Two a row, in the order #44 asks for on a phone.
        val pairs = listOf(
            listOf(playlists, page(SettingsPage.Refresh)),
            listOf(page(SettingsPage.Language), page(SettingsPage.Live)),
            listOf(page(SettingsPage.Parental), page(SettingsPage.Subtitles)),
            listOf(page(SettingsPage.History), page(SettingsPage.Hide)),
            listOf(page(SettingsPage.Time), page(SettingsPage.ClearCache)),
            listOf(page(SettingsPage.Tmdb), update),
        )
        PhoneSettings(pairs, focus, note, managed, skipProfiles, onSkipProfiles, onPage)
        return
    }
    val rows: List<List<Pair<String, () -> Unit>>> = listOf(
        listOf(page(SettingsPage.Language), page(SettingsPage.Time), playlists, page(SettingsPage.Refresh)),
        listOf(page(SettingsPage.Parental), page(SettingsPage.Subtitles), page(SettingsPage.Live), page(SettingsPage.Tmdb)),
        listOf(page(SettingsPage.History), page(SettingsPage.Hide), page(SettingsPage.ClearCache), update),
    )
    Screen {
        // The hub's note sits in the title bar, beside the title, in the hub's yellow (#111).
        TopBar("Settings") {
            note?.let { Text("-  $it", color = HubYellow, fontSize = 18.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
        Column(Modifier.fillMaxSize().padding(20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            rows.forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    row.forEach { (label, action) -> Tile(label, focus, Modifier.weight(1f), managed && label in HUB_PAGES, action) }
                }
            }
            // About, Sync, and Backup share the first column, so together they are a tile's width.
            // With one gap of three the grid's, the first slot is exactly a column of four.
            Row(horizontalArrangement = Arrangement.spacedBy(30.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.weight(1f)) {
                    // Three to a column leaves little room beside each word.
                    SlimButton("About", Modifier.weight(1f).remembered(focus, SettingsPage.About.label)) { onPage(SettingsPage.About) }
                    SlimButton("Sync", Modifier.weight(1f).remembered(focus, SettingsPage.Sync.label)) { onPage(SettingsPage.Sync) }
                    SlimButton("Backup", Modifier.weight(1f).remembered(focus, SettingsPage.Backup.label)) { onPage(SettingsPage.Backup) }
                }
                // The drop-down and the check box at the right; the hub's note is in the title bar (#111).
                Row(Modifier.weight(3f), horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Spacer(Modifier.weight(1f))
                    modernHome?.let { on ->
                        HomeLayoutSelect(on, Modifier.remembered(focus, "home-layout"), onModernHome)
                    }
                    skipProfiles?.let { on ->
                        SkipProfilesBox(on, Modifier.remembered(focus, "skip-profiles")) { onSkipProfiles(!on) }
                    }
                }
            }
            Spacer(Modifier.weight(1f))
            // A newer build from the Sync Hub, under the version it replaces.
            Updates.offer?.let { offer ->
                ActionButton(tf("Update to {version}", "version" to offer.version), Tone.Primary, Modifier.align(Alignment.CenterHorizontally).remembered(focus, SettingsPage.Update.label)) {
                    onPage(SettingsPage.Update)
                }
            }
            Note(remember { versionLabel() }, modifier = Modifier.align(Alignment.CenterHorizontally))
        }
    }
}

/**
 * Settings on a phone: the same tiles, two a row down a page that scrolls, in the phone's own
 * order. About, Sync, and Backup follow, then the hub's note and the profile check box.
 */
@Composable
private fun PhoneSettings(
    pairs: List<List<Pair<String, () -> Unit>>>,
    focus: FocusMemory,
    note: String?,
    managed: Boolean,
    skipProfiles: Boolean?,
    onSkipProfiles: (Boolean) -> Unit,
    onPage: (SettingsPage) -> Unit,
) {
    Screen {
        TopBar("Settings")
        Column(
            verticalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.fillMaxWidth().weight(1f).verticalScroll(rememberScrollState()).padding(16.dp),
        ) {
            pairs.forEach { pair ->
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    pair.forEach { (label, action) -> Tile(label, focus, Modifier.weight(1f), managed && label in HUB_PAGES, action) }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ActionButton("About", modifier = Modifier.weight(1f)) { onPage(SettingsPage.About) }
                ActionButton("Sync", modifier = Modifier.weight(1f)) { onPage(SettingsPage.Sync) }
                ActionButton("Backup", modifier = Modifier.weight(1f)) { onPage(SettingsPage.Backup) }
            }
            note?.let { Note(it, HubYellow, maxLines = 4) }
            skipProfiles?.let { on -> SkipProfilesBox(on, Modifier) { onSkipProfiles(!on) } }
        }
        // At the bottom, as on the desktop (#65): a newer build from the Sync Hub, else the
        // project's releases page, then the version in Home's own type.
        val context = LocalContext.current
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxWidth().padding(bottom = 10.dp, top = 4.dp),
        ) {
            val offer = Updates.offer
            if (offer != null) {
                ActionButton(tf("Update to {version}", "version" to offer.version), Tone.Primary) { onPage(SettingsPage.Update) }
            } else {
                ActionButton("Releases") { openPage(context, releasesPage()) }
            }
            Text(remember { versionLabel() }, fontFamily = HeavyFont, fontSize = 12.sp, color = Muted, textAlign = TextAlign.Center)
        }
    }
}

/** A web page in the device's browser, when it has one. */
internal fun openPage(context: android.content.Context, address: String) {
    runCatching {
        context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(address)).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

/** "Skip profiles screen": a check box inside a button's outline, as on the desktop. */
@Composable
private fun SkipProfilesBox(on: Boolean, modifier: Modifier, onClick: () -> Unit) =
    LabelledCheckBox("Skip profiles screen", on, modifier, onClick)

/** A check box and its words inside a button's outline, 40 dp tall like the buttons beside it. */
@Composable
fun LabelledCheckBox(label: String, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.height(40.dp), shape = RoundedCornerShape(8.dp), container = Color.Transparent, focused = SurfaceColor) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.Center).padding(horizontal = 10.dp)) {
            CheckSquare(on)
            Spacer(Modifier.width(10.dp))
            Text(label, fontSize = 15.sp, color = Color.White, maxLines = 1)
        }
    }
}

/**
 * The square of a check box, teal with a white tick when on. The tick is drawn, not a "✓", which
 * TV Material's 24sp lines pushed out of the square on a phone (#65).
 */
@Composable
internal fun CheckSquare(on: Boolean, modifier: Modifier = Modifier) {
    androidx.compose.foundation.Canvas(modifier.size(18.dp)) {
        val corner = androidx.compose.ui.geometry.CornerRadius(4.dp.toPx())
        val edge = 1.5.dp.toPx()
        if (on) {
            drawRoundRect(Teal, cornerRadius = corner)
            val unit = size.width / 18f
            val tick = androidx.compose.ui.graphics.Path().apply {
                moveTo(4.2f * unit, 9.4f * unit)
                lineTo(7.6f * unit, 12.8f * unit)
                lineTo(13.8f * unit, 5.6f * unit)
            }
            drawPath(tick, Color.White, style = androidx.compose.ui.graphics.drawscope.Stroke(width = 2.2f * unit, cap = androidx.compose.ui.graphics.StrokeCap.Round, join = androidx.compose.ui.graphics.StrokeJoin.Round))
        } else {
            drawRoundRect(
                Muted,
                topLeft = androidx.compose.ui.geometry.Offset(edge / 2, edge / 2),
                size = androidx.compose.ui.geometry.Size(size.width - edge, size.height - edge),
                cornerRadius = corner,
                style = androidx.compose.ui.graphics.drawscope.Stroke(width = edge),
            )
        }
    }
}

@Composable
private fun Tile(label: String, focus: FocusMemory, modifier: Modifier, fromHub: Boolean, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.height(68.dp).remembered(focus, label), container = SurfaceRaised, shape = RoundedCornerShape(12.dp)) {
        Text(label, fontSize = 14.sp, color = if (fromHub) HubYellow else TextColor, textAlign = TextAlign.Center, modifier = Modifier.align(Alignment.Center).padding(horizontal = 8.dp))
    }
}

/** A list of choices, like the desktop's radio rows. */
@Composable
private fun <T> Choices(options: List<Pair<T, String>>, chosen: T, focus: FocusMemory?, onChoose: (T) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        options.forEachIndexed { index, (value, label) ->
            val modifier = if (index == 0 && focus != null) Modifier.remembered(focus, "first") else Modifier
            FocusCard(
                onClick = { onChoose(value) },
                modifier = modifier.fillMaxWidth().height(40.dp),
                shape = RoundedCornerShape(8.dp),
                container = if (value == chosen) Teal else SurfaceRaised,
                focused = if (value == chosen) TealFocused else SurfaceRaised,
                focusScale = 1.01f,
            ) {
                Text(label, fontSize = 14.sp, color = Color.White, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
            }
        }
    }
}

@Composable
internal fun SettingsPageScreen(
    store: PlaylistStore,
    page: SettingsPage,
    focus: FocusMemory,
    onFormatChanged: () -> Unit,
    onBack: () -> Unit,
    askPin: ((Boolean) -> Unit) -> Unit,
    askNewPin: ((Boolean) -> Unit) -> Unit,
    onPaired: () -> Unit = {},
    syncMessage: String? = null,
    onHubRemoved: () -> Unit = {},
) {
    RestoreFocus(focus, "first")
    val managedBy = remember { store.managedBy() }
    val fromServer = when (page) {
        SettingsPage.Language, SettingsPage.Parental, SettingsPage.Time, SettingsPage.Refresh,
        SettingsPage.Live, SettingsPage.Subtitles, SettingsPage.Tmdb -> managedBy != null
        // Categories can be reordered and hidden here even when they come from the hub.
        else -> false
    }
    // A phone's pages are taller than its screen. Those with a list of their own scroll that list instead.
    val phone = isPhone()
    val scrolls = phone && page !in setOf(SettingsPage.Hide, SettingsPage.History, SettingsPage.About)
    // The section a Hide & Reorder Categories or Watch History tab shows.
    var section by rememberSaveable { mutableStateOf(Kind.LIVE) }
    Screen {
        TopBar(page.label)
        Column(
            Modifier.fillMaxSize().then(if (scrolls) Modifier.verticalScroll(rememberScrollState()) else Modifier).padding(if (phone) 16.dp else 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (fromServer) {
                Heading(tf("Managed by {managedBy}", "managedBy" to managedBy.orEmpty()), color = HubYellow)
                Note(tf("This comes from {managedBy}. Change it there, and it will update here.", "managedBy" to managedBy.orEmpty()), HubYellow)
                ActionButton("Back", modifier = Modifier.remembered(focus, "first"), onClick = onBack)
                return@Column
            }
            when (page) {
                SettingsPage.Sync -> SyncPage(store, focus, onPaired, syncMessage, askPin, onHubRemoved)
                SettingsPage.Language -> LanguagePage(store, focus)
                SettingsPage.Parental -> ParentalPage(store, focus, askPin, askNewPin)
                SettingsPage.Time -> TimePage(store, focus)
                SettingsPage.Refresh -> RefreshPage(store, focus)
                SettingsPage.Live -> LivePage(store, focus, onFormatChanged)
                SettingsPage.Subtitles -> SubtitlesPage(store, focus)
                SettingsPage.Hide -> {
                    SectionTabs(section, focus) { section = it }
                    key(section) { OrderHidePage(store, section, focus, askPin) }
                }
                SettingsPage.History -> {
                    SectionTabs(section, focus) { section = it }
                    key(section) {
                        val noun = tr(when (section) { Kind.LIVE -> "LiveTV"; Kind.MOVIE -> "movie"; else -> "series" })
                        HistoryPage(store, section, noun, focus, onBack)
                    }
                }
                SettingsPage.ClearCache -> CachePage(store, focus, onBack)
                SettingsPage.Tmdb -> TmdbPage(store, focus)
                SettingsPage.About -> AboutPage(focus, onBack)
                SettingsPage.Backup -> BackupPage(store, focus, askPin)
                SettingsPage.Update -> UpdatePage(focus, onBack)
            }
        }
    }
}

/** LiveTV, Movies, and Series atop Hide & Reorder Categories and Watch History (#45). */
@Composable
private fun SectionTabs(chosen: Kind, focus: FocusMemory, onChoose: (Kind) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        // The page opens on LiveTV, so its tab takes the highlight first.
        listOf(Kind.LIVE to "LiveTV", Kind.MOVIE to "Movies", Kind.SERIES to "Series").forEach { (kind, label) ->
            val key = if (kind == Kind.LIVE) "first" else "tab-$label"
            Pill(label, kind == chosen, Modifier.width(120.dp).remembered(focus, key)) { onChoose(kind) }
        }
    }
}

/** Pairs this TV with a Sync Hub, so its playlists and settings come from there. */
@Composable
private fun SyncPage(store: PlaylistStore, focus: FocusMemory, onPaired: () -> Unit, message: String?, askPin: ((Boolean) -> Unit) -> Unit, onHubRemoved: () -> Unit) {
    var status by remember { mutableStateOf(store.syncStatus()) }
    // A check that finds the hub removed this device drops its link, and the page asks to pair (#77).
    LaunchedEffect(message) { status = store.syncStatus() }
    val defaults = remember { syncDefaults() }
    var host by remember { mutableStateOf("") }
    var port by remember { mutableStateOf(defaults.port.toString()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var askServerPin by remember { mutableStateOf(false) }
    var confirmUnpair by remember { mutableStateOf(false) }
    // Removing the hub for good, with its playlists, as for one that is gone (#98).
    var removable by remember { mutableStateOf(store.syncRemovableHub()) }
    var confirmRemove by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val deviceName = remember { context.deviceName() }
    val locked = { action: () -> Unit ->
        if (store.parentalStatus().blocking) askPin { open -> if (open) action() } else action()
    }
    var connecting by remember { mutableStateOf(status.paired) }
    // The focused button goes away in each of these, and the remote needs somewhere to be.
    val keepFocus = remember { FocusRequester() }
    LaunchedEffect(status.paired, confirmUnpair, confirmRemove) {
        withFrameNanos {}
        if (confirmUnpair || confirmRemove) keepFocus.tryFocus() else focus.of("first").tryFocus()
    }
    val removeHub = {
        store.syncRemoveHub()
        status = store.syncStatus()
        removable = store.syncRemovableHub()
        confirmRemove = false
        confirmUnpair = false
        connecting = false
        onHubRemoved()
    }
    // Asked first, since it cannot be undone without a new access token.
    val removeQuestion: @Composable (String) -> Unit = { name ->
        Note(tf("Remove {serverName}? Its playlists go from this {deviceNoun}, and using it again needs a new access token. Your own playlists stay.", "serverName" to name, "deviceNoun" to deviceNoun()), maxLines = 3)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton("Remove", Tone.Warning, onClick = removeHub)
            ActionButton("Keep", modifier = Modifier.focusRequester(keepFocus)) { confirmRemove = false }
        }
    }

    // Standalone, or taking playlists and settings from a hub. Side by side, to leave room below.
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
        listOf(false to "Standalone", true to "Use Sync Hub").forEachIndexed { index, (connect, label) ->
            val chosen = connect == (status.paired || connecting)
            FocusCard(
                onClick = {
                    when {
                        // The link Standalone set aside comes back without pairing (#77).
                        connect && !status.paired && store.syncResume() -> {
                            status = store.syncStatus()
                            onPaired()
                        }
                        connect -> connecting = true
                        status.paired -> locked { confirmUnpair = true }
                        else -> connecting = false
                    }
                },
                modifier = (if (index == 0) Modifier.remembered(focus, "first") else Modifier).weight(1f).height(40.dp),
                shape = RoundedCornerShape(8.dp),
                container = if (chosen) Teal else SurfaceRaised,
                focused = if (chosen) TealFocused else SurfaceRaised,
                focusScale = 1.01f,
            ) {
                Text(label, fontSize = 14.sp, color = Color.White, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
            }
        }
    }

    if (status.paired) {
        val signedIn = status.signedInAs.isNotEmpty()
        Heading(if (signedIn) tf("Signed in to {serverName} as {signedInAs}", "serverName" to status.serverName, "signedInAs" to status.signedInAs) else tf("Paired with {serverName}", "serverName" to status.serverName))
        Note(status.address)
        Note(message ?: store.syncNote() ?: "", HubYellow, maxLines = 2)
        if (store.managedBy() != null) {
            val follows = if (signedIn) {
                "Your playlists, settings, favourites, and watch history come from there."
            } else {
                tf("Your playlists and settings come from there. Favourites and watch history stay on this {deviceNoun}.", "deviceNoun" to deviceNoun())
            }
            Note(follows, HubYellow, maxLines = 2)
        }
        // Standalone above asks this first, since a remote is easy to press by mistake.
        if (confirmUnpair) {
            Note(tf("Stop using {serverName}? This {deviceNoun} keeps its copy, and you can then edit it here. Use Sync Hub connects again without pairing.", "serverName" to status.serverName, "deviceNoun" to deviceNoun()), maxLines = 3)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ActionButton("Standalone", Tone.Warning) {
                    store.syncStandalone()
                    status = store.syncStatus()
                    confirmUnpair = false
                    connecting = false
                }
                ActionButton("Keep", modifier = Modifier.focusRequester(keepFocus)) { confirmUnpair = false }
            }
        } else if (confirmRemove) {
            removeQuestion(status.serverName)
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ActionButton("Refresh Settings", Tone.Primary, onClick = onPaired)
                ActionButton("Remove Sync Hub", Tone.Warning) { locked { confirmRemove = true } }
            }
            Note(tf("Choosing Standalone keeps a copy here to edit. Use Sync Hub then connects again without pairing, unless the hub removed this {deviceNoun}.", "deviceNoun" to deviceNoun()), maxLines = 2)
        }
        return
    }
    if (!connecting) {
        Note(tf("This {deviceNoun} keeps its own playlists and settings.", "deviceNoun" to deviceNoun()))
        // A hub Standalone set aside can still be removed, as when it is gone for good (#98).
        removable?.let { name ->
            if (confirmRemove) {
                removeQuestion(name)
            } else {
                Note(tf("{serverName} is set aside. Use Sync Hub connects to it again without pairing.", "serverName" to name))
                ActionButton(tf("Remove {serverName}", "serverName" to name), Tone.Warning) { locked { confirmRemove = true } }
            }
        }
        return
    }
    // A phone signs in with a username and password, from home or away, and needs no access token.
    if (isPhone()) {
        PhoneSignIn(store, deviceName) {
            status = store.syncStatus()
            onPaired()
        }
        return
    }

    Heading("Get playlists and settings from a Sync Hub")
    Note("Open the hub's admin page on a computer, and generate an access token. The hub should appear here. If it does not, enter the address it shows.", maxLines = 2)
    val servers = rememberSyncServers(store)
    if (servers.isEmpty()) {
        Note("Looking for Sync Hubs on this network...")
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            servers.forEach { server ->
                ActionButton("${server.name} (${server.host})", Tone.Primary) {
                    locked {
                        host = server.host
                        port = server.port.toString()
                        askServerPin = true
                    }
                }
            }
            // A hub's address behind a reverse proxy too (#99), once a hub, which also works away from home.
            servers.filter { it.url.isNotEmpty() }.distinctBy { it.url }.forEach { server ->
                ActionButton("${server.name} (${server.url})", Tone.Primary) {
                    locked {
                        host = server.url
                        askServerPin = true
                    }
                }
            }
        }
    }
    TvTextField("Sync Hub address", host, { host = it; problem = null }, keyboardType = KeyboardType.Uri)
    // A whole address, as hub.example.com behind a reverse proxy, needs no port (#99).
    val whole = syncIsWholeAddress(host)
    if (whole) {
        Note("No port is needed for this address.")
    } else {
        TvTextField("Port", port, { port = it; problem = null }, keyboardType = KeyboardType.Number)
    }
    problem?.let { Note(it, Problem) }
    ActionButton("Pair", Tone.Primary) {
        locked {
            when {
                host.isBlank() -> problem = "Enter the hub's address."
                !whole && port.trim().toUShortOrNull() == null -> problem = "Enter a port from 1 to 65535."
                else -> askServerPin = true
            }
        }
    }
    if (askServerPin) {
        SyncPinPrompt(onCancel = { askServerPin = false }) { pin ->
            try {
                val hubPort = port.trim().toUShortOrNull() ?: syncDefaults().port
                withContext(Dispatchers.IO) { store.syncPair(host.trim(), hubPort, pin, deviceName) }
                askServerPin = false
                status = store.syncStatus()
                onPaired()
                null
            } catch (error: PlaylistException) {
                error.message
            }
        }
    }
}

/**
 * Signs a phone in to a Sync Hub as a profile, by the hub's name behind a reverse proxy or its
 * address at home. The password never leaves the phone: the hub checks it in an exchange.
 */
@Composable
private fun PhoneSignIn(store: PlaylistStore, deviceName: String, onSignedIn: () -> Unit) {
    val scope = rememberCoroutineScope()
    var address by remember { mutableStateOf("") }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    Heading("Sign in to a Sync Hub")
    Note("Use your profile's name and password for the Sync Hub. Your playlists, favourites, and watch history then follow you.", maxLines = 3)
    // A hub on this network fills in its address (#44): by itself when it is the only one,
    // unless something is typed already, else by choosing it.
    val servers = rememberSyncServers(store)
    val found = { server: FoundServer -> if (server.port == syncDefaults().port) server.host else "${server.host}:${server.port}" }
    LaunchedEffect(servers.size) {
        if (servers.size == 1 && address.isBlank()) {
            address = found(servers.first())
            problem = null
        }
    }
    if (servers.isEmpty()) {
        Note("Looking for a Sync Hub on this network...")
    } else {
        // One under another: an address behind a reverse proxy is too long to share a phone's width.
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            servers.forEach { server ->
                ActionButton(server.name) {
                    address = found(server)
                    problem = null
                }
            }
            // Its address behind a reverse proxy (#99), which keeps working away from home.
            servers.filter { it.url.isNotEmpty() }.distinctBy { it.url }.forEach { server ->
                ActionButton("${server.name} (${server.url})") {
                    address = server.url
                    problem = null
                }
            }
        }
    }
    TvTextField("Sync Hub address", address, { address = it; problem = null }, keyboardType = KeyboardType.Uri)
    Note("Such as hub.example.com, or 192.168.1.20:8080 at home.")
    TvTextField("Username", username, { username = it; problem = null })
    TvTextField("Password", password, { password = it; problem = null }, secret = true)
    problem?.let { Note(it, Problem, maxLines = 3) }
    ActionButton(if (busy) "Signing In..." else "Sign In", Tone.Primary) {
        when {
            busy -> {}
            address.isBlank() -> problem = "Enter the Sync Hub's address."
            username.isBlank() || password.isEmpty() -> problem = "Enter your username and password."
            else -> {
                busy = true
                scope.launch {
                    problem = try {
                        withContext(Dispatchers.IO) { store.syncSignIn(address.trim(), username.trim(), password, deviceName) }
                        password = ""
                        onSignedIn()
                        null
                    } catch (error: PlaylistException) {
                        error.message
                    }
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun LanguagePage(store: PlaylistStore, focus: FocusMemory) {
    var preferences by remember { mutableStateOf(store.preferences()) }
    Heading("Language")
    // Each language by its own name, which is not a translated word.
    Choices(languageChoices().map { it.setting to it.name }, preferences.language, focus) {
        preferences = preferences.copy(language = it)
        store.setPreferences(preferences)
        Tr.follow(store)
    }
}

@Composable
private fun TimePage(store: PlaylistStore, focus: FocusMemory) {
    var preferences by remember { mutableStateOf(store.preferences()) }
    Heading("Time Format")
    Choices(listOf(false to "12 hour format", true to "24 hour format"), preferences.time24h, focus) {
        preferences = preferences.copy(time24h = it)
        store.setPreferences(preferences)
    }
    Spacer(Modifier.height(12.dp))
    Heading("Date Format")
    Choices(dateStyles().map { it to dateStyleLabel(it) }, preferences.dateStyle, null) {
        preferences = preferences.copy(dateStyle = it)
        store.setPreferences(preferences)
    }
}

@Composable
private fun RefreshPage(store: PlaylistStore, focus: FocusMemory) {
    var preferences by remember { mutableStateOf(store.preferences()) }
    Heading("Refresh Settings")
    Choices(
        listOf(
            RefreshChoice.EVERY_TIME to "Auto-Update Live, Movie & Series every time",
            RefreshChoice.DAILY to "Auto-Update Live, Movie & Series every day",
            RefreshChoice.TWO_DAYS to "Auto-Update Live, Movie & Series after 2 days",
        ),
        preferences.refresh,
        focus,
    ) {
        preferences = preferences.copy(refresh = it)
        store.setPreferences(preferences)
    }
    Note("The list always updates when the app starts. This sets how often it updates while the app stays open.")
}

@Composable
private fun LivePage(store: PlaylistStore, focus: FocusMemory, onFormatChanged: () -> Unit) {
    var preferences by remember { mutableStateOf(store.preferences()) }
    val save = { next: Preferences ->
        preferences = next
        store.setPreferences(next)
    }
    Heading("Live Stream Format")
    Choices(
        listOf(LiveFormat.DEFAULT to "Default", LiveFormat.MPEG_TS to "MPEGTS (.ts)", LiveFormat.HLS to "HLS (.m3u8)"),
        preferences.liveFormat,
        focus,
    ) {
        if (preferences.liveFormat != it) {
            save(preferences.copy(liveFormat = it))
            onFormatChanged()
        }
    }
    Note("Applies to Xtream playlists. M3U channels play the format the playlist lists.")
    Heading("Live Channel Sort")
    Choices(
        listOf(ChannelOrder.DEFAULT to "Default", ChannelOrder.A_TO_Z to "Order by A-Z", ChannelOrder.Z_TO_A to "Order by Z-A"),
        preferences.channelOrder,
        null,
    ) {
        if (preferences.channelOrder != it) {
            save(preferences.copy(channelOrder = it))
            onFormatChanged()
        }
    }
}

@Composable
private fun SubtitlesPage(store: PlaylistStore, focus: FocusMemory) {
    var preferences by remember { mutableStateOf(store.preferences()) }
    val save = { next: Preferences ->
        preferences = next
        store.setPreferences(next)
    }
    Heading("Subtitles")
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Pill("Enable Subtitle", preferences.subtitlesEnabled, Modifier.remembered(focus, "first")) {
            save(preferences.copy(subtitlesEnabled = !preferences.subtitlesEnabled))
        }
    }
    Heading("Subtitle Size")
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        ActionButton("-") { save(preferences.copy(subtitleSize = (preferences.subtitleSize - 4f).coerceAtLeast(12f))) }
        Text("${preferences.subtitleSize.toInt()}px", fontSize = 16.sp, color = TextColor)
        ActionButton("+") { save(preferences.copy(subtitleSize = (preferences.subtitleSize + 4f).coerceAtMost(72f))) }
    }
    Note("The player's CC button picks the language for each title.")
}

@Composable
private fun TmdbPage(store: PlaylistStore, focus: FocusMemory) {
    var key by remember { mutableStateOf(store.tmdbKey()) }
    TvTextField(
        "Access Token",
        key,
        {
            key = it
            store.setTmdbKey(it)
        },
        keyboardType = KeyboardType.Password,
        modifier = Modifier.remembered(focus, "first"),
    )
    Note("Enter your own TMDB read access token or API key. Without one, posters, plots, and cast are not looked up.")
}

/** Each row moves, locks, and hides one category, as on the desktop. */
@Composable
private fun OrderHidePage(store: PlaylistStore, kind: Kind, focus: FocusMemory, askPin: ((Boolean) -> Unit) -> Unit) {
    var categories by remember { mutableStateOf(runCatching { store.categories(kind, true) }.getOrDefault(emptyList())) }
    var status by remember { mutableStateOf(store.parentalStatus()) }
    // Lock marks and rows are read again after every change.
    var changes by remember { mutableStateOf(0) }
    // Locks on a synced playlist come from the hub, while order and hiding can change here.
    val hub = remember { store.managedBy()?.takeIf { store.activeIsSynced() } }
    var own by remember { mutableStateOf(store.categoriesAreOwn()) }
    val scope = rememberCoroutineScope()
    val reload = {
        categories = runCatching { store.categories(kind, true) }.getOrDefault(emptyList())
        own = store.categoriesAreOwn()
        changes += 1
    }
    if (status.blocking) {
        Note("Enter your PIN to change these categories.")
        ActionButton("Enter PIN", Tone.Primary, Modifier.remembered(focus, "pin")) {
            askPin {
                status = store.parentalStatus()
                reload()
            }
        }
        return
    }
    when {
        hub != null && own -> Note(tf("Your order stays when {hub} sends its settings again. Locks come from {hub}.", "hub" to hub), HubYellow)
        hub != null -> Note(tf("These follow {hub} until you change them here. Locks come from {hub}.", "hub" to hub), HubYellow)
        status.pinSet -> Note("Hide a category, or use the padlock to lock it behind your PIN.")
        else -> Note("Hide a category. To lock categories, first set a PIN under Parental Control.")
    }
    if (hub != null && own) {
        ActionButton("Use the Sync Hub's Order") {
            scope.launch {
                withContext(Dispatchers.IO) {
                    if (store.useHubCategories() && store.syncCheck() == SyncCheck.Ready) store.syncApply()
                }
                reload()
            }
        }
    }
    if (categories.isEmpty()) Note("No categories in this list.")
    val rows = categories.distinctBy { it.name }
    if (rows.isNotEmpty()) {
        // As the desktop's button: hides every category, or shows them all once all are hidden.
        val allHidden = rows.all { it.hidden }
        Row(Modifier.fillMaxWidth()) {
            Spacer(Modifier.weight(1f))
            Pill(if (allHidden) "Show All" else "Hide All", false, Modifier.width(104.dp)) {
                rows.forEach { store.setCategoryHidden(it, !allHidden) }
                reload()
            }
        }
    }
    LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        itemsIndexed(rows, key = { _, category -> category.name }) { index, category ->
            OrderHideRow(
                category = category,
                index = index,
                last = rows.lastIndex,
                locked = remember(category.name, changes) { store.isCategoryLocked(category) },
                canLock = status.pinSet && hub == null,
                firstModifier = if (index == 0) Modifier.remembered(focus, "rows") else Modifier,
                onMove = { step ->
                    store.moveCategory(category, step)
                    reload()
                },
                onLock = {
                    store.toggleCategoryLock(category)
                    reload()
                },
                onHide = {
                    store.setCategoryHidden(category, !category.hidden)
                    reload()
                },
            )
        }
    }
}

@Composable
private fun OrderHideRow(
    category: Category,
    index: Int,
    last: Int,
    locked: Boolean,
    canLock: Boolean,
    firstModifier: Modifier,
    onMove: (MoveStep) -> Unit,
    onLock: () -> Unit,
    onHide: () -> Unit,
) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth().height(44.dp)) {
        RowButton("▼", index < last, firstModifier) { onMove(MoveStep.DOWN) }
        RowButton("▲", index > 0) { onMove(MoveStep.UP) }
        RowButton("Top", index > 0) { onMove(MoveStep.TOP) }
        Text(category.name, fontSize = 15.sp, color = TextColor, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f).padding(horizontal = 10.dp))
        if (canLock) {
            MarkButton(if (locked) "Unlock" else "Lock", locked, size = 36.dp, onClick = onLock)
        }
        Pill(if (category.hidden) "Hidden" else "Shown", category.hidden, Modifier.width(104.dp), onHide)
    }
}

@Composable
private fun RowButton(label: String, enabled: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FocusCard(
        onClick = { if (enabled) onClick() },
        modifier = modifier.size(44.dp, 36.dp),
        shape = RoundedCornerShape(6.dp),
        container = SurfaceRaised,
    ) {
        Box(Modifier.align(Alignment.Center)) {
            Text(label, fontSize = 12.sp, color = if (enabled) Color.White else CardEdge)
        }
    }
}

@Composable
private fun HistoryPage(store: PlaylistStore, kind: Kind, noun: String, focus: FocusMemory, onBack: () -> Unit) {
    val titles = remember { store.historyTitles(kind) }
    var confirming by remember { mutableStateOf(false) }
    if (confirming) {
        Note(tf("This clears your {noun} history, along with Catch Up and Favourites for this section. This cannot be undone.", "noun" to noun))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton("Cancel", modifier = Modifier.remembered(focus, "cancel")) { confirming = false }
            ActionButton("Clear History", Tone.Warning) {
                store.clearHistory(kind)
                onBack()
            }
        }
        RestoreFocus(focus, "cancel")
        return
    }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        ActionButton("Close", modifier = Modifier.remembered(focus, "close"), onClick = onBack)
        ActionButton("Clear History", Tone.Warning) { confirming = true }
    }
    if (titles.isEmpty()) Note("Nothing here yet.")
    LazyColumn(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        items(titles) { Note(it, TextColor, maxLines = 1) }
    }
}

@Composable
private fun CachePage(store: PlaylistStore, focus: FocusMemory, onBack: () -> Unit) {
    val context = LocalContext.current
    Note("This clears the artwork cache and all history for Channels, Movies, and Series. Catch Up and Favourites are removed as well. This cannot be undone.")
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        ActionButton("Cancel", modifier = Modifier.remembered(focus, "first"), onClick = onBack)
        ActionButton("Clear Cache", Tone.Warning) {
            store.clearCache()
            context.imageLoader.memoryCache?.clear()
            context.imageLoader.diskCache?.clear()
            context.openIptvApp().artwork.clear()
            onBack()
        }
    }
}

/** FFmpeg's LGPL asks that its use be stated, and that people can get its source. */
@Composable
private fun ColumnScope.AboutPage(focus: FocusMemory, onBack: () -> Unit) {
    val blocks = remember { aboutPage() }
    ScrollingBlocks(blocks, focus)
    ActionButton("Back", onClick = onBack)
}

/**
 * A newer build from the Sync Hub: what changed, then Install, which downloads it from the hub
 * and hands it to Android, which asks to confirm. The first time, Android may ask to allow
 * OpenIPTV to install apps.
 */
@Composable
private fun ColumnScope.UpdatePage(focus: FocusMemory, onBack: () -> Unit) {
    val offer = Updates.offer
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var progress by remember { mutableStateOf<Int?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    if (offer == null) {
        Note("This is the newest version.")
        ActionButton("Back", modifier = Modifier.remembered(focus, "first"), onClick = onBack)
        return
    }
    Heading(tf("OpenIPTV {version}", "version" to offer.version))
    Note(tf("Installed now: {installed}. The update is {megabytes} MB, from your Sync Hub.", "installed" to remember { versionLabel() }, "megabytes" to offer.size.toLong() / 1_000_000))
    ScrollingBlocks(offer.notes, null)
    problem?.let { Note(it, Problem) }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        val busy = progress != null
        ActionButton(if (busy) "Downloading ${progress}%" else "Install", Tone.Primary, Modifier.remembered(focus, "first")) {
            if (busy) return@ActionButton
            problem = null
            progress = 0
            scope.launch {
                try {
                    val apk = Updates.download(context, offer) { progress = it }
                    Updates.install(context, apk)
                } catch (error: Exception) {
                    android.util.Log.w("OpenIPTV", "Update failed", error)
                    problem = tf("The update could not be downloaded. {message}", "message" to error.message.orEmpty()).trim()
                } finally {
                    progress = null
                }
            }
        }
        ActionButton("Back", onClick = onBack)
    }
}

/**
 * Backs up this TV's own playlists and settings, or restores them (#29). A TV has no files of its
 * own to reach, so a small page on this network does it: a phone or computer opens the address to
 * save the backup, or to send one back here.
 */
@Composable
private fun ColumnScope.BackupPage(store: PlaylistStore, focus: FocusMemory, askPin: ((Boolean) -> Unit) -> Unit) {
    var status by remember { mutableStateOf(store.parentalStatus()) }
    // A backup holds the locks and PIN, and restoring one replaces them.
    if (status.blocking) {
        Note("Enter your PIN to back up or restore.")
        ActionButton("Enter PIN", Tone.Primary, Modifier.remembered(focus, "first")) { askPin { status = store.parentalStatus() } }
        return
    }
    // The PIN's button is gone once it is entered, so the first field takes the highlight.
    RestoreFocus(focus, "first")
    val scope = rememberCoroutineScope()
    val activity = LocalContext.current as? android.app.Activity
    var address by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var password by remember { mutableStateOf("") }
    var repeat by remember { mutableStateOf("") }
    var made by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var received by remember { mutableStateOf<String?>(null) }
    var restorePassword by remember { mutableStateOf("") }
    var confirming by remember { mutableStateOf(false) }
    // The button pressed goes away as the question shows, and comes back if it fails, so the
    // highlight moves with them rather than leaving the page.
    var backToPassword by remember { mutableStateOf(0) }
    LaunchedEffect(confirming) {
        withFrameNanos {}
        if (confirming) focus.of("confirm").tryFocus()
    }
    LaunchedEffect(backToPassword) {
        withFrameNanos {}
        if (backToPassword > 0) focus.of("restore-password").tryFocus()
    }
    DisposableEffect(Unit) {
        runCatching { store.backupShareStart() }.onSuccess { address = it }.onFailure { problem = it.message }
        onDispose { store.backupShareStop() }
    }
    // A file sent from the page shows up within a second.
    LaunchedEffect(Unit) {
        while (true) {
            received = store.backupReceived()
            delay(1000)
        }
    }
    Note("On a phone or computer on the same network, open this address. It saves the backup there, or sends one back here. It works while this page is open.")
    Text(address ?: "Starting...", fontSize = 26.sp, color = Teal, fontWeight = FontWeight.Bold)
    Spacer(Modifier.height(6.dp))
    Heading("Make a Backup")
    Note("Your playlists with their logins, favourites, history, locks, and settings, sealed with a password. A Sync Hub sends its own playlists again.")
    // One under another on a phone, which has no room for three across.
    AcrossOrDown { share ->
        TvTextField("Password, at least 6 characters", password, { password = it }, secret = true, keyboardType = KeyboardType.Password, modifier = share.remembered(focus, "first"))
        TvTextField("Repeat the password", repeat, { repeat = it }, secret = true, keyboardType = KeyboardType.Password, modifier = share)
        ActionButton(if (busy && !confirming) "Working..." else "Make Backup", Tone.Primary) {
            if (busy) return@ActionButton
            busy = true
            problem = null
            scope.launch {
                runCatching { withContext(Dispatchers.IO) { store.backupMake(password, repeat) } }
                    .onSuccess { made = it; password = ""; repeat = "" }
                    .onFailure { problem = it.message }
                busy = false
            }
        }
    }
    made?.let { Note(tf("Ready. On the other device, choose Save Backup to keep {value}.", "value" to it), Teal) }
    Spacer(Modifier.height(6.dp))
    Heading("Restore a Backup")
    val from = received
    if (from == null) {
        Note("On the other device, choose a backup file and Send to OpenIPTV. It shows here when it arrives.")
    } else if (!confirming) {
        Note(tf("A backup made {from} arrived.", "from" to from))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            TvTextField("The backup's password", restorePassword, { restorePassword = it }, secret = true, keyboardType = KeyboardType.Password, modifier = Modifier.weight(1f).remembered(focus, "restore-password"))
            ActionButton("Restore", Tone.Primary) { if (restorePassword.isNotEmpty()) confirming = true }
        }
    } else {
        Note(tf("This replaces the playlists added on this {deviceNoun}, their favourites and history, and your settings with the backup's.", "deviceNoun" to deviceNoun()), Problem)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ActionButton(if (busy) "Restoring..." else "Replace Everything", Tone.Warning, Modifier.remembered(focus, "confirm")) {
                if (busy) return@ActionButton
                busy = true
                problem = null
                scope.launch {
                    runCatching { withContext(Dispatchers.IO) { store.backupRestore(restorePassword) } }
                        .onSuccess { activity?.recreate() }
                        .onFailure {
                            problem = it.message
                            confirming = false
                            backToPassword++
                        }
                    busy = false
                }
            }
            ActionButton("Keep What's Here") {
                confirming = false
                backToPassword++
            }
        }
    }
    problem?.let { Note(it, Problem) }
}

/** Text in a box that Up and Down scroll, and at its end they carry on to the buttons below. */
@Composable
private fun ColumnScope.ScrollingBlocks(blocks: List<AboutBlock>, focus: FocusMemory?) {
    val scroll = rememberScrollState()
    val scope = rememberCoroutineScope()
    var focused by remember { mutableStateOf(false) }
    Column(
        Modifier
            .weight(1f)
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(SurfaceRaised)
            .border(2.dp, if (focused) TealFocused else CardEdge, RoundedCornerShape(8.dp))
            .then(if (focus != null) Modifier.remembered(focus, "first") else Modifier)
            .onFocusChanged { focused = it.hasFocus }
            .onPreviewKeyEvent { event ->
                val step = when (event.key) {
                    Key.DirectionDown -> ABOUT_SCROLL_STEP
                    Key.DirectionUp -> -ABOUT_SCROLL_STEP
                    else -> return@onPreviewKeyEvent false
                }
                val room = if (step > 0) scroll.canScrollForward else scroll.canScrollBackward
                if (room && event.type == KeyEventType.KeyDown) scope.launch { scroll.animateScrollBy(step) }
                room
            }
            .focusable()
            .verticalScroll(scroll)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        blocks.forEach { block ->
            Text(
                aboutText(if (block.bullet) "\u2022  " else "", block.spans),
                color = if (block.heading > 0.toUByte()) Color.White else TextColor,
                fontSize = when (block.heading.toInt()) {
                    1 -> 20.sp
                    2 -> 17.sp
                    3 -> 15.sp
                    else -> 14.sp
                },
                fontWeight = if (block.heading > 0.toUByte()) FontWeight.Bold else FontWeight.Normal,
            )
        }
    }
}

private fun aboutText(prefix: String, spans: List<AboutSpan>) = buildAnnotatedString {
    append(prefix)
    spans.forEach { span ->
        if (span.bold) withStyle(SpanStyle(fontWeight = FontWeight.Bold, color = Color.White)) { append(span.text) } else append(span.text)
    }
}

@Composable
private fun ParentalPage(store: PlaylistStore, focus: FocusMemory, askPin: ((Boolean) -> Unit) -> Unit, askNewPin: ((Boolean) -> Unit) -> Unit) {
    var status by remember { mutableStateOf(store.parentalStatus()) }
    var message by remember { mutableStateOf<String?>(null) }
    val refresh = { status = store.parentalStatus() }

    if (!status.pinSet) {
        Note("Set a PIN to lock categories, channels, and titles. Locked content stays listed with a padlock and needs the PIN to open.", maxLines = 3)
        ActionButton("Set PIN", Tone.Primary, Modifier.remembered(focus, "first")) { askNewPin { refresh() } }
        return
    }
    if (status.blocking) {
        Note("Enter your PIN to change the lock settings.")
        ActionButton("Enter PIN", Tone.Primary, Modifier.remembered(focus, "first")) { askPin { refresh() } }
        return
    }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Pill("Enable parental lock", status.enabled, Modifier.remembered(focus, "first")) {
            store.setParentalEnabled(!status.enabled)
            refresh()
        }
        ActionButton("Change PIN") { askNewPin { refresh() } }
        ActionButton("Lock Adult Categories") {
            val added = runCatching { store.lockAdultCategories() }.getOrDefault(0u)
            message = if (added == 0u) "No new categories look adult." else tf("Locked {added} categories.", "added" to added)
            refresh()
        }
    }
    message?.let { Note(it, FocusRing) }
    Note("Lock categories under Hide & Reorder, and single channels or titles with their Lock button.", maxLines = 2)
}

/** Room for "Interface classique", the longest of its names, and the arrow (#111). */
private val LAYOUT_SELECT_WIDTH = 210.dp

/**
 * The Home screen's layout (#106): a drop-down with Classic Home Screen and Modern Home Screen,
 * opening under it with the one in use focused, as the Genre choice does.
 */
@Composable
private fun HomeLayoutSelect(modern: Boolean, modifier: Modifier, onModern: (Boolean) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val button = remember { FocusRequester() }
    val chosen = remember { FocusRequester() }
    val height = 44.dp
    val name = { isModern: Boolean -> if (isModern) "Modern Interface" else "Classic Interface" }
    Box {
        FocusCard(
            onClick = { open = true },
            modifier = modifier.width(LAYOUT_SELECT_WIDTH).height(height).focusRequester(button),
            shape = RoundedCornerShape(10.dp),
            container = if (open) SurfaceColor else SurfaceRaised,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 16.dp)) {
                Text(name(modern), color = Color.White, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                Text("▾", color = Color.White, fontSize = 16.sp, maxLines = 1)
            }
        }
        if (open) {
            androidx.compose.ui.window.Popup(
                alignment = Alignment.TopStart,
                offset = androidx.compose.ui.unit.IntOffset(0, with(androidx.compose.ui.platform.LocalDensity.current) { (height + 4.dp).roundToPx() }),
                onDismissRequest = { open = false },
                properties = androidx.compose.ui.window.PopupProperties(focusable = true),
            ) {
                LaunchedEffect(Unit) {
                    withFrameNanos {}
                    chosen.tryFocus()
                }
                Column(
                    Modifier.width(LAYOUT_SELECT_WIDTH).background(Panel, RoundedCornerShape(8.dp)).border(1.dp, CardEdge, RoundedCornerShape(8.dp)).padding(4.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    listOf(false, true).forEach { choice ->
                        val selected = choice == modern
                        FocusCard(
                            onClick = {
                                button.tryFocus()
                                open = false
                                if (choice != modern) onModern(choice)
                            },
                            modifier = Modifier.fillMaxWidth().height(40.dp).then(if (selected) Modifier.focusRequester(chosen) else Modifier),
                            shape = RoundedCornerShape(6.dp),
                            container = if (selected) Teal else Panel,
                            focused = if (selected) TealFocused else SurfaceRaised,
                            edge = Panel,
                            focusScale = 1f,
                        ) {
                            Text(name(choice), fontSize = 15.sp, color = Color.White, maxLines = 1, modifier = Modifier.align(Alignment.CenterStart).padding(horizontal = 14.dp))
                        }
                    }
                }
            }
        }
    }
}
