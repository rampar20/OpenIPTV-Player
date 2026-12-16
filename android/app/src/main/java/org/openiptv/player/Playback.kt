package org.openiptv.player

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import android.util.Log
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLivePlaybackSpeedControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.TimeshiftSession
import uniffi.openiptv_mobile.canTimeshift

private const val DEFAULT_USER_AGENT = "Mozilla/5.0 (Linux; Android) OpenIPTV-Player/0.1"

/**
 * ExoPlayer sets a stream's headers itself, so the desktop's local proxy is not needed.
 * The device's own decoders come first, and FFmpeg covers audio they cannot play.
 */
@OptIn(UnstableApi::class)
internal fun buildPlayer(context: Context, userAgent: String?, referrer: String?): ExoPlayer {
    val http = DefaultHttpDataSource.Factory()
        .setAllowCrossProtocolRedirects(true)
        .setUserAgent(userAgent ?: DEFAULT_USER_AGENT)
    referrer?.let { http.setDefaultRequestProperties(mapOf("Referer" to it)) }
    // A live channel that fell behind by a stall or a reconnect works its way back to its usual
    // distance from live, a little faster than real time, instead of staying behind for good,
    // which left the preview behind what full screen showed (#84).
    val catchUp = DefaultLivePlaybackSpeedControl.Builder()
        .setFallbackMaxPlaybackSpeed(LIVE_CATCH_UP_SPEED)
        .setTargetLiveOffsetIncrementOnRebufferMs(0)
        .build()
    return ExoPlayer.Builder(context, DefaultRenderersFactory(context).setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON))
        .setMediaSourceFactory(DefaultMediaSourceFactory(http))
        .setLivePlaybackSpeedControl(catchUp)
        .build()
        .also {
            it.addListener(HoldWhereResumed(it))
            // English plays whenever the stream has it, not the file's first track (#113).
            it.trackSelectionParameters = it.trackSelectionParameters.buildUpon().setPreferredAudioLanguages(AUDIO_PREFERRED).build()
        }
}

/** What plays when the viewer has chosen no language, as core's `audio::PREFERRED`. */
internal const val AUDIO_PREFERRED = "en"

/** The most a live channel speeds up to get back to its usual distance from live. */
private const val LIVE_CATCH_UP_SPEED = 1.04f

/**
 * A live channel the viewer paused and plays again carries on from where it was, at that distance
 * from live, rather than creeping back towards live: seeking to where it is tells the player so.
 */
@OptIn(UnstableApi::class)
private class HoldWhereResumed(private val player: ExoPlayer) : Player.Listener {
    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
        if (playWhenReady && reason == Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST && behindLiveMs(player) > AT_LIVE_MS) {
            player.seekTo(player.currentPosition)
        }
    }
}

/** How much of a live channel is kept for going back: the newest half hour, within the space below. */
private const val TIMESHIFT_MINUTES = 30u
private const val TIMESHIFT_MOST_MB = 256L
private const val TIMESHIFT_LEAST_MB = 64L

/**
 * What the player opens for a stream. A live MPEG-TS channel goes through a recording on this
 * device (#27), so it can pause, go back, and return to live; anything else is opened as it is.
 */
internal class Source(val item: MediaItem, private val timeshift: TimeshiftSession?) {
    val recorded get() = timeshift != null

    fun close() {
        timeshift?.stop()
        timeshift?.close()
    }
}

