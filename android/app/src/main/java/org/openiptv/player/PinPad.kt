package org.openiptv.player

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.launch
import uniffi.openiptv_mobile.PinResult
import uniffi.openiptv_mobile.PlaylistStore

private val Rows = listOf(listOf("1", "2", "3"), listOf("4", "5", "6"), listOf("7", "8", "9"), listOf("Clear", "0", "OK"))

/** Digits picked with the remote, because a PIN should not need the full keyboard. */
@Composable
private fun PinPad(title: String, problem: String?, onCancel: () -> Unit, onSubmit: (String) -> Unit) {
    var digits by remember { mutableStateOf("") }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        first.tryFocus()
    }
    Dialog(onDismissRequest = onCancel) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.background(HomeCard, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Heading(title)
            Spacer(Modifier.height(8.dp))
            Text(if (digits.isEmpty()) " " else "•".repeat(digits.length), color = Color.White, fontSize = 24.sp)
            Note(problem ?: " ", Problem, maxLines = 2)
            Spacer(Modifier.height(8.dp))
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Rows.forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { key ->
                            FocusCard(
                                onClick = {
                                    when (key) {
                                        "Clear" -> digits = ""
                                        "OK" -> {
                                            onSubmit(digits)
                                            digits = ""
                                        }
                                        else -> if (digits.length < 8) digits += key
                                    }
                                },
                                modifier = Modifier.size(72.dp, 44.dp).then(if (key == "5") Modifier.focusRequester(first) else Modifier),
                                shape = RoundedCornerShape(8.dp),
                                container = if (key == "OK") Teal else SurfaceColor,
                                focused = if (key == "OK") TealFocused else SurfaceColor,
                            ) {
                                Box(Modifier.align(Alignment.Center)) { Text(key, color = Color.White, fontSize = 16.sp) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** Asks for the access token a Sync Hub's admin page is showing. `onEntry` tries it, and returns what went wrong. */
@Composable
internal fun SyncPinPrompt(onCancel: () -> Unit, onEntry: suspend (String) -> String?) {
    var problem by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    PinPad("Access token from the Sync Hub", problem, onCancel = onCancel) { entry ->
        problem = "Checking..."
        scope.launch { problem = onEntry(entry) }
    }
}

/** Asks for a profile's PIN. `problem` comes from whoever checks it. */
@Composable
internal fun ProfilePinPrompt(name: String, problem: String?, onCancel: () -> Unit, onEntry: (String) -> Unit) {
    PinPad(tf("{name}'s PIN", "name" to name), problem, onCancel = onCancel, onSubmit = onEntry)
}

/**
 * The Sync Hub has a new list this TV has not agreed to follow. Only an answer closes this, and
 * focus starts on keeping things as they are, because accepting replaces what is on the TV.
 */
@Composable
internal fun NewListPrompt(name: String, onAccept: () -> Unit, onDecline: () -> Unit) {
    val decline = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        decline.tryFocus()
    }
    Dialog(onDismissRequest = {}) {
        Column(
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.background(HomeCard, RoundedCornerShape(12.dp)).padding(24.dp),
        ) {
            Heading("New Playlists on the Sync Hub")
            Note(tf("{name} has new playlists and settings for this {deviceNoun}.", "name" to name, "deviceNoun" to deviceNoun()), maxLines = 2)
            Note(tf("Accept & Sync replaces this {deviceNoun}'s playlists and settings with the hub's, including any playlist you added here, and makes them read-only. Favourites and watch history stay.", "deviceNoun" to deviceNoun()), maxLines = 4)
            Note(tf("Decline & Keep Local keeps everything here as it is, and disconnects this {deviceNoun} from the Sync Hub.", "deviceNoun" to deviceNoun()), maxLines = 3)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ActionButton("Accept & Sync", Tone.Warning, onClick = onAccept)
                ActionButton("Decline & Keep Local", Tone.Primary, Modifier.focusRequester(decline), onDecline)
            }
        }
    }
}

/** Asks for the saved PIN. `onDone` is true when the content can now open. */
@Composable
internal fun PinPrompt(store: PlaylistStore, onDone: (Boolean) -> Unit) {
    var problem by remember { mutableStateOf<String?>(null) }
    PinPad("Enter PIN", problem, onCancel = { onDone(false) }) { entry ->
        when (val result = store.checkPin(entry)) {
            PinResult.Correct -> onDone(true)
            PinResult.PinRemoved -> onDone(true)
            PinResult.Wrong -> problem = "That PIN is not right."
            is PinResult.Wait -> problem = tf("Too many tries. Wait {seconds} seconds.", "seconds" to result.seconds)
        }
    }
}

/** Asks for a new PIN twice. */
@Composable
internal fun NewPinPrompt(store: PlaylistStore, onDone: (Boolean) -> Unit) {
    var first by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    PinPad(if (first == null) "New PIN, 4 to 8 digits" else "Repeat the PIN", problem, onCancel = { onDone(false) }) { entry ->
        val earlier = first
        if (earlier == null) {
            first = entry
            problem = null
        } else {
            try {
                store.setPin(earlier, entry)
                onDone(true)
            } catch (error: uniffi.openiptv_mobile.PlaylistException) {
                first = null
                problem = error.message
            }
        }
    }
}
