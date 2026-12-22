package org.openiptv.player

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.StreamBegin
import uniffi.openiptv_mobile.StreamHolderInfo

/**
 * Sharing the account's connection limit through the Sync Hub. Before anything plays, the
 * device asks the hub for one of the account's connections. When every one is held, nothing
 * that plays elsewhere is stopped: the viewer is shown who is watching and pointed to another
 * playlist. See `streams.rs` in core.
 */
internal object Connections {
    /** Every connection is held, by these, until the viewer closes the window. */
    var full by mutableStateOf<StreamBegin?>(null)

    /** Opens Playlists, set by the screens that can. */
    var changePlaylist: () -> Unit = {}

    /** A title and message with OK: the connection taken by this user elsewhere, or another
     *  playlist opened at launch (#40). */
    var notice by mutableStateOf<Pair<String, String>?>(null)

    /** Counts connections taken by another of this user's devices, so a preview asks again. */
    var taken by mutableStateOf(0)

    /** The full-screen player, while open, so it can close when the connection goes elsewhere. */
    var onTaken: ((String) -> Unit)? = null

    /**
     * Listens, while the app runs, for this user starting to watch the same playlist on another
     * device, which takes this one's connection: what plays here stops and says where it went.
     */
    fun watchTaken(app: OpenIptvApp) {
        app.scope.launch {
            while (true) {
                kotlinx.coroutines.delay(2_000)
                val device = withContext(Dispatchers.IO) { app.store.streamTaken() } ?: continue
                app.liveStream.stop()
                taken += 1
                notice = if (device.isEmpty()) CLOSED_NOTICE
                else "Playing on another device" to tf("You started watching this playlist on {device}, so it stopped here.", "device" to device)
                onTaken?.invoke(device)
            }
        }
    }
}

/** Asks the Sync Hub for a connection, then runs `play`, or says the playlist is in use. */
internal fun withConnection(context: Context, title: String, play: () -> Unit) {
    val app = context.openIptvApp()
    app.scope.launch {
        val begin = withContext(Dispatchers.IO) { app.store.beginStream(title, true) }
        when {
            begin.play -> play()
            begin.closed -> Connections.notice = CLOSED_NOTICE
            else -> Connections.full = begin
        }
    }
}

/** The Sync Hub's admin closed this profile's connection to the playlist (#115). */
internal const val CLOSED_TEXT = "The Sync Hub's admin closed your connection to this playlist."
internal val CLOSED_NOTICE = "Connection closed" to CLOSED_TEXT

/** What the preview says when it could not start: it has no room for buttons. */
internal fun fullNote(begin: StreamBegin): String {
    if (begin.closed) return CLOSED_TEXT
    val who = begin.holders.map { it.device }.filter { it.isNotBlank() }
    val by = if (who.isEmpty()) "" else ", by ${who.joinToString(", ")}"
    return tf("{max}{by}. Choose another playlist to watch now.", "max" to connectionsInUse(begin.max), "by" to by)
}

/** "The only connection on this playlist is in use", or "All 3 connections ... are". */
private fun connectionsInUse(max: UInt): String =
    if (max == 1u) "The only connection on this playlist is in use" else tf("All {max} connections on this playlist are in use", "max" to max)

/** Who holds the account's connections, and the way to another playlist. */
@Composable
internal fun ConnectionsFullDialog() {
    val begin = Connections.full ?: return
    val change = remember { FocusRequester() }
    val close = { Connections.full = null }
    LaunchedEffect(begin) {
        withFrameNanos {}
        change.tryFocus()
    }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier.width(640.dp).background(HomeCard, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Text(connectionsInUse(begin.max), color = TextColor, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines)
            Text("It cannot be watched here until one of them stops. Choose another playlist to watch now.", color = Muted, fontSize = 14.sp, lineHeight = WrappedLines)
            Spacer(Modifier.height(14.dp))
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                begin.holders.forEach { holder -> HolderRow(holder) }
            }
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.align(Alignment.End)) {
                ActionButton("Change Playlist", Tone.Primary, Modifier.focusRequester(change)) {
                    close()
                    Connections.changePlaylist()
                }
                ActionButton("OK", onClick = close)
            }
        }
    }
}

/** A message from the Sync Hub's connection sharing, with OK (#40). */
@Composable
internal fun ConnectionsNoticeDialog() {
    val (title, message) = Connections.notice ?: return
    val ok = remember { FocusRequester() }
    val close = { Connections.notice = null }
    LaunchedEffect(title, message) {
        withFrameNanos {}
        ok.tryFocus()
    }
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            modifier = Modifier.width(560.dp).background(HomeCard, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Text(title, color = TextColor, fontSize = 20.sp, fontWeight = FontWeight.Bold, lineHeight = WrappedLines)
            Spacer(Modifier.height(6.dp))
            Text(message, color = Muted, fontSize = 15.sp, lineHeight = WrappedLines)
            Spacer(Modifier.height(16.dp))
            ActionButton("OK", Tone.Primary, Modifier.align(Alignment.End).focusRequester(ok), onClick = close)
        }
    }
}

@Composable
private fun HolderRow(holder: StreamHolderInfo) {
    Column(Modifier.fillMaxWidth().background(SurfaceRaised, RoundedCornerShape(8.dp)).padding(horizontal = 12.dp, vertical = 8.dp)) {
        Text(holder.device.ifBlank { "A paired device" }, color = TextColor, fontSize = 16.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (holder.title.isNotBlank()) Text(holder.title, color = Muted, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