internal fun sourceFor(context: Context, url: String, userAgent: String?, referrer: String?, live: Boolean): Source {
    if (live && canTimeshift(url)) {
        try {
            val folder = java.io.File(context.cacheDir, "timeshift")
            // A twentieth of the free space, so a full device is not filled further.
            val free = folder.apply { mkdirs() }.usableSpace / (1024 * 1024)
            val megabytes = (free / 20).coerceIn(TIMESHIFT_LEAST_MB, TIMESHIFT_MOST_MB).toUInt()
            val session = TimeshiftSession.start(url, userAgent, referrer, folder.path, megabytes, TIMESHIFT_MINUTES)
            val item = MediaItem.Builder().setUri(session.playlistUrl()).setMimeType(MimeTypes.APPLICATION_M3U8).build()
            return Source(item, session)
        } catch (error: Exception) {
            Log.w("OpenIPTV", "Could not record the channel, so it plays without going back", error)
        }
    }
    return Source(MediaItem.fromUri(url), null)
}

/** How far a live channel plays behind the newest it has, in milliseconds. */
internal fun behindLiveMs(player: Player): Long {
    if (!player.isCurrentMediaItemLive || player.duration == androidx.media3.common.C.TIME_UNSET) return 0
    return (player.duration - player.currentPosition).coerceAtLeast(0)
}

/** How far behind live the viewer is, leaving out the few seconds that live itself is held back. */
internal fun behindViewerMs(player: Player): Long = (behindLiveMs(player) - LIVE_HOLD_BACK_MS).coerceAtLeast(0)

/** The recording's playlist holds the player this far behind its newest part (`HOLD_BACK_SECS`). */
private const val LIVE_HOLD_BACK_MS = 8_000L

/** Within this of the newest part, a recorded channel counts as live: its hold-back and a little more. */
internal const val AT_LIVE_MS = 14_000L

/**
 * Keeps a live channel going. Panels close an MPEG-TS connection now and then, which ExoPlayer
 * takes as the end of the video, so the picture would hold its last frame until the viewer picked
 * the channel again. A live stream that ends, fails, or buffers too long reconnects at the live
 * point instead, a little later each time, and gives up after a few tries that never get going.
 */
@OptIn(UnstableApi::class)
internal class LiveRecovery(private val player: ExoPlayer) : Player.Listener {
    private val handler = Handler(Looper.getMainLooper())
    private var tries = 0
    private val reconnect = Runnable {
        if (player.playWhenReady) {
            player.stop()
            player.seekToDefaultPosition()
            player.prepare()
        }
    }
    private val stalled = Runnable { retry() }
    private val settled = Runnable { tries = 0 }

    /** True once it has stopped trying, so the screen can say the stream failed. */
    val gaveUp get() = tries > MAX_TRIES

    init {
        player.addListener(this)
    }

    override fun onPlaybackStateChanged(state: Int) {
        handler.removeCallbacks(stalled)
        handler.removeCallbacks(settled)
        when (state) {
            Player.STATE_ENDED -> retry()
            Player.STATE_BUFFERING -> if (player.playWhenReady) handler.postDelayed(stalled, STALL_MS)
            Player.STATE_READY -> handler.postDelayed(settled, SETTLED_MS)
            else -> {}
        }
    }

    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
        if (!playWhenReady) handler.removeCallbacks(stalled)
        else if (player.playbackState == Player.STATE_BUFFERING) handler.postDelayed(stalled, STALL_MS)
    }

    override fun onPlayerError(error: PlaybackException) {
        retry()
    }

    private fun retry() {
        handler.removeCallbacks(stalled)
        if (!player.playWhenReady) return
        tries += 1
        if (gaveUp) return
        Log.i(TAG, "Live stream stopped, reconnecting (try $tries)")
        handler.removeCallbacks(reconnect)
        // The first try goes at once, since a panel closing the connection is the usual cause.
        handler.postDelayed(reconnect, RETRY_MS * (tries - 1))
    }

    /** A paused stream that the viewer starts again gets a fresh set of tries. */
    fun reset() {
        tries = 0
    }

    fun close() {
        handler.removeCallbacksAndMessages(null)
        player.removeListener(this)
    }

    private companion object {
        const val TAG = "OpenIPTV"
        const val MAX_TRIES = 5
        const val RETRY_MS = 1_000L
        /** Buffering this long while meant to play counts as a stalled connection. */
        const val STALL_MS = 20_000L
        /** Playing this long means the stream recovered, so the count starts again. */
        const val SETTLED_MS = 10_000L
    }
}

