package org.openiptv.player

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/*
 * The round buttons of a movie or series page (#66). Each shows only its icon until it is the
 * active one, when its word slides out to the right and pushes the rest along. On a TV the active
 * one is the focused one; a touch screen has no focus, so a tap shows the word for a moment.
 */

/** Which button a tap last showed the word of, on a touch screen. */
internal class RevealGroup {
    var shown by mutableStateOf<String?>(null)
    var taps by mutableStateOf(0)
}

@Composable
internal fun rememberRevealGroup(): RevealGroup {
    val touch = isTouch()
    // A touch screen has no focus to show, so Play's word shows as the page opens, as a TV's
    // focused Play does (#68), until another button is tapped.
    val group = remember { RevealGroup().apply { if (touch) shown = "play" } }
    LaunchedEffect(group.taps) {
        if (group.shown == null || group.taps == 0) return@LaunchedEffect
        delay(2_500)
        group.shown = null
    }
    return group
}

private val RoundFill = Color(0xFF202A40)

/** A round button whose label slides out while it is active. */
@Composable
internal fun RevealButton(
    key: String,
    label: String,
    group: RevealGroup,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    size: Dp = 44.dp,
    onClick: () -> Unit,
    icon: @Composable () -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    val active = focused || group.shown == key
    val fill = if (primary) Teal else RoundFill
    val touch = isTouch()
    FocusCard(
        onClick = {
            if (touch) {
                group.shown = key
                group.taps += 1
            }
            onClick()
        },
        modifier = modifier.height(size).onFocusChanged { focused = it.hasFocus }.semantics { contentDescription = label },
        shape = RoundedCornerShape(50),
        container = fill,
        focused = if (primary) TealFocused else SurfaceColor,
        edge = fill,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(size), contentAlignment = Alignment.Center) { icon() }
            AnimatedVisibility(
                visible = active,
                enter = expandHorizontally(expandFrom = Alignment.Start) + fadeIn(),
                exit = shrinkHorizontally(shrinkTowards = Alignment.Start) + fadeOut(),
            ) {
                Text(label, fontSize = 15.sp, color = Color.White, maxLines = 1, modifier = Modifier.padding(end = 18.dp))
            }
        }
    }
}

/** The smaller button beside Play, for a title stopped part way: it is drawn in a 44 dp row. */
@Composable
internal fun SmallRevealButton(key: String, label: String, group: RevealGroup, modifier: Modifier = Modifier, onClick: () -> Unit, icon: @Composable () -> Unit) {
    Box(Modifier.height(44.dp), contentAlignment = Alignment.Center) {
        RevealButton(key, label, group, modifier, size = 34.dp, onClick = onClick, icon = icon)
    }
}

private fun DrawScope.unit(across: Float) = size.minDimension / across

/** A play triangle. */
@Composable
internal fun PlayIcon(size: Dp = 18.dp, color: Color = Color.White) {
    Canvas(Modifier.size(size)) {
        val u = unit(20f)
        val path = Path().apply {
            moveTo(5.5f * u, 2.5f * u)
            lineTo(17.5f * u, 10f * u)
            lineTo(5.5f * u, 17.5f * u)
            close()
        }
        drawPath(path, color)
    }
}

/** A small play triangle inside an arrow going round backwards: Restart. */
@Composable
internal fun RestartIcon(size: Dp = 20.dp, color: Color = Color.White) {
    Canvas(Modifier.size(size)) {
        val u = unit(20f)
        val stroke = Stroke(width = 1.8f * u, cap = StrokeCap.Round)
        // Anticlockwise from the top left, round the bottom, to the top, with the gap ahead of it.
        drawArc(color, startAngle = 210f, sweepAngle = -300f, useCenter = false, topLeft = Offset(2.5f * u, 2.5f * u), size = Size(15f * u, 15f * u), style = stroke)
        // The arrowhead at the top, pointing left, the way the arc goes.
        val tip = Offset(8.6f * u, 2.5f * u)
        val head = Path().apply {
            moveTo(tip.x + 2.6f * u, tip.y - 2.6f * u)
            lineTo(tip.x, tip.y)
            lineTo(tip.x + 2.6f * u, tip.y + 2.6f * u)
        }
        drawPath(head, color, style = Stroke(width = 1.8f * u, cap = StrokeCap.Round, join = StrokeJoin.Round))
        val play = Path().apply {
            moveTo(8.3f * u, 6.9f * u)
            lineTo(13.4f * u, 10f * u)
            lineTo(8.3f * u, 13.1f * u)
            close()
        }
        drawPath(play, color)
    }
}

/** An eye, struck through while the title is not watched. */
@Composable
internal fun EyeIcon(watched: Boolean, size: Dp = 22.dp) {
    val color = if (watched) Teal else Color.White
    Canvas(Modifier.size(size)) {
        val u = unit(22f)
        val stroke = Stroke(width = 1.8f * u, cap = StrokeCap.Round, join = StrokeJoin.Round)
        val outline = Path().apply {
            moveTo(2f * u, 11f * u)
            quadraticTo(11f * u, 1f * u, 20f * u, 11f * u)
            quadraticTo(11f * u, 21f * u, 2f * u, 11f * u)
            close()
        }
        drawPath(outline, color, style = stroke)
        drawCircle(color, radius = 3.2f * u, center = Offset(11f * u, 11f * u))
        if (!watched) {
            // A backslash through it.
            drawLine(color, Offset(4f * u, 3f * u), Offset(18f * u, 19f * u), strokeWidth = 1.8f * u, cap = StrokeCap.Round)
        }
    }
}

/** A speaker with two sound waves: the title's audio language (#113). */
@Composable
internal fun SpeakerIcon(size: Dp = 22.dp, color: Color = Color.White) {
    Canvas(Modifier.size(size)) {
        val u = unit(22f)
        val body = Path().apply {
            moveTo(3f * u, 8.5f * u)
            lineTo(7f * u, 8.5f * u)
            lineTo(11.5f * u, 4.5f * u)
            lineTo(11.5f * u, 17.5f * u)
            lineTo(7f * u, 13.5f * u)
            lineTo(3f * u, 13.5f * u)
            close()
        }
        drawPath(body, color, style = Stroke(width = 1.7f * u, join = StrokeJoin.Round))
        val wave = Stroke(width = 1.7f * u, cap = StrokeCap.Round)
        drawArc(color, startAngle = -45f, sweepAngle = 90f, useCenter = false, topLeft = Offset(9.5f * u, 7f * u), size = Size(8f * u, 8f * u), style = wave)
        drawArc(color, startAngle = -50f, sweepAngle = 100f, useCenter = false, topLeft = Offset(8f * u, 3.5f * u), size = Size(15f * u, 15f * u), style = wave)
    }
}
