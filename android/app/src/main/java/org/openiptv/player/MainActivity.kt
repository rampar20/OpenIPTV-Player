package org.openiptv.player

import android.content.pm.ActivityInfo
import android.os.Bundle
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.Modifier
import android.os.Process
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.ResumeRow
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.PlaylistException
import uniffi.openiptv_mobile.PlaylistInfo
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.ProfileSynced
import uniffi.openiptv_mobile.SyncCheck
import uniffi.openiptv_mobile.syncRetrySeconds

private sealed class Route {
    val focus = FocusMemory()

    class Home : Route()
    class Browse(var kind: Kind) : Route()
    class Detail(val item: Item) : Route()
    class Favourites : Route()
    class CatchUp : Route()
    class Archive(val channel: Item) : Route()
    class Guide(val heading: String, val channels: List<Item>, val startRow: Int) : Route()
    class Playlists : Route()
    class PlaylistForm(val editing: PlaylistInfo?) : Route()
    class Settings : Route()
    class Page(val page: SettingsPage) : Route()
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val store = openIptvApp().store
        // Each time the app opens, it asks whose profile this is, unless Settings skips the list.
        // The store outlives the screen.
        if (savedInstanceState == null) store.relaunchProfiles()
        val form = form()
        // A phone browses upright. Its player turns to the side.
        if (form == Form.Phone) requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT
        setContent {
            CompositionLocalProvider(LocalForm provides form) {
                OpenIptvTheme {
                    // A phone or tablet draws under its status and navigation bars, so the
                    // screens keep clear of them. A TV has none.
                    Box(Modifier.fillMaxSize().background(Panel).then(if (form.touch) Modifier.safeDrawingPadding() else Modifier)) {
                        App(store)
                        // Over every screen: the account's connections are all in use.
                        ConnectionsFullDialog()
                        ConnectionsNoticeDialog()
                        // Over every screen: the Live TV preview played on with nothing pressed (#95).
                        StillWatchingDialog()
                    }
                }
            }
        }
    }

    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean {
        StillWatching.touched()
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
        StillWatching.touched()
        return super.dispatchTouchEvent(event)
    }
}

/**
 * "Are you still watching?" over the Live TV preview (#95): live TV played on for two and a
 * half hours with nothing pressed. Without Yes within a minute, the app closes.
 */
@Composable
private fun StillWatchingDialog() {
    val context = LocalContext.current
    var asking by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        (context as ComponentActivity).lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                if (!asking && context.openIptvApp().liveStream.playing() && StillWatching.due(context)) asking = true
                delay(5_000)
            }
        }
    }
    if (asking) StillWatchingPrompt(
        onYes = {
            StillWatching.touched()
            asking = false
        },
        onTimeUp = { Leaving.quit(context) },
    )
}

/** Opens a playlist by id, for the launch check, which runs inside the opener itself. */
private var launchOpen: ((String) -> Unit)? = null

/** The open playlist, as Home and the footer show it. */
private class Session {
    /** The launch's check that the open playlist has a connection free, done once (#40). */
    var launchChecked = false
    var name by mutableStateOf("None")
    var expires by mutableStateOf("Unknown")
    var opening by mutableStateOf(false)
    var ready by mutableStateOf(false)
    /** Goes up each time a playlist finishes opening. The built-in one is too quick for `opening` to show. */
    var opened by mutableStateOf(0)
    var problem by mutableStateOf<String?>(null)
    var browse by mutableStateOf(newBrowseStates())
    val search = TitleSearch()
    var syncMessage by mutableStateOf<String?>(null)
}

private fun newBrowseStates() = Kind.entries.associateWith { BrowseState() }

/**
 * Reloads each section's lists where the viewer is, for changes that can arrive while a section
 * is on screen, as on coming back from the player. New states would leave it blank.
 */
private fun Session.refreshLists() = browse.values.forEach { it.reload += 1 }

/**
 * After Back brings the viewer to Home, Home ignores Back until this long passes without one,
 * so a run of quick presses stops at Home.
 */
private const val EXIT_GUARD_MS = 600L

/** How often an open profile goes to the Sync Hub and comes back merged (#96). */
private const val PROFILE_SYNC_MS = 30_000L

