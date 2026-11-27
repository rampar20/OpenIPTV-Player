package org.openiptv.player

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** At least this long from launch, when the window starts showing it, so a quick load does not flash the logo past. */
internal const val SplashMinimumMillis = 1_200L
/** A panel that never answers should not keep the viewer from changing playlist. */
internal const val SplashLimitMillis = 60_000L
/** Home's icons get no longer than this to decode. Without them it still opens, and they appear when ready. */
internal const val SplashIconLimitMillis = 1_000L
/** Home's first frames draw behind the logo, so the fade never shows it half drawn. */
internal const val SplashSettleFrames = 3
internal const val SplashFadeMillis = 300

/**
 * The logo while the first playlist loads. The image and its size match
 * `drawable/splash_window`, so nothing moves when the app's first frame replaces the window.
 *
 * The pulse and the fade are read only while drawing, so they never compose this again. Composing
 * it asks the resources for the logo, which waits on the lock the asset loads behind Home hold. On
 * a Shield short of memory one of those stalled holding it, and the app stopped answering.
 */
@Composable
internal fun SplashScreen(playlistName: String?, opacity: () -> Float) {
    val pulse by rememberInfiniteTransition(label = "splash").animateFloat(
        initialValue = 0.45f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(900, easing = LinearEasing), RepeatMode.Reverse),
        label = "splash text",
    )
    val logo = painterResource(R.drawable.splash_logo)
    // On a phone the logo would fill the width, so it takes three quarters of that (#44).
    val screenWidth = LocalConfiguration.current.screenWidthDp.toFloat()
    val logoWidth = if (isPhone()) minOf(420f, screenWidth) * 0.75f else 420f
    Box(Modifier.fillMaxSize().graphicsLayer { alpha = opacity() }.background(Panel)) {
        Image(
            painter = logo,
            contentDescription = "OpenIPTV",
            modifier = Modifier.align(Alignment.Center).size(logoWidth.dp, (logoWidth * 179f / 420f).dp),
        )
        Text(
            if (playlistName == null) "Loading..." else tf("Loading {playlistName}...", "playlistName" to playlistName),
            color = Muted,
            fontSize = 14.sp,
            modifier = Modifier.align(Alignment.Center).offset(y = 120.dp).graphicsLayer { alpha = pulse },
        )
    }
}
