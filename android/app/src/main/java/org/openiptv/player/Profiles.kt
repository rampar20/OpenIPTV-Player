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
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.ProfileInfo
import uniffi.openiptv_mobile.ProfileOpen

/**
 * The Sync Hub's profiles, shown after the splash while the hub has them on. Each person's
 * favourites, watch progress, and category order come with their profile. Focus starts on the
 * profile opened last on this TV. A profile with a PIN asks for it on the number pad.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ProfileScreen(store: PlaylistStore, onOpened: () -> Unit) {
    val profiles = remember { store.profiles() }
    val start = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    var asking by remember { mutableStateOf<ProfileInfo?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        withFrameNanos {}
        start.tryFocus()
    }
    // Opening checks the PIN, which takes a moment on a TV, so it runs off the main thread.
    val open: (ProfileInfo, String) -> Unit = { profile, pin ->
        if (!busy) {
            busy = true
            scope.launch {
                val outcome = withContext(Dispatchers.IO) { store.openProfile(profile.id, pin) }
                busy = false
                when (outcome) {
                    ProfileOpen.Opened -> {
                        asking = null
                        onOpened()
                    }
                    ProfileOpen.WrongPin -> problem = "That PIN is not right."
                    is ProfileOpen.Wait -> problem = tf("Too many tries. Wait {seconds} seconds.", "seconds" to outcome.seconds)
                    ProfileOpen.Gone -> {
                        asking = null
                        problem = tf("{name} is no longer on the Sync Hub.", "name" to profile.name)
                    }
                }
            }
        }
    }
    Screen {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.fillMaxWidth().height(84.dp).padding(horizontal = 32.dp),
        ) {
            AssetIcon("OpenIPTV_logo", 64.dp, width = 150.dp)
        }
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
        Spacer(Modifier.weight(1f))
        Text(
            "Who's watching?",
            color = TextColor,
            fontSize = 30.sp,
            fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.height(32.dp))
        // Up to six to a row, each row centred.
        // Three to a row on a phone.
        val phone = isPhone()
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(if (phone) 12.dp else 24.dp, Alignment.CenterHorizontally),
            verticalArrangement = Arrangement.spacedBy(20.dp),
            maxItemsInEachRow = PROFILES_PER_ROW,
            modifier = Modifier.fillMaxWidth().padding(horizontal = if (phone) 12.dp else 48.dp),
        ) {
            profiles.forEach { profile ->
                val first = profile.lastUsed || (profiles.none { it.lastUsed } && profile == profiles.first())
                ProfileTile(profile, if (first) Modifier.focusRequester(start) else Modifier) {
                    problem = null
                    if (profile.hasPin) asking = profile else open(profile, "")
                }
            }
        }
        Spacer(Modifier.height(24.dp))
        Text(
            problem ?: if (busy && asking == null) "Opening..." else " ",
            color = if (problem != null) Problem else Muted,
            fontSize = 15.sp,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
        Spacer(Modifier.weight(1f))
    }
    asking?.let { profile ->
        ProfilePinPrompt(
            name = profile.name,
            problem = problem,
            onCancel = {
                asking = null
                problem = null
            },
            onEntry = { pin ->
                problem = "Checking..."
                open(profile, pin)
            },
        )
    }
}

private const val PROFILES_PER_ROW = 6

@Composable
private fun ProfileTile(profile: ProfileInfo, modifier: Modifier, onClick: () -> Unit) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, modifier = Modifier.width(116.dp)) {
        FocusCard(
            onClick = onClick,
            modifier = modifier.size(96.dp),
            shape = CircleShape,
            container = SurfaceRaised,
            focused = Teal,
            focusScale = 1.08f,
        ) {
            ProfilePicture(profile, 40.sp)
            // On a dark disc, so it shows over a picture too.
            if (profile.hasPin) {
                Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 6.dp).size(24.dp).background(Color(0xB0000000), CircleShape), contentAlignment = Alignment.Center) {
                    Padlock(14.dp, Color.White)
                }
            }
        }
        Spacer(Modifier.height(10.dp))
        Text(profile.name, color = TextColor, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}

/**
 * Tells the app that the open profile changed here, as a favourite added, so it goes to the Sync
 * Hub at once rather than at the next check, and reaches the profile's other devices (#96).
 */
internal object ProfileNudge {
    var count by mutableIntStateOf(0)
        private set

    fun changed() {
        count += 1
    }
}