/**
 * The live stream playing now. The preview and full screen share it, because stopping a stream
 * and opening it again can cost several seconds on a panel, while handing it over costs nothing.
 */
@OptIn(UnstableApi::class)
internal class LiveStream(private val onIdle: () -> Unit = {}) {
    private var url: String? = null
    private var player: ExoPlayer? = null
    private var owner: Any? = null
    private var recovery: LiveRecovery? = null
    private var source: Source? = null
    /** The stream this is keeping for the next screen. */
    private var handing: String? = null
    /** The viewer paused or moved this stream in the player, rather than a stall leaving it behind. */
    private var viewerMoved = false
    private var rejoining = false
    private val movedListener = object : Player.Listener {
        override fun onPositionDiscontinuity(old: Player.PositionInfo, new: Player.PositionInfo, reason: Int) {
            if (reason == Player.DISCONTINUITY_REASON_SEEK && !rejoining) viewerMoved = true
        }

        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
            if (!playWhenReady && reason == Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST) viewerMoved = true
        }
    }
    private val handler = Handler(Looper.getMainLooper())
    private val stopUnclaimed = Runnable {
        stop()
        onIdle()
    }

    /** The stream for this URL, already playing if it was. */
    fun play(context: Context, url: String, userAgent: String?, referrer: String?, owner: Any): ExoPlayer {
        handler.removeCallbacks(stopUnclaimed)
        handing = null
        this.owner = owner
        player?.takeIf { this.url == url }?.let { kept ->
            // A failed, paused, or rewound stream rejoins at the live point: going back in a live
            // channel lasts only while the viewer stays in the player (#27). One that is only
            // behind because of a stall stays where it is, so the preview and full screen show the
            // same moment (#84), and catches up by itself.
            val failed = kept.playerError != null || kept.playbackState == Player.STATE_ENDED
            val behind = source?.recorded == true && behindLiveMs(kept) > AT_LIVE_MS
            if (failed || !kept.playWhenReady || (behind && viewerMoved)) {
                recovery?.reset()
                rejoining = true
                if (failed) kept.stop()
                kept.seekToDefaultPosition()
                if (failed) kept.prepare()
                kept.playWhenReady = true
                rejoining = false
            }
            viewerMoved = false
            return kept
        }
        stop()
        this.owner = owner
        val started = buildPlayer(context, userAgent, referrer)
        started.addListener(movedListener)
        viewerMoved = false
        player = started
        recovery = LiveRecovery(started)
        this.url = url
        // Playlists can list any stream type. One this build cannot open must not crash the app.
        try {
            val opened = sourceFor(context, url, userAgent, referrer, live = true)
            source = opened
            started.setMediaItem(opened.item)
            started.prepare()
            started.playWhenReady = true
        } catch (_: IllegalStateException) {
            started.stop()
        }
        return started
    }

    /** Keeps the stream for the screen about to open. If none takes it soon, it stops. */
    fun hand(url: String) {
        handing = url
        handler.removeCallbacks(stopUnclaimed)
        handler.postDelayed(stopUnclaimed, HANDOVER_MS)
    }

    fun isHanding(url: String) = handing == url

    /** True while a failed stream is about to reconnect, so the screen need not report it yet. */
    fun recovering() = recovery?.gaveUp == false

    /** Whether the live stream is playing now, for "Are you still watching?" (#95). */
    fun playing() = player?.isPlaying == true

    /** Stops the stream, unless another screen has it or is about to. */
    fun release(owner: Any) {
        if (this.owner === owner && handing == null) {
            stop()
            onIdle()
        }
    }

    fun stop() {
        handler.removeCallbacks(stopUnclaimed)
        handing = null
        owner = null
        url = null
        recovery?.close()
        recovery = null
        player?.release()
        player = null
        source?.close()
        source = null
    }

    private companion object {
        const val HANDOVER_MS = 3_000L
    }
}