/** The focus key of a section's tile on Home. */
private fun homeTileKey(kind: Kind) = when (kind) {
    Kind.LIVE -> "live"
    Kind.MOVIE -> "movies"
    Kind.SERIES -> "series"
}

/** Screens where changing what is listed will not pull it out from under the viewer. */
private fun Route.listsCanChange() = this is Route.Home || this is Route.Settings || this is Route.Playlists ||
    (this is Route.Page && page == SettingsPage.Sync)

@Composable
private fun App(store: PlaylistStore) {
    val stack = remember { mutableStateListOf<Route>(Route.Home()) }
    val session = remember { Session() }
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    var pinAsk by remember { mutableStateOf<((Boolean) -> Unit)?>(null) }
    var newPinAsk by remember { mutableStateOf<((Boolean) -> Unit)?>(null) }
    var time24h by remember { mutableStateOf(store.preferences().time24h) }

    // True for a moment after Back reaches Home. See EXIT_GUARD_MS.
    var justBackHome by remember { mutableStateOf(false) }

    val push = { route: Route -> stack.add(route) }
    // The window saying a playlist's connections are all in use offers Playlists.
    Connections.changePlaylist = { push(Route.Playlists()) }
    val pop = {
        if (stack.size > 1) {
            val closing = stack.removeAt(stack.lastIndex)
            if (stack.size == 1) justBackHome = true
            // Hiding, moving, or locking a category changes what the sections list.
            if (closing is Route.Page) session.browse = newBrowseStates()
            // Home highlights the tile of the section the viewer was last in, after any tab changes.
            val home = stack.last() as? Route.Home
            if (closing is Route.Browse && home != null) home.focus.last = homeTileKey(closing.kind)
        }
    }
    val askPin: ((Boolean) -> Unit) -> Unit = { pinAsk = it }
    val askNewPin: ((Boolean) -> Unit) -> Unit = { newPinAsk = it }

    // So opening a section does not wait on the panel. One request a section, once a load.
    val prepareSections = {
        scope.launch(Dispatchers.IO) {
            try {
                Kind.entries.forEach { kind -> store.categories(kind, false).firstOrNull()?.let { store.prefetch(it) } }
            } catch (error: PlaylistException) {
                // Opening the section says so.
            }
        }
    }
    // A panel that never answers should not keep the viewer from changing playlist.
    var loadingShown by remember { mutableStateOf(false) }
    LaunchedEffect(session.opening) {
        loadingShown = session.opening
        if (session.opening) {
            delay(SplashLimitMillis)
            loadingShown = false
        }
    }
    val open: (String) -> Unit = { id ->
        session.ready = false
        session.opening = true
        session.problem = null
        session.browse = newBrowseStates()
        session.search.clear()
        scope.launch {
            val found = store.playlists().firstOrNull { it.id == id }
            session.name = found?.name ?: "None"
            try {
                withContext(Dispatchers.IO) { store.openPlaylist(id) }
                session.expires = store.playlists().firstOrNull { it.id == id }?.expires ?: "Unknown"
                session.ready = true
                prepareSections()
            } catch (error: PlaylistException) {
                session.problem = tf("Could not load: {message}", "message" to error.message)
            }
            session.opening = false
            session.opened += 1
            // At launch, a playlist this user cannot watch now gives way to one they can (#40).
            if (!session.launchChecked && session.ready) {
                session.launchChecked = true
                val notice = withContext(Dispatchers.IO) { store.launchCheck() }
                if (notice != null) {
                    Connections.notice = notice.title to notice.message
                    if (notice.openId.isNotEmpty()) launchOpen?.invoke(notice.openId)
                }
            }
        }
    }
    launchOpen = open
    val openActive = {
        store.playlists().firstOrNull { it.active }?.let { open(it.id) }
    }
    // Stays on the list, as the desktop does, so the viewer sees whether it connected.
    val openFromForm: (PlaylistInfo) -> Unit = { playlist ->
        pop()
        (stack.last() as? Route.Playlists)?.focus?.last = playlist.id
        open(playlist.id)
    }
    // One at a time, unless a panel that never answers is holding things up.
    val openFromList: (PlaylistInfo) -> Unit = { playlist ->
        if (!loadingShown) open(playlist.id)
    }
    val openItem: (Item) -> Unit = { item -> push(Route.Detail(item)) }
    // Picks up a title stopped part way, from Home's Continue Watching or Catch Up.
    val resume: (ResumeRow) -> Unit = { row ->
        val play = { playTitle(context, row.item, watchId = row.watchId, parentId = row.parentId, startSeconds = row.positionSecs) }
        if (row.item.blocked) askPin { open -> if (open) play() } else play()
    }

    LaunchedEffect(Unit) { openActive() }

    // The screens below wait for this, so the remote cannot move around behind the logo.
    var showScreens by remember { mutableStateOf(false) }
    var splashDone by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        val icons = async { preloadHomeIcons(context) }
        delay(SplashMinimumMillis - (SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime()))
        withTimeoutOrNull(SplashLimitMillis) {
            snapshotFlow { session.ready || session.problem != null }.first { it }
        }
        withTimeoutOrNull(SplashIconLimitMillis) { icons.await() }
        showScreens = true
        repeat(SplashSettleFrames) { withFrameNanos {} }
        splashDone = true
    }
    // Read while drawing the splash, so the fade does not compose the whole app each frame.
    val splashOpacity = animateFloatAsState(if (splashDone) 0f else 1f, tween(SplashFadeMillis), label = "splash")
    val splashShowing by remember { derivedStateOf { splashOpacity.value > 0f } }
    val splashName = remember(session.opened) { store.playlists().firstOrNull { it.active }?.name }

    // Asks the Sync Hub each time the app comes back, including from the player.
    var syncKick by remember { mutableIntStateOf(0) }
    var syncReady by remember { mutableStateOf(false) }
    var newList by remember { mutableStateOf<String?>(null) }
    var syncApplied by remember { mutableIntStateOf(0) }
    // The Sync Hub's profiles. The list shows after the splash until one is chosen.
    var choosingProfile by remember { mutableStateOf(store.needsProfile()) }
    var profile by remember { mutableStateOf(store.currentProfile()) }
    // Counts changes to "Skip profiles screen", so Settings reads it again.
    var skipChanges by remember { mutableIntStateOf(0) }
    // Home's layout on a TV, chosen in Settings (#106): the classic tiles, or the rail and rows. Phones and tablets keep the classic Home.
    var modernHome by remember { mutableStateOf(store.modernHome()) }
    // Sends the open profile's changes and takes the hub's merged copy. Lists reload if it changed.
    val syncProfile = {
        scope.launch {
            val synced = withContext(Dispatchers.IO) { store.syncProfile() }
            if (synced != ProfileSynced.UNCHANGED) {
                session.refreshLists()
                syncApplied++
            }
            // Back on the hub's category order, which comes with a check.
            if (synced == ProfileSynced.CHECK_HUB) syncKick++
        }
    }
    // The open profile goes to the hub as soon as a favourite changes here, and every half
    // minute anyway, which brings back what its other devices changed (#96). Before, it went only
    // with a check, so another device could wait hours for a favourite.
    LaunchedEffect(ProfileNudge.count) {
        if (ProfileNudge.count > 0 && profile != null) syncProfile()
    }
    LaunchedEffect(Unit) {
        (context as ComponentActivity).lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                delay(PROFILE_SYNC_MS)
                if (store.currentProfile() != null) syncProfile()
            }
        }
    }
    LaunchedEffect(syncKick) {
        (context as ComponentActivity).lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var failures = 0u
            var managedBy = store.managedBy()
            while (true) {
                val check = withContext(Dispatchers.IO) { store.syncCheck() }
                // The server coming or going changes what can be edited here.
                if (store.managedBy() != managedBy) {
                    managedBy = store.managedBy()
                    syncApplied++
                }
                // Each check also carries the open profile's changes both ways, including what was
                // just watched, since this runs on coming back from the player.
                if (check !is SyncCheck.Offline && check !is SyncCheck.NotPaired) {
                    syncProfile()
                    // And whether the hub has a newer build of this app.
                    Updates.offer = withContext(Dispatchers.IO) { store.appUpdate() }
                    // And this device's own name, once it differs from what the hub has (#100).
                    val name = context.deviceName()
                    withContext(Dispatchers.IO) { store.syncTellName(name) }
                }
                choosingProfile = store.needsProfile()
                // A new picture or name for the open profile comes with the check.
                profile = store.currentProfile()
                when (check) {
                    SyncCheck.NotPaired, SyncCheck.NoChange -> {
                        session.syncMessage = null
                        break
                    }
                    SyncCheck.Ready -> {
                        session.syncMessage = null
                        syncReady = true
                        break
                    }
                    is SyncCheck.NewList -> {
                        session.syncMessage = null
                        newList = check.name
                        break
                    }
                    is SyncCheck.Removed -> {
                        session.syncMessage = check.message
                        break
                    }
                    is SyncCheck.Offline -> {
                        // The hub may have a new address, as after a new DHCP lease. Found on
                        // this network and proved to be the same hub, it is checked again at once.
                        val moved = findSyncHubs(context).any { (host, port) ->
                            withContext(Dispatchers.IO) { store.syncHubMoved(host, port) }
                        }
                        if (moved) continue
                        session.syncMessage = "Sync Hub offline. Using local settings."
                        failures++
                        delay(syncRetrySeconds(failures.toUInt()).toLong() * 1000)
                    }
                }
            }
        }
    }
    // What can be changed on these screens depends on whether the server still answers.
    val editing = stack.last().let { it is Route.Settings || it is Route.Playlists }
    LaunchedEffect(editing) {
        if (editing) syncKick++
    }
    val syncFree = stack.last().listsCanChange()
    LaunchedEffect(syncReady, syncFree) {
        if (syncReady && syncFree) {
            syncReady = false
            val reopen = store.syncApply()
            session.browse = newBrowseStates()
            syncApplied++
            // Profiles may have been turned on or off, or this one removed.
            choosingProfile = store.needsProfile()
            profile = store.currentProfile()
            if (reopen) openActive()
        }
    }
    val askAboutList = newList?.takeIf { syncFree }
    if (askAboutList != null) {
        NewListPrompt(
            name = askAboutList,
            onAccept = {
                newList = null
                val reopen = store.syncAccept()
                session.browse = newBrowseStates()
                syncApplied++
                choosingProfile = store.needsProfile()
                if (reopen) openActive()
            },
            onDecline = {
                newList = null
                store.syncUnpair()
                syncApplied++
                choosingProfile = false
                profile = null
            },
        )
    }
    // Follows the Playlist Refresh setting while the app stays open, as it can for days on
    // a TV. A failed update keeps what is open, so it says nothing until the next try.
    LaunchedEffect(Unit) {
        (context as ComponentActivity).lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                if (stack.last().listsCanChange() && !session.opening && store.refreshDue()) {
                    val active = store.playlists().firstOrNull { it.active }
                    if (active != null) {
                        try {
                            withContext(Dispatchers.IO) { store.openPlaylist(active.id) }
                            session.expires = store.playlists().firstOrNull { it.id == active.id }?.expires ?: "Unknown"
                            session.browse = newBrowseStates()
                            session.problem = null
                            session.ready = true
                            prepareSections()
                        } catch (error: PlaylistException) {
                            // Tried again by the same check, later.
                        }
                    }
                }
                delay(60_000)
            }
        }
    }
    LaunchedEffect(Unit) {
        val artwork = context.openIptvApp().artwork
        while (true) {
            delay(500)
            withContext(Dispatchers.IO) { store.artworkUpdates() }.forEach { artwork[it.id] = it }
        }
    }
    if (stack.size > 1) BackHandler(enabled = stack.last() !is Route.Browse) { pop() }
    // A Back pressed in quick succession after the one that reached Home would leave the app,
    // and the press after that reaches the TV's home screen, which takes it as moving to its top
    // bar instead of staying on OpenIPTV's icon. So Home ignores Back until the presses pause.
    var ignoredBacks by remember { mutableIntStateOf(0) }
    LaunchedEffect(justBackHome, ignoredBacks) {
        if (justBackHome) {
            delay(EXIT_GUARD_MS)
            justBackHome = false
        }
    }
    // Back on Home asks before the app closes for good, on a TV (#95). Handlers declared later
    // come first, so the guard below and Home's own, which ends a search, still have Back first.
    var askQuit by remember { mutableStateOf(false) }
    val tv = LocalForm.current == Form.Tv
    BackHandler(enabled = tv && stack.size == 1 && !justBackHome && !askQuit) { askQuit = true }
    BackHandler(enabled = justBackHome && stack.size == 1) { ignoredBacks += 1 }
    if (askQuit) QuitDialog(onQuit = { Leaving.quit(context) }, onStay = { askQuit = false })

    // Every top bar shows the open profile, and pressing it brings up the profile list. A
    // device signed in as its profile has no other to open, so its circle only shows who (#101).
    val signedIn = remember(profile, syncApplied) { store.syncStatus().signedInAs.isNotEmpty() }
    val badge = profile?.takeIf { !choosingProfile }?.let { open ->
        ProfileBadge(open, onClick = if (signedIn) null else {
            {
                // Sends what this profile changed before another opens.
                syncProfile()
                store.switchProfile()
                choosingProfile = true
            }
        })
    }
    if (showScreens && choosingProfile) {
        ProfileScreen(store) {
            // Everything starts again from Home with this profile's lists.
            choosingProfile = false
            profile = store.currentProfile()
            while (stack.size > 1) stack.removeAt(stack.lastIndex)
            stack[0] = Route.Home()
            session.browse = newBrowseStates()
            session.search.clear()
            syncApplied++
            // Checks the hub, which also brings this profile's latest copy.
            syncKick++
        }
    }
    // The Modern Interface keeps the rail on the screens it opens (#108). Each replaces whatever
    // is above Home, so Back from any of them goes to Home, as from the classic sections.
    val railed = modernHome && tv
    val railTo = { route: Route ->
        while (stack.size > 1) stack.removeAt(stack.lastIndex)
        push(route)
    }
    val railHome = { while (stack.size > 1) pop() }
    val railResumable by produceState(false, railed, stack.lastOrNull(), session.ready) {
        value = railed && session.ready && withContext(Dispatchers.IO) { runCatching { store.resumeRows() }.getOrDefault(emptyList()) }.isNotEmpty()
    }
    fun railActions(onSection: (Kind) -> Unit) = RailActions(
        playlistName = session.name,
        expires = store.playlists().firstOrNull { it.active }?.expires ?: session.expires,
        resumable = railResumable,
        onSearch = {
            railHome()
            session.search.pageOpen = true
        },
        onHome = railHome,
        onSection = onSection,
        onCatchUp = { railTo(Route.CatchUp()) },
        onFavourites = { railTo(Route.Favourites()) },
        onPlaylists = { railTo(Route.Playlists()) },
        onSettings = { railTo(Route.Settings()) },
        onUpdate = { push(Route.Page(SettingsPage.Update)) },
    )
    val railSection: (Kind) -> Unit = { kind ->
        session.browse = newBrowseStates()
        session.browse.getValue(kind).enterTitles = true
        railTo(Route.Browse(kind))
    }
    @Composable
    fun Railed(place: RailPlace, focus: FocusMemory, content: @Composable () -> Unit) {
        if (railed) WithRail(place, railActions(railSection), focus, content = content) else content()
    }
    if (showScreens && !choosingProfile) CompositionLocalProvider(LocalProfileBadge provides badge, LocalBack provides pop.takeIf { stack.size > 1 }) { when (val route = stack.last()) {
        is Route.Home -> {
            // A new install, or one whose playlists were all removed (#75).
            var askFirst by remember { mutableStateOf(false) }
            LaunchedEffect(session.ready) {
                if (session.ready && !FirstPlaylist.asked && store.playlists().all { it.isDemo }) {
                    FirstPlaylist.asked = true
                    askFirst = true
                }
            }
            if (askFirst) FirstPlaylistDialog(
                onYes = {
                    askFirst = false
                    push(Route.PlaylistForm(null))
                },
                onNo = { askFirst = false },
            )
            val onSection: (Kind) -> Unit = {
                session.browse = newBrowseStates()
                session.browse.getValue(it).enterTitles = true
                push(Route.Browse(it))
            }
            // The rail, header, and rows (docs/plans/OpenIPTV.md) when Settings chose the Modern Home Screen.
            if (modernHome && tv) NewHomeScreen(
                store = store,
                search = session.search,
                focus = route.focus,
                playlistName = session.name,
                expires = store.playlists().firstOrNull { it.active }?.expires ?: session.expires,
                status = session.problem ?: session.syncMessage ?: if (session.opening) "Loading playlist..." else null,
                statusIsProblem = session.problem != null,
                ready = session.ready,
                onRetry = { openActive() },
                onSection = onSection,
                // A category row's View All opens its section on that category.
                onCategory = { category ->
                    session.browse = newBrowseStates()
                    session.browse.getValue(category.kind).category = category
                    push(Route.Browse(category.kind))
                },
                onFound = {
                    session.browse = newBrowseStates()
                    push(Route.Browse(it))
                },
                onOpen = openItem,
                onPlayChannel = { channel, channels ->
                    val play = { playTitle(context, channel, channels = channels) }
                    if (channel.blocked) askPin { open -> if (open) play() } else play()
                },
                onResume = resume,
                onSettings = { push(Route.Settings()) },
                onPlaylists = { push(Route.Playlists()) },
                onCatchUp = { push(Route.CatchUp()) },
                onFavourites = { push(Route.Favourites()) },
                onUpdate = { push(Route.Page(SettingsPage.Update)) },
            ) else HomeScreen(
                store = store,
                search = session.search,
                focus = route.focus,
                playlistName = session.name,
                // Read again each time, since it is written in the date format Settings may change.
                expires = store.playlists().firstOrNull { it.active }?.expires ?: session.expires,
                status = session.problem ?: session.syncMessage ?: if (session.opening) "Loading playlist..." else null,
                statusIsProblem = session.problem != null,
                ready = session.ready,
                onRetry = { openActive() },
                onSection = {
                    // From Home, a section opens on its usual category, as on the desktop, with its
                    // first title focused.
                    session.browse = newBrowseStates()
                    session.browse.getValue(it).enterTitles = true
                    push(Route.Browse(it))
                },
                onFound = {
                    // The search box's text comes along, so the section opens filtered.
                    session.browse = newBrowseStates()
                    push(Route.Browse(it))
                },
                onSettings = { push(Route.Settings()) },
                onPlaylists = { push(Route.Playlists()) },
                onCatchUp = { push(Route.CatchUp()) },
                onFavourites = { push(Route.Favourites()) },
                onUpdate = { push(Route.Page(SettingsPage.Update)) },
            )
        }
        is Route.Browse -> {
            val onSection = { kind: Kind -> stack[stack.lastIndex] = Route.Browse(kind) }
            // With the rail, each section is a new screen that starts on its category, so the
            // rail closes behind the choice (#108).
            if (railed) key(route) {
                BrowseRoute(store, route, session, time24h, railSection, { push(it) }, pop, openItem, askPin, railActions(railSection))
            } else BrowseRoute(store, route, session, time24h, onSection, { push(it) }, pop, openItem, askPin, null)
        }
        is Route.Detail -> DetailScreen(store, route.item, route.focus, askPin)
        is Route.Favourites -> Railed(RailPlace.Favourites, route.focus) { FavouritesScreen(store, route.focus, openItem, askPin) }
        is Route.CatchUp -> Railed(RailPlace.CatchUp, route.focus) {
            CatchUpScreen(
                store,
                route.focus,
                onOpen = resume,
                onArchive = { push(Route.Archive(it)) },
            )
        }
        is Route.Archive -> ArchiveScreen(store, route.channel, time24h, route.focus, askPin)
        is Route.Guide -> GuideScreen(store, route.heading, route.channels, route.startRow, time24h, askPin)
        is Route.Playlists -> key(syncApplied) { Railed(RailPlace.Playlists, route.focus) {
            PlaylistsScreen(
                store = store,
                focus = route.focus,
                notice = remember { store.startupNotice() },
                onOpen = openFromList,
                onAdd = { push(Route.PlaylistForm(null)) },
                onAddHub = { push(Route.Page(SettingsPage.Sync)) },
                onEdit = { push(Route.PlaylistForm(it)) },
                onDeleted = { openActive() },
                opening = session.opening,
                opened = session.opened,
                ready = session.ready,
                problem = session.problem,
            )
        } }
        is Route.PlaylistForm -> PlaylistFormScreen(store, route.editing, route.focus, openFromForm)
        is Route.Settings -> Railed(RailPlace.Settings, route.focus) { SettingsScreen(
            route.focus,
            note = remember(syncApplied) { store.syncNote() },
            onPage = { push(Route.Page(it)) },
            onPlaylists = { push(Route.Playlists()) },
            // Refreshes the playlist where it is, and asks the Sync Hub for a newer app (#34).
            // Settings stays open: the Update page if there is one, else a short "No update available".
            onUpdate = {
                openActive()
                scope.launch {
                    val offer = withContext(Dispatchers.IO) { runCatching { store.appUpdate() }.getOrNull() }
                    Updates.offer = offer
                    if (offer != null) {
                        push(Route.Page(SettingsPage.Update))
                    } else {
                        android.widget.Toast.makeText(context, tr("No update available"), android.widget.Toast.LENGTH_SHORT).show()
                    }
                }
            },
            managed = remember(syncApplied) { store.managedBy() != null },
            // A device signed in as its profile never shows the list, so it has nothing to skip.
            skipProfiles = remember(skipChanges, syncApplied, profile) { store.skipsProfileList() }.takeIf { profile != null && store.syncStatus().signedInAs.isEmpty() },
            onSkipProfiles = { on ->
                store.setSkipProfileList(on)
                skipChanges++
            },
            modernHome = modernHome.takeIf { tv },
            onModernHome = { on ->
                store.setModernHome(on)
                modernHome = on
            },
        ) }
        is Route.Page -> key(syncApplied) {
            SettingsPageScreen(
                store = store,
                page = route.page,
                focus = route.focus,
                onFormatChanged = { openActive() },
                onBack = {
                    time24h = store.preferences().time24h
                    pop()
                },
                askPin = askPin,
                askNewPin = askNewPin,
                onPaired = { syncKick++ },
                syncMessage = session.syncMessage,
                // The hub's playlists went with it (#98), so the open one may have changed.
                onHubRemoved = {
                    session.syncMessage = null
                    choosingProfile = false
                    profile = null
                    syncApplied++
                    openActive()
                },
            )
        }
    } }

    pinAsk?.let { reply ->
        PinPrompt(store) { opened ->
            pinAsk = null
            // What is locked looks different once the PIN is in.
            if (opened) session.refreshLists()
            reply(opened)
        }
    }
    newPinAsk?.let { reply ->
        NewPinPrompt(store) { done ->
            newPinAsk = null
            reply(done)
        }
    }
    time24h = store.preferences().time24h
    // A language the Sync Hub sets arrives with its other settings.
    Tr.follow(store)
    if (showScreens && loadingShown) LoadingOverlay()
    if (splashShowing) SplashScreen(splashName) { splashOpacity.value }
}

/** A section, with or without the rail (#108). */
@Composable
private fun BrowseRoute(
    store: PlaylistStore,
    route: Route.Browse,
    session: Session,
    time24h: Boolean,
    onSection: (Kind) -> Unit,
    push: (Route) -> Unit,
    pop: () -> Unit,
    openItem: (Item) -> Unit,
    askPin: ((Boolean) -> Unit) -> Unit,
    rail: RailActions?,
) = BrowseScreen(
    store = store,
    kind = route.kind,
    states = session.browse,
    search = session.search,
    focus = route.focus,
    time24h = time24h,
    onSection = onSection,
    onSettings = { push(Route.Settings()) },
    onPlaylists = { push(Route.Playlists()) },
    onHome = pop,
    onOpen = openItem,
    onArchive = { push(Route.Archive(it)) },
    onGuide = { heading, channels, startRow -> push(Route.Guide(heading, channels, startRow)) },
    askPin = askPin,
    rail = rail,
)
