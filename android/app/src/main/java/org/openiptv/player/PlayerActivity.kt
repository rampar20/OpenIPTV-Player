package org.openiptv.player

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import android.content.pm.ApplicationInfo
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.common.util.Util
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.util.EventLogger
import androidx.media3.ui.PlayerView
import uniffi.openiptv_mobile.Episode
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.episodeLabel
import uniffi.openiptv_mobile.Kind
import uniffi.openiptv_mobile.Viewing

@OptIn(UnstableApi::class)
class PlayerActivity : ComponentActivity() {
    private var player: ExoPlayer? = null
    private var session: PlaySession? = null
    private var startedAt = 0L
    private lateinit var view: PlayerView
    /** Set when the Live TV preview hands over its stream, so Back can hand it back. */
    private var sharesLive = false
    /** Where a seek landed, because the controls stay hidden so that each press seeks again. */
    private lateinit var seekLabel: TextView
    private lateinit var titleBar: TextView
    /** On a live channel, with the controls: LIVE in red, or how far behind it, as on the desktop (#38). */
    private lateinit var livePill: TextView
    private var controlsShown = false
    private val pillTick = object : Runnable {
        override fun run() {
            paintLivePill()
            if (livePill.visibility == android.view.View.VISIBLE) livePill.postDelayed(this, 1_000)
        }
    }
    /** On a channel change, its number, name, and what is on, for a few seconds. */
    private lateinit var banner: TextView
    private val hideBanner = Runnable { banner.visibility = TextView.GONE }
    /** Digits typed for a channel number, which it changes to once the typing stops. */
    private var typed = ""
    private val commitNumber = Runnable {
        val number = typed.toIntOrNull()
        typed = ""
        if (number != null) jumpToNumber(number)
    }
    /** The channel watched before this one, for the remote's last-channel key or 0. */
    private var lastChannel: Item? = null
    /**
     * Near an episode's end (#59): the next one, Play Now and Cancel, and with Auto Play Next a
     * countdown.
     */
    private lateinit var upNext: android.widget.LinearLayout
    private lateinit var upNextText: TextView
    private lateinit var playNow: android.widget.Button
    private var nextEpisode: Episode? = null
    private var countdown = 0
    /** The episode Up next was offered for, so it is offered once, and whether it was cancelled. */
    private var offeredFor: String? = null
    private var declined = false
    /** Looks each second for an episode coming to its end. */
    private val endingCheck = object : Runnable {
        override fun run() {
            player?.let { exo ->
                val length = exo.duration
                val left = length - exo.currentPosition
                if (length != C.TIME_UNSET && length > 0 && exo.isPlaying && left <= minOf(UP_NEXT_BEFORE_MS, length / 10)) offerNextEpisode()
            }
            view.postDelayed(this, 1_000)
        }
    }
    private val tick = object : Runnable {
        override fun run() {
            val next = nextEpisode ?: return
            if (countdown <= 0) return playNext()
            upNextText.text = tf("Up next in {countdown}\n{title}", "countdown" to countdown, "title" to episodeLabel(session?.item?.title.orEmpty(), next))
            countdown -= 1
            upNext.postDelayed(this, 1_000)
        }
    }
    /** "Are you still watching?", with Yes and how long before the app closes (#95). */
    private lateinit var stillPanel: android.widget.LinearLayout
    private lateinit var stillText: TextView
    private lateinit var stillYes: android.widget.Button
    private var stillSeconds = 0
    private val stillTick = object : Runnable {
        override fun run() {
            if (stillSeconds <= 0) return Leaving.quit(this@PlayerActivity)
            stillText.text = tf("OpenIPTV closes in {seconds} seconds.", "seconds" to stillSeconds)
            stillSeconds -= 1
            stillPanel.postDelayed(this, 1_000)
        }
    }
    /** Looks each minute for live TV that has played on with nothing pressed. */
    private val stillCheck = object : Runnable {
        override fun run() {
            val exo = player
            val live = exo != null && (session?.item?.kind == Kind.LIVE || exo.isCurrentMediaItemLive || intent.getBooleanExtra(EXTRA_LIVE, false))
            if (live && exo?.isPlaying == true && StillWatching.due(this@PlayerActivity)) showStillWatching()
            view.postDelayed(this, STILL_CHECK_MS)
        }
    }
    private val hideSeekLabel = Runnable { seekLabel.visibility = TextView.GONE }
    /** The key this has acted on, so that letting go of it does not reach the controls as well. */
    private var transportKey: Int? = null
    /** A shared live stream outlives this screen, so what this adds to it has to come off again. */
    private var logger: EventLogger? = null
    /** Reconnects a live channel this screen opened itself. One from the preview has its own. */
    private var recovery: LiveRecovery? = null
    /** A live channel this screen opened itself, recorded for going back. */
    private var ownSource: Source? = null
    /** A paused live channel: "Channel Paused", how far behind live, over Resume and Play Live, in place of the controls. */
    private lateinit var pausedPanel: android.widget.LinearLayout
    private lateinit var pausedText: TextView
    private lateinit var resumeButton: android.widget.Button
    /** After going back or forward on a live channel: how far behind, and OK for live. */
    private lateinit var liveSeek: android.widget.LinearLayout
    private lateinit var liveSeekText: TextView
    private lateinit var liveSeekButton: android.widget.Button
    private val hideLiveSeek = Runnable {
        if (liveSeekButton.hasFocus()) view.requestFocus()
        liveSeek.visibility = android.view.View.GONE
    }
    /** Keeps the paused panel's figure up to date, as the channel goes on without the viewer. */
    private val pausedTick = object : Runnable {
        override fun run() {
            player?.let { pausedText.text = tf("{clockText} behind live", "clockText" to clockText(behindViewerMs(it))) }
            pausedPanel.postDelayed(this, 1_000)
        }
    }
    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(state: Int) {
            if (state == Player.STATE_ENDED) episodeEnded()
        }

        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
            val exo = player ?: return
            if (!playWhenReady && recordedLive(exo)) showPaused() else if (playWhenReady) hidePaused()
        }

        override fun onPlayerError(error: PlaybackException) {
            Log.w(TAG, "Playback failed: ${error.errorCodeName}", error)
            // A live stream reconnects by itself, and is only reported once that stops working.
            val recovering = if (sharesLive) openIptvApp().liveStream.recovering() else recovery?.gaveUp == false
            if (recovering) return
            Toast.makeText(this@PlayerActivity, playbackProblem(error), Toast.LENGTH_LONG).show()
        }

        // Without this, a title whose audio the device cannot play is simply silent.
        override fun onTracksChanged(tracks: Tracks) {
            if (tracks.containsType(C.TRACK_TYPE_AUDIO) && !tracks.isTypeSupported(C.TRACK_TYPE_AUDIO)) {
                Toast.makeText(this@PlayerActivity, tr("This device cannot play this title's sound format"), Toast.LENGTH_LONG).show()
            }
            rememberAudioLanguages(tracks)
        }
    }

    /**
     * The languages of a film's or series' audio tracks, so its details page offers them next
     * time (#113): panels seldom say, and an episode's info names only its first track.
     */
    private fun rememberAudioLanguages(tracks: Tracks) {
        val item = session?.item?.takeIf { it.kind != Kind.LIVE } ?: return
        val languages = tracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO }
            .flatMap { group -> (0 until group.length).mapNotNull { group.getTrackFormat(it).language } }
            .distinct()
        if (languages.size < 2) return
        val store = openIptvApp().store
        openIptvApp().scope.launch(Dispatchers.IO) { store.sawAudioLanguages(item.id, languages) }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        session = openIptvApp().pendingPlay
        openIptvApp().pendingPlay = null
        val form = form()
        // A phone plays on its side, either way up. A tablet stays as the viewer holds it.
        if (form == Form.Phone) requestedOrientation = android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        // The whole screen for the picture. A swipe from the edge brings the bars back for a moment.
        if (form.touch) {
            androidx.core.view.WindowCompat.getInsetsController(window, window.decorView).run {
                hide(androidx.core.view.WindowInsetsCompat.Type.systemBars())
                systemBarsBehavior = androidx.core.view.WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        }
        view = PlayerView(this).apply {
            keepScreenOn = true
            setShowBuffering(PlayerView.SHOW_BUFFERING_ALWAYS)
            controllerShowTimeoutMs = CONTROLS_SHOW_MS
            // Otherwise the progress bar stays for a few seconds after the buttons have gone.
            setControllerAnimationEnabled(false)
            // Shown only when the video has subtitles: Off, and each one by its language. Choosing
            // one turns subtitles on for this video even when Settings has them off.
            setShowSubtitleButton(true)
        }
        reachBottomButtons(view)
        titleBar = TextView(this).apply {
            // A back arrow as a reminder of the remote's Back, then the title or series and episode.
            // As a drawable, Android centres it on the text's line.
            text = session?.label ?: ""
            setCompoundDrawablesRelativeWithIntrinsicBounds(R.drawable.player_back, 0, 0, 0)
            compoundDrawablePadding = (16 * resources.displayMetrics.density).toInt()
            gravity = Gravity.CENTER_VERTICAL
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            background = android.graphics.drawable.GradientDrawable(
                android.graphics.drawable.GradientDrawable.Orientation.TOP_BOTTOM,
                intArrayOf(0xC0000000.toInt(), 0x00000000),
            )
            val density = resources.displayMetrics.density
            setPadding((48 * density).toInt(), (24 * density).toInt(), (48 * density).toInt(), (32 * density).toInt())
            visibility = TextView.GONE
            // On a touch screen the arrow is the way back. On a TV it stays a reminder, out of the remote's way.
            if (form.touch) setOnClickListener { finish() }
        }
        livePill = TextView(this).apply {
            text = "\u25CF  " + tr("LIVE")
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setTypeface(typeface, android.graphics.Typeface.BOLD)
            letterSpacing = 0.06f
            val density = resources.displayMetrics.density
            setPadding((12 * density).toInt(), (5 * density).toInt(), (14 * density).toInt(), (5 * density).toInt())
            visibility = TextView.GONE
            if (form.touch) setOnClickListener { pillToLive() }
        }
        // The title and the live pill show and hide with the controls.
        view.setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { shown ->
            controlsShown = shown == android.view.View.VISIBLE
            if (session != null) titleBar.visibility = shown
            livePill.removeCallbacks(pillTick)
            pillTick.run()
        })
        banner = TextView(this).apply {
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            setBackgroundColor(0xD0000000.toInt())
            val padding = (14 * resources.displayMetrics.density).toInt()
            setPadding(padding * 2, padding, padding * 2, padding)
            maxLines = 3
            visibility = TextView.GONE
        }
        val density = resources.displayMetrics.density
        fun button(label: String, primary: Boolean) = android.widget.Button(this).apply {
            text = tr(label)
            isAllCaps = false
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            // A longer translation keeps the English width with a smaller font.
            val shownWidth = paint.measureText(text.toString())
            val englishWidth = paint.measureText(label)
            if (shownWidth > englishWidth * Tr.slack && englishWidth > 0f && label.length <= Tr.longest) {
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f * maxOf(englishWidth * Tr.slack / shownWidth, Tr.smallest))
            }
            val shape = { fill: Int, edge: Int ->
                android.graphics.drawable.GradientDrawable().apply {
                    cornerRadius = 8 * density
                    setColor(fill)
                    if (edge != 0) setStroke((3 * density).toInt(), edge)
                }
            }
            val fill = if (primary) 0xFF008080.toInt() else 0xFF2D3748.toInt()
            background = android.graphics.drawable.StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_focused), shape(fill, 0xFFAAF5F5.toInt()))
                addState(intArrayOf(), shape(fill, 0))
            }
            setPadding((20 * density).toInt(), 0, (20 * density).toInt(), 0)
        }
        upNextText = TextView(this).apply {
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            gravity = Gravity.CENTER_HORIZONTAL
            maxLines = 3
        }
        playNow = button("Play Now", true).apply { setOnClickListener { playNext() } }
        val cancel = button("Cancel", false).apply {
            setOnClickListener {
                declined = true
                hideUpNext()
                // Cancelled after the episode ended: back to the series page.
                if (player?.playbackState == Player.STATE_ENDED) finish()
            }
        }
        upNext = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = android.graphics.drawable.GradientDrawable().apply {
                cornerRadius = 12 * density
                // Translucent, so the picture shows through (#92).
                setColor(0x99101828.toInt())
            }
            val padding = (20 * density).toInt()
            setPadding(padding, padding, padding, padding)
            addView(upNextText)
            addView(android.widget.LinearLayout(context).apply {
                orientation = android.widget.LinearLayout.HORIZONTAL
                setPadding(0, (14 * density).toInt(), 0, 0)
                addView(playNow, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (44 * density).toInt()))
                addView(cancel, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (44 * density).toInt()).apply { marginStart = (12 * density).toInt() })
            })
            visibility = android.view.View.GONE
        }
        val rounded = { fill: Int ->
            android.graphics.drawable.GradientDrawable().apply {
                cornerRadius = 12 * density
                setColor(fill)
            }
        }
        seekLabel = TextView(this).apply {
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            background = rounded(0xB0000000.toInt())
            val padding = (12 * resources.displayMetrics.density).toInt()
            setPadding(padding * 2, padding, padding * 2, padding)
            visibility = TextView.GONE
        }
        pausedText = TextView(this).apply {
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            gravity = Gravity.CENTER_HORIZONTAL
        }
        resumeButton = button("Resume", true).apply { setOnClickListener { leavePause(live = false) } }
        val playLive = button("Play Live", false).apply { setOnClickListener { leavePause(live = true) } }
        pausedPanel = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = rounded(0xE0101828.toInt())
            val padding = (20 * density).toInt()
            setPadding(padding, padding, padding, padding)
            addView(TextView(context).apply {
                text = tr("Channel Paused")
                setTextColor(android.graphics.Color.WHITE)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(0, 0, 0, (6 * density).toInt())
            })
            addView(pausedText)
            addView(android.widget.LinearLayout(context).apply {
                orientation = android.widget.LinearLayout.HORIZONTAL
                setPadding(0, (14 * density).toInt(), 0, 0)
                addView(resumeButton, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (44 * density).toInt()))
                addView(playLive, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (44 * density).toInt()).apply { marginStart = (12 * density).toInt() })
            })
            visibility = android.view.View.GONE
        }
        liveSeekText = TextView(this).apply {
            maxLines = 1
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
        }
        liveSeekButton = button("Play Live", true).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setOnClickListener { goLiveFromSeek() }
        }
        liveSeek = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = rounded(0xB0000000.toInt())
            setPadding((24 * density).toInt(), (12 * density).toInt(), (24 * density).toInt(), (14 * density).toInt())
            // Its own width, on one line: the button below must not decide how wide it may be.
            addView(liveSeekText, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, android.widget.LinearLayout.LayoutParams.WRAP_CONTENT))
            addView(liveSeekButton, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (38 * density).toInt()).apply { topMargin = (10 * density).toInt() })
            visibility = android.view.View.GONE
        }
        stillText = TextView(this).apply {
            setTextColor(android.graphics.Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            gravity = Gravity.CENTER_HORIZONTAL
        }
        stillYes = button("Yes", true).apply { setOnClickListener { hideStillWatching() } }
        stillPanel = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            background = rounded(0xE0101828.toInt())
            val padding = (24 * density).toInt()
            setPadding(padding, padding, padding, padding)
            // Their own width: the button below must not decide how wide the words may be.
            val wrap = { android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, android.widget.LinearLayout.LayoutParams.WRAP_CONTENT) }
            addView(TextView(context).apply {
                text = tr("Are you still watching?")
                setTextColor(android.graphics.Color.WHITE)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 22f)
                setTypeface(typeface, android.graphics.Typeface.BOLD)
                gravity = Gravity.CENTER_HORIZONTAL
                setPadding(0, 0, 0, (6 * density).toInt())
            }, wrap())
            addView(stillText, wrap())
            addView(stillYes, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.WRAP_CONTENT, (44 * density).toInt()).apply { topMargin = (14 * density).toInt() })
            visibility = android.view.View.GONE
        }
        setContentView(
            FrameLayout(this).apply {
                addView(view)
                addView(
                    pausedPanel,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
                        bottomMargin = (64 * density).toInt()
                    },
                )
                addView(
                    liveSeek,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
                        bottomMargin = (48 * density).toInt()
                    },
                )
                addView(titleBar, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP))
                addView(
                    livePill,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.END).apply {
                        topMargin = (32 * density).toInt()
                        marginEnd = (48 * density).toInt()
                    },
                )
                // Low in the picture, above where the controls' seek bar shows (#59, #92).
                addView(
                    upNext,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
                        val margin = (48 * resources.displayMetrics.density).toInt()
                        setMargins(margin, margin, margin, (120 * resources.displayMetrics.density).toInt())
                    },
                )
                addView(
                    banner,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.START).apply {
                        val margin = (48 * resources.displayMetrics.density).toInt()
                        setMargins(margin, 0, margin, margin)
                    },
                )
                addView(stillPanel, FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER))
                addView(
                    seekLabel,
                    FrameLayout.LayoutParams(FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
                        bottomMargin = (48 * resources.displayMetrics.density).toInt()
                    },
                )
            },
        )
        view.requestFocus()
        sharesLive = intent.getStringExtra(EXTRA_URL)?.let(openIptvApp().liveStream::isHanding) == true
    }

    override fun onResume() {
        super.onResume()
        // This user started watching the playlist on another device, which took the connection.
        Connections.onTaken = { device ->
            Toast.makeText(this, if (device.isEmpty()) tr(CLOSED_TEXT) else tf("Now playing on {device}", "device" to device), Toast.LENGTH_LONG).show()
            finish()
        }
        val url = intent.getStringExtra(EXTRA_URL) ?: return finish()
        val preferences = openIptvApp().store.preferences()
        view.subtitleView?.setFixedTextSize(TypedValue.COMPLEX_UNIT_SP, preferences.subtitleSize * 0.75f)
        val userAgent = intent.getStringExtra(EXTRA_USER_AGENT)
        val referrer = intent.getStringExtra(EXTRA_REFERRER)
        val exo = if (sharesLive) openIptvApp().liveStream.play(this, url, userAgent, referrer, this) else buildPlayer(this, userAgent, referrer)
        // Asked for before this screen opened. Coming back to it after the app was left asks
        // again, and plays whatever the answer, since the viewer is already watching.
        if (!sharesLive) {
            val title = session?.item?.title.orEmpty()
            val store = openIptvApp().store
            openIptvApp().scope.launch(Dispatchers.IO) { store.beginStream(title, false) }
        }
        view.removeCallbacks(endingCheck)
        view.postDelayed(endingCheck, 1_000)
        view.removeCallbacks(stillCheck)
        view.postDelayed(stillCheck, STILL_CHECK_MS)
        player = exo.also { exo ->
                view.player = exo
                // Subtitles start off, even a track the video marks as its default. The
                // subtitle button turns them on for this video.
                // The language chosen on the title's details page plays, else English (#113).
                val audio = session?.item?.takeIf { it.kind != Kind.LIVE }?.let { openIptvApp().store.audioChoice(it.id) } ?: AUDIO_PREFERRED
                exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon()
                    .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                    .setPreferredAudioLanguages(audio, AUDIO_PREFERRED)
                    .build()
                // Debug builds log each track's format and whether this device can play it.
                if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
                    logger = EventLogger().also(exo::addAnalyticsListener)
                }
                // EXTRA_LIVE lets a debug build's direct launch test a live stream.
                val live = session?.item?.kind == Kind.LIVE || intent.getBooleanExtra(EXTRA_LIVE, false)
                if (!sharesLive && live) recovery = LiveRecovery(exo)
                exo.addListener(listener)
                startedAt = SystemClock.elapsedRealtime()
                // Playlists can list any stream type. One this build cannot open must not crash the app.
                if (!sharesLive) {
                    try {
                        if (live) {
                            val opened = sourceFor(this, url, userAgent, referrer, live = true)
                            ownSource = opened
                            exo.setMediaItem(opened.item)
                        } else {
                            exo.setMediaItem(MediaItem.fromUri(url), resumeMs())
                        }
                        exo.prepare()
                        exo.playWhenReady = true
                    } catch (error: IllegalStateException) {
                        Log.w(TAG, "Unsupported stream", error)
                        Toast.makeText(this, tr("This stream type is not supported"), Toast.LENGTH_LONG).show()
                    }
                }
            }
    }

    /** A live channel this app records, so it can pause and go back. */
    private fun recordedLive(exo: Player) = exo.isCurrentMediaItemLive && exo.isCurrentMediaItemSeekable

    /**
     * The live pill: shown with the controls on a live channel, red at live, grey with how far
     * behind once the viewer has gone back, or PAUSED. The title leaves room for it.
     */
    private fun paintLivePill() {
        val exo = player
        val live = exo != null && (session?.item?.kind == Kind.LIVE || exo.isCurrentMediaItemLive)
        val show = live && controlsShown
        livePill.visibility = if (show) android.view.View.VISIBLE else android.view.View.GONE
        val density = resources.displayMetrics.density
        val end = ((if (live) 150 else 48) * density).toInt()
        if (titleBar.paddingEnd != end) titleBar.setPaddingRelative(titleBar.paddingStart, titleBar.paddingTop, end, titleBar.paddingBottom)
        if (!show || exo == null) return
        val behind = if (recordedLive(exo)) behindViewerMs(exo) else 0L
        val text = when {
            recordedLive(exo) && (behindLiveMs(exo) > AT_LIVE_MS || !exo.playWhenReady) -> "-${clockText(behind)}"
            !exo.playWhenReady -> "PAUSED"
            else -> "LIVE"
        }
        val atLive = text == "LIVE"
        livePill.text = if (atLive) "\u25CF  " + tr("LIVE") else tr(text)
        livePill.background = android.graphics.drawable.GradientDrawable().apply {
            cornerRadius = 999f
            setColor(if (atLive) 0xFFE10600.toInt() else 0xFF4A5568.toInt())
        }
    }

    /** A tap on the pill, on a touch screen, goes back to live. */
    private fun pillToLive() {
        val exo = player ?: return
        exo.seekToDefaultPosition()
        exo.playWhenReady = true
        paintLivePill()
    }

    /** Paused on live: Resume and Play Live take the place of the controls. */
    private fun showPaused() {
        if (pausedPanel.visibility == android.view.View.VISIBLE) return
        view.hideController()
        view.useController = false
        liveSeek.visibility = android.view.View.GONE
        pausedPanel.visibility = android.view.View.VISIBLE
        resumeButton.requestFocus()
        pausedTick.run()
    }

    private fun hidePaused() {
        if (pausedPanel.visibility != android.view.View.VISIBLE) return
        pausedPanel.removeCallbacks(pausedTick)
        pausedPanel.visibility = android.view.View.GONE
        view.useController = true
        view.requestFocus()
    }

    private fun leavePause(live: Boolean) {
        val exo = player ?: return
        if (live) exo.seekToDefaultPosition()
        exo.playWhenReady = true
    }

    /**
     * With the controls hidden, centre pauses, and left and right seek. Pausing brings up the
     * controls, and once they are up these keys move around them as usual. A live channel does
     * this too once it is recorded; Right near the newest part goes back to live.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        StillWatching.touched()
        // "Are you still watching?" has the keys to itself, Back included, which answers Yes.
        if (stillPanel.visibility == android.view.View.VISIBLE) {
            if (event.keyCode == KeyEvent.KEYCODE_BACK) {
                if (event.action == KeyEvent.ACTION_UP) hideStillWatching()
                return true
            }
            return stillPanel.dispatchKeyEvent(event) || super.dispatchKeyEvent(event)
        }
        // Up next has the keys to itself: its buttons, and Back to leave.
        if (upNext.visibility == android.view.View.VISIBLE && event.keyCode != KeyEvent.KEYCODE_BACK) {
            // Any key stops the countdown, so the viewer can decide.
            if (event.action == KeyEvent.ACTION_DOWN && countdown > 0 && event.keyCode !in listOf(KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER)) {
                upNext.removeCallbacks(tick)
                countdown = 0
                nextEpisode?.let { upNextText.text = tf("Up next\n{title}", "title" to episodeLabel(session?.item?.title.orEmpty(), it)) }
            }
            return upNext.dispatchKeyEvent(event) || super.dispatchKeyEvent(event)
        }
        // Paused on live, the two buttons have the keys, and Back leaves.
        if (pausedPanel.visibility == android.view.View.VISIBLE && event.keyCode != KeyEvent.KEYCODE_BACK) {
            return pausedPanel.dispatchKeyEvent(event) || super.dispatchKeyEvent(event)
        }
        if (event.action == KeyEvent.ACTION_UP && transportKey == event.keyCode) {
            transportKey = null
            return true
        }
        if (event.action == KeyEvent.ACTION_DOWN && actOnLiveSeekKey(event)) {
            transportKey = event.keyCode
            return true
        }
        if (event.action == KeyEvent.ACTION_DOWN && (actOnChannelKey(event) || actOnTransportKey(event))) {
            transportKey = event.keyCode
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
        StillWatching.touched()
        return super.dispatchTouchEvent(event)
    }

    /** Live TV played on with nothing pressed for two and a half hours: asks, and counts down (#95). */
    private fun showStillWatching() {
        if (stillPanel.visibility == android.view.View.VISIBLE) return
        view.hideController()
        stillSeconds = StillWatching.ANSWER_SECONDS
        stillPanel.visibility = android.view.View.VISIBLE
        stillYes.requestFocus()
        stillTick.run()
    }

    private fun hideStillWatching() {
        StillWatching.touched()
        stillPanel.removeCallbacks(stillTick)
        stillPanel.visibility = android.view.View.GONE
        view.requestFocus()
    }

    /**
     * About two minutes before an episode ends (#59), offers the next one: with Auto Play Next it
     * plays after 10 seconds unless cancelled, and without it waits for Play Now.
     */
    private fun offerNextEpisode() {
        val current = session ?: return
        if (current.parentId.isEmpty() || offeredFor == current.watchId) return
        val code = current.watchId.substringAfter('|', "")
        if (code.isEmpty()) return
        offeredFor = current.watchId
        declined = false
        val store = openIptvApp().store
        openIptvApp().scope.launch(Dispatchers.IO) {
            val next = runCatching { store.nextEpisode(current.item, code) }.getOrNull() ?: return@launch
            val auto = store.autoPlayNext()
            runOnUiThread {
                if (isFinishing || session !== current) return@runOnUiThread
                nextEpisode = next
                view.hideController()
                upNext.visibility = android.view.View.VISIBLE
                playNow.requestFocus()
                if (auto) {
                    countdown = UP_NEXT_SECONDS
                    tick.run()
                } else {
                    countdown = 0
                    upNextText.text = tf("Up next\n{title}", "title" to episodeLabel(current.item.title, next))
                }
            }
        }
    }

    /**
     * An episode played to its end goes back to the series page (#59), unless Up next is
     * counting down, which then plays the next one straight away.
     */
    private fun episodeEnded() {
        val current = session ?: return
        if (current.parentId.isEmpty()) return
        if (nextEpisode != null && countdown > 0 && upNext.visibility == android.view.View.VISIBLE) return playNext()
        // Offered too late to show, as after seeking to the end, with Auto Play Next on.
        if (offeredFor != current.watchId && !declined && openIptvApp().store.autoPlayNext()) {
            offerNextEpisode()
            return
        }
        finish()
    }

    private fun hideUpNext() {
        upNext.removeCallbacks(tick)
        upNext.visibility = android.view.View.GONE
        nextEpisode = null
        countdown = 0
        view.requestFocus()
    }

    /** Plays the next episode here, as the series page would, from its start. */
    private fun playNext() {
        val next = nextEpisode ?: return
        val current = session ?: return
        val exo = player ?: return
        hideUpNext()
        saveViewing(exo)
        heldPositionMs = null
        val watchId = "${current.parentId}|${next.code}"
        session = PlaySession(current.item, watchId, current.parentId, next.playUrl, 0.0, episodeLabel(current.item.title, next), current.channels)
        titleBar.text = session?.label
        intent.putExtra(EXTRA_URL, next.playUrl)
        startedAt = SystemClock.elapsedRealtime()
        try {
            exo.setMediaItem(MediaItem.fromUri(next.playUrl))
            exo.prepare()
            exo.playWhenReady = true
        } catch (error: IllegalStateException) {
            Log.w(TAG, "Unsupported stream", error)
        }
    }

    /** The live channels this one was opened among, in their order. Their numbers count from 1. */
    private fun channels(): List<Item> = session?.channels.orEmpty().filter { it.kind == Kind.LIVE }

    /**
     * On a live channel: channel up and down (and Up and Down while the controls are hidden)
     * step through the list it was opened from, the last-channel key or 0 goes back to the one
     * before, and digits choose a channel by its number.
     */
    private fun actOnChannelKey(event: KeyEvent): Boolean {
        val current = session?.item ?: return false
        if (current.kind != Kind.LIVE || channels().isEmpty()) return false
        val digit = when (event.keyCode) {
            in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> event.keyCode - KeyEvent.KEYCODE_0
            in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9 -> event.keyCode - KeyEvent.KEYCODE_NUMPAD_0
            else -> null
        }
        when {
            digit == 0 && typed.isEmpty() -> lastChannel?.let(::switchTo)
            digit != null -> {
                typed = (typed + digit).takeLast(4)
                showBanner(tf("Channel {typed}", "typed" to typed))
                banner.removeCallbacks(commitNumber)
                banner.postDelayed(commitNumber, NUMBER_WAIT_MS)
            }
            event.keyCode == KeyEvent.KEYCODE_LAST_CHANNEL -> lastChannel?.let(::switchTo)
            event.keyCode == KeyEvent.KEYCODE_CHANNEL_UP -> step(1)
            event.keyCode == KeyEvent.KEYCODE_CHANNEL_DOWN -> step(-1)
            view.isControllerFullyVisible -> return false
            event.keyCode == KeyEvent.KEYCODE_DPAD_UP -> step(1)
            event.keyCode == KeyEvent.KEYCODE_DPAD_DOWN -> step(-1)
            else -> return false
        }
        return true
    }

    /** The next channel up or down the list, round from the end, passing over locked ones. */
    private fun step(by: Int) {
        val list = channels()
        val from = list.indexOfFirst { it.id == session?.item?.id }.coerceAtLeast(0)
        for (n in 1..list.size) {
            val next = list[Math.floorMod(from + by * n, list.size)]
            if (!next.blocked) return switchTo(next)
        }
    }

    private fun jumpToNumber(number: Int) {
        val picked = channels().getOrNull(number - 1)
        if (picked == null) {
            showBanner(tf("No channel {number}", "number" to number))
            return
        }
        switchTo(picked)
    }

    /** Changes to this channel without leaving the screen, keeping the account's connection. */
    private fun switchTo(item: Item) {
        val current = session ?: return
        if (item.id == current.item.id) return showChannel(item)
        if (item.blocked) {
            showBanner(tf("{title} is locked. Open it from its list to enter the PIN.", "title" to item.title))
            return
        }
        val exo = player ?: return
        saveViewing(exo)
        heldPositionMs = null
        lastChannel = current.item
        session = PlaySession(item, item.id, "", item.playUrl, 0.0, item.title, current.channels)
        titleBar.text = item.title
        intent.putExtra(EXTRA_URL, item.playUrl)
        startedAt = SystemClock.elapsedRealtime()
        if (sharesLive) {
            // The shared stream changes channel, so the preview gets this one back on Back.
            exo.removeListener(listener)
            logger?.let { exo.removeAnalyticsListener(it) }
            val next = openIptvApp().liveStream.play(this, item.playUrl, item.userAgent, item.referrer, this)
            openIptvApp().switchedTo = item
            player = next
            view.player = next
            next.addListener(listener)
            logger?.let { next.addAnalyticsListener(it) }
            next.trackSelectionParameters = next.trackSelectionParameters.buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
        } else {
            recovery?.close()
            ownSource?.close()
            try {
                val opened = sourceFor(this, item.playUrl, item.userAgent, item.referrer, live = true)
                ownSource = opened
                exo.setMediaItem(opened.item)
                exo.prepare()
                exo.playWhenReady = true
            } catch (error: IllegalStateException) {
                Log.w(TAG, "Unsupported stream", error)
            }
            recovery = LiveRecovery(exo)
        }
        showChannel(item)
    }

    /** The banner for a channel: its number and name, then what is on, once the guide answers. */
    private fun showChannel(item: Item) {
        val number = channels().indexOfFirst { it.id == item.id } + 1
        val heading = if (number > 0) "$number   ${item.title}" else item.title
        showBanner(heading)
        val store = openIptvApp().store
        openIptvApp().scope.launch(Dispatchers.IO) {
            val now = System.currentTimeMillis() / 1000
            val on = runCatching { store.programmes(item) }.getOrDefault(emptyList()).firstOrNull { it.start <= now && now < it.stop }
            if (on != null) runOnUiThread { if (session?.item?.id == item.id && typed.isEmpty()) showBanner(tf("{heading}\nNow: {title}", "heading" to heading, "title" to on.title)) }
        }
    }

    private fun showBanner(text: String) {
        banner.text = text
        banner.visibility = TextView.VISIBLE
        banner.removeCallbacks(hideBanner)
        banner.postDelayed(hideBanner, BANNER_MS)
    }

    private fun actOnTransportKey(event: KeyEvent): Boolean {
        val exo = player ?: return false
        val live = session?.item?.kind == Kind.LIVE || exo.isCurrentMediaItemLive
        if (!exo.isCurrentMediaItemSeekable || view.isControllerFullyVisible) return false
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER -> {
                if (event.repeatCount == 0) Util.handlePlayPauseButtonAction(exo)
            }
            KeyEvent.KEYCODE_DPAD_LEFT -> {
                exo.seekBack()
                showSeekLabel(exo)
            }
            KeyEvent.KEYCODE_DPAD_RIGHT -> {
                // Close to the newest part, forward is live itself.
                if (live && behindLiveMs(exo) - exo.seekForwardIncrement < AT_LIVE_MS) exo.seekToDefaultPosition() else exo.seekForward()
                showSeekLabel(exo)
            }
            else -> return false
        }
        return true
    }

    /**
     * On a live channel, how far behind live it now plays, with a Play Live button under it while
     * there is any way to go (#27). It waits a few seconds so Down and OK can reach the button,
     * then goes, and playback carries on.
     */
    private fun showLiveSeek() {
        val exo = player ?: return
        val atLive = behindLiveMs(exo) <= AT_LIVE_MS
        liveSeekText.text = if (atLive) tr("Live") else tf("{clockText} behind live", "clockText" to clockText(behindViewerMs(exo)))
        if (atLive && liveSeekButton.hasFocus()) view.requestFocus()
        liveSeekButton.visibility = if (atLive) android.view.View.GONE else android.view.View.VISIBLE
        liveSeek.visibility = android.view.View.VISIBLE
        liveSeek.removeCallbacks(hideLiveSeek)
        liveSeek.postDelayed(hideLiveSeek, if (atLive) SEEK_LABEL_MS else LIVE_SEEK_MS)
    }

    /** While the Play Live button shows: Down reaches it, Up leaves it, OK on it goes live, and the channel does not change. */
    private fun actOnLiveSeekKey(event: KeyEvent): Boolean {
        if (liveSeek.visibility != android.view.View.VISIBLE || liveSeekButton.visibility != android.view.View.VISIBLE) return false
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_DOWN -> liveSeekButton.requestFocus()
            KeyEvent.KEYCODE_DPAD_UP -> view.requestFocus()
            KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_PAGE_UP, KeyEvent.KEYCODE_PAGE_DOWN -> {}
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER -> {
                if (!liveSeekButton.hasFocus()) return false
                goLiveFromSeek()
                return true
            }
            else -> return false
        }
        liveSeek.removeCallbacks(hideLiveSeek)
        liveSeek.postDelayed(hideLiveSeek, LIVE_SEEK_MS)
        return true
    }

    private fun goLiveFromSeek() {
        player?.seekToDefaultPosition()
        view.requestFocus()
        showLiveSeek()
    }

    private fun showSeekLabel(exo: ExoPlayer) {
        if (exo.isCurrentMediaItemLive) {
            showLiveSeek()
            return
        }
        val position = clockText(exo.currentPosition)
        seekLabel.text = if (exo.duration == C.TIME_UNSET) position else "$position / ${clockText(exo.duration)}"
        seekLabel.visibility = TextView.VISIBLE
        seekLabel.removeCallbacks(hideSeekLabel)
        seekLabel.postDelayed(hideSeekLabel, SEEK_LABEL_MS)
    }

    private fun clockText(ms: Long): String {
        val seconds = ms / 1000
        val hours = seconds / 3600
        val clock = "%02d:%02d".format((seconds / 60) % 60, seconds % 60)
        return if (hours > 0) "$hours:$clock" else clock
    }

    /**
     * The subtitle and settings buttons sit below the seek bar, where Down from it does not find
     * them by itself, and Media3 draws almost nothing on a focused button. So Down leads there,
     * and those buttons get the app's focus ring.
     */
    private fun reachBottomButtons(view: PlayerView) {
        val progress = view.findViewById<android.view.View>(androidx.media3.ui.R.id.exo_progress)
        val subtitle = view.findViewById<android.view.View>(androidx.media3.ui.R.id.exo_subtitle)
        val settings = view.findViewById<android.view.View>(androidx.media3.ui.R.id.exo_settings)
        progress?.nextFocusDownId = androidx.media3.ui.R.id.exo_subtitle
        subtitle?.nextFocusUpId = androidx.media3.ui.R.id.exo_progress
        settings?.nextFocusUpId = androidx.media3.ui.R.id.exo_progress
        val density = resources.displayMetrics.density
        listOfNotNull(subtitle, settings).forEach { button ->
            val ring = android.graphics.drawable.GradientDrawable().apply {
                shape = android.graphics.drawable.GradientDrawable.OVAL
                setStroke((3 * density).toInt(), 0xFFAAF5F5.toInt())
            }
            button.foreground = android.graphics.drawable.StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_focused), ring)
            }
        }
    }

    /** Coming back from the background picks up where this viewing got to. */
    private var heldPositionMs: Long? = null

    private fun resumeMs(): Long = heldPositionMs ?: ((session?.startSeconds ?: 0.0) * 1000).toLong()

    private fun playbackProblem(error: PlaybackException): String = when (error.errorCode) {
        PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
        -> tr("This device cannot play this video format")
        else -> tr("Could not play this stream")
    }

    // On pause, not stop: the screen underneath resumes first, reads the saved progress, and
    // may start a preview, and many panels allow only one connection.
    override fun onPause() {
        super.onPause()
        Connections.onTaken = null
        // Its timer stops here, and this screen can come back, so it goes now.
        liveSeek.removeCallbacks(hideLiveSeek)
        hideLiveSeek.run()
        hidePaused()
        seekLabel.removeCallbacks(hideSeekLabel)
        hideSeekLabel.run()
        banner.removeCallbacks(hideBanner)
        banner.removeCallbacks(commitNumber)
        upNext.removeCallbacks(tick)
        view.removeCallbacks(endingCheck)
        view.removeCallbacks(stillCheck)
        // Leaving the player answers for the viewer.
        if (stillPanel.visibility == android.view.View.VISIBLE) hideStillWatching()
        typed = ""
        hideBanner.run()
        player?.let { saveViewing(it) }
        view.player = null
        player?.removeListener(listener)
        logger?.let { player?.removeAnalyticsListener(it) }
        logger = null
        recovery?.close()
        recovery = null
        if (sharesLive) {
            val live = openIptvApp().liveStream
            // Back returns to the preview of this channel. Anything else stops the stream.
            if (isFinishing) intent.getStringExtra(EXTRA_URL)?.let(live::hand) else live.release(this)
        } else {
            player?.release()
            ownSource?.close()
            ownSource = null
            // Nothing plays here now, so the account's connection is free.
            openIptvApp().store.endStream()
        }
        player = null
    }

    private fun saveViewing(exo: ExoPlayer) {
        val current = session ?: return
        heldPositionMs = exo.currentPosition
        val live = current.item.kind == Kind.LIVE
        val position = if (live) (SystemClock.elapsedRealtime() - startedAt) / 1000.0 else exo.currentPosition / 1000.0
        val duration = exo.duration.takeIf { it != C.TIME_UNSET }?.let { it / 1000.0 } ?: 0.0
        // A stream that never started is not a viewing.
        if (exo.playerError != null && exo.currentPosition == 0L) return
        openIptvApp().store.reportViewing(
            Viewing(
                item = current.item,
                watchId = current.watchId,
                parentId = current.parentId,
                episodePlayUrl = current.url,
                positionSecs = position,
                durationSecs = duration,
                ended = exo.playbackState == Player.STATE_ENDED,
            ),
        )
    }

    companion object {
        const val EXTRA_URL = "url"
        const val EXTRA_USER_AGENT = "user_agent"
        const val EXTRA_REFERRER = "referrer"
        const val EXTRA_LIVE = "live"
        private const val TAG = "OpenIPTV"
        private const val CONTROLS_SHOW_MS = 3_000
        private const val SEEK_LABEL_MS = 2_000L
        /** How long a live channel's position stays with Play Live beside it, to choose it. */
        private const val LIVE_SEEK_MS = 5_000L
        private const val BANNER_MS = 4_000L
        // How long Up next waits before playing the next episode.
        private const val UP_NEXT_SECONDS = 10
        /** Up next shows this long before an episode ends, or in its last tenth when shorter (#59). */
        private const val UP_NEXT_BEFORE_MS = 25_000L
        /** How often the player looks for live TV left playing with nothing pressed (#95). */
        private const val STILL_CHECK_MS = 5_000L
        // How long after the last digit a typed channel number is taken.
        private const val NUMBER_WAIT_MS = 1_500L
    }
}