internal fun Context.openIptvApp(): OpenIptvApp = applicationContext as OpenIptvApp

/** Opens the player on this title and saves how far the viewer got. */
internal fun playTitle(
    context: Context,
    item: Item,
    url: String = item.playUrl,
    watchId: String = item.id,
    parentId: String = "",
    startSeconds: Double = 0.0,
    continueLive: Boolean = false,
    label: String = item.title,
    channels: List<Item> = emptyList(),
) {
    // The Sync Hub is asked first, when the account has a connection limit.
    withConnection(context, item.title) {
        if (continueLive) context.openIptvApp().liveStream.hand(url)
        context.openIptvApp().pendingPlay = PlaySession(item, watchId, parentId, url, startSeconds, label, channels)
        context.startActivity(playerIntent(context, url, item.userAgent, item.referrer))
    }
}

/** Opens the player with nothing saved, as for a past programme. */
internal fun playerIntent(context: Context, url: String, userAgent: String?, referrer: String?): Intent =
    Intent(context, PlayerActivity::class.java)
        .putExtra(PlayerActivity.EXTRA_URL, url)
        .putExtra(PlayerActivity.EXTRA_USER_AGENT, userAgent)
        .putExtra(PlayerActivity.EXTRA_REFERRER, referrer)

/** Goes up each time this screen comes back from the player, so it can read saved progress again. */
@Composable
internal fun resumeCount(): Int {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var count by remember { mutableStateOf(0) }
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) count += 1
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    return count
}

/**
 * The small picture beside the channel list. It stops as soon as this screen pauses, because
 * many panels allow one connection, unless full screen is taking the same stream.
 */
@OptIn(UnstableApi::class)
@Composable
internal fun LivePreview(url: String, title: String, userAgent: String?, referrer: String?, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    var resumed by remember { mutableStateOf(lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) }
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_RESUME -> resumed = true
                Lifecycle.Event.ON_PAUSE -> resumed = false
                else -> {}
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    val view = remember {
        PlayerView(context).apply {
            useController = false
            isFocusable = false
            // A preview left playing should hold off the screensaver, like full screen does.
            keepScreenOn = true
            resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
            setShowBuffering(PlayerView.SHOW_BUFFERING_ALWAYS)
        }
    }
    // Plays once the Sync Hub has given it one of the account's connections. Found full, it
    // says so instead, since nobody asked for this preview by pressing anything.
    // Asked again each time the screen comes back: the connection may have gone to another of
    // this user's devices meanwhile (#40), and the preview must not play on without it.
    val taken = Connections.taken
    var allowed by remember(url, resumed, taken) { mutableStateOf(false) }
    var note by remember(url, resumed, taken) { mutableStateOf<String?>(null) }
    LaunchedEffect(url, resumed, taken) {
        if (!resumed) return@LaunchedEffect
        val store = context.openIptvApp().store
        val begin = withContext(Dispatchers.IO) { store.beginStream(title, false) }
        if (begin.play) allowed = true else note = fullNote(begin)
    }
    DisposableEffect(url, resumed, allowed, taken) {
        if (!resumed || !allowed) return@DisposableEffect onDispose {}
        val live = context.openIptvApp().liveStream
        val owner = Any()
        view.player = live.play(context, url, userAgent, referrer, owner)
        onDispose {
            view.player = null
            live.release(owner)
        }
    }
    Box(modifier.background(Color.Black)) {
        if (allowed) AndroidView(factory = { view }, modifier = Modifier.fillMaxSize())
        if (allowed && note == null) LivePill(Modifier.align(Alignment.BottomStart).padding(12.dp))
        note?.let { Note(it, Muted, Modifier.align(Alignment.Center).padding(24.dp), maxLines = 4) }
    }
}
