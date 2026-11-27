package org.openiptv.player

import android.view.KeyEvent
import android.widget.Toast
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import coil.compose.AsyncImage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.Programme

private const val HALF_HOUR = 1800L
/** The time the grid shows across at once. A phone shows half as much, so titles still fit. */
private const val SPAN = 2 * 3600L
private const val PHONE_SPAN = 3600L
/** How far the grid goes from now, either way. */
private const val REACH = 24 * 3600L
private val CHANNEL_WIDTH = 230.dp
private val PHONE_CHANNEL_WIDTH = 116.dp
private val ROW_HEIGHT = 54.dp
/** The line at now, the gold of the category in use. */
private val NowLine = Color(0xFFE2B33C)

private fun nowSeconds() = System.currentTimeMillis() / 1000
private fun halfHourOf(seconds: Long) = seconds - Math.floorMod(seconds, HALF_HOUR)

/**
 * The TV guide: a category's channels down the left, time across, and a line at now. The
 * remote moves a highlight from programme to programme, and the strip at the top describes
 * it. OK plays the channel, or a past programme from its archive. One focusable takes every
 * key, since hundreds of cells each taking focus would be slow on these boxes.
 */
@Composable
internal fun GuideScreen(
    store: PlaylistStore,
    heading: String,
    channels: List<Item>,
    /** The row the highlight starts on: the channel being previewed. */
    startRow: Int,
    time24h: Boolean,
    askPin: ((Boolean) -> Unit) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val phone = isPhone()
    val span = if (phone) PHONE_SPAN else SPAN
    val channelWidth = if (phone) PHONE_CHANNEL_WIDTH else CHANNEL_WIDTH
    val list = rememberLazyListState(initialFirstVisibleItemIndex = (startRow - 2).coerceAtLeast(0))
    val grid = remember { FocusRequester() }
    val programmes = remember { mutableStateMapOf<String, List<Programme>>() }
    var now by remember { mutableLongStateOf(nowSeconds()) }
    var row by remember { mutableIntStateOf(startRow.coerceIn(0, maxOf(0, channels.lastIndex))) }
    var at by remember { mutableLongStateOf(now) }
    var windowStart by remember { mutableLongStateOf(halfHourOf(now)) }
    LaunchedEffect(Unit) {
        withFrameNanos {}
        grid.tryFocus()
        while (true) {
            delay(30_000)
            now = nowSeconds()
        }
    }
    val clock = remember(time24h) { java.text.SimpleDateFormat(if (time24h) "HH:mm" else "h:mm a", java.util.Locale.getDefault()) }
    val time = { seconds: Long -> clock.format(java.util.Date(seconds * 1000)) }
    val channel = channels.getOrNull(row)
    val rows = channel?.let { programmes[it.id] }.orEmpty()
    val chosen = rows.firstOrNull { it.start <= at && at < it.stop }

    // Keeps the highlight's time inside the grid, moving the grid by half hours.
    val show = { seconds: Long ->
        // Never back before now (#81): past programmes are in Catch Up.
        at = seconds.coerceIn(now, now + REACH)
        if (at < windowStart) windowStart = halfHourOf(at)
        while (at >= windowStart + span - HALF_HOUR / 2) windowStart += HALF_HOUR
    }
    val moveRow = { to: Int ->
        if (to in channels.indices) {
            row = to
            scope.launch {
                val visible = list.layoutInfo.visibleItemsInfo
                if (visible.none { it.index == to } || visible.first().index == to || visible.last().index == to) {
                    list.animateScrollToItem((to - 2).coerceAtLeast(0))
                }
            }
        }
    }
    val play = play@{
        val picked = channel ?: return@play
        val programme = chosen
        val open = { item: Item ->
            val past = programme != null && programme.stop <= now
            val archived = item.archiveDays > 0u && programme != null && programme.start >= now - item.archiveDays.toLong() * 86_400
            when {
                programme != null && programme.start > now ->
                    Toast.makeText(context, tf("{title} starts at {start}", "title" to programme.title, "start" to time(programme.start)), Toast.LENGTH_SHORT).show()
                past && archived -> scope.launch {
                    val url = runCatching { withContext(Dispatchers.IO) { store.archiveUrl(item, programme!!.start, programme.stop) } }.getOrNull()
                    if (url == null) {
                        Toast.makeText(context, tr("This programme cannot be played."), Toast.LENGTH_SHORT).show()
                    } else {
                        withConnection(context, "${item.title} - ${programme!!.title}") {
                            context.startActivity(playerIntent(context, url, item.userAgent, item.referrer))
                        }
                    }
                }
                past -> Toast.makeText(context, tr("This channel keeps no archive of past programmes."), Toast.LENGTH_SHORT).show()
                else -> playTitle(context, item, channels = channels)
            }
        }
        if (picked.blocked) askPin { unlocked -> if (unlocked) open(picked.copy(blocked = false)) } else open(picked)
    }

    // A touch screen picks with a tap, and a second tap on the same programme plays it.
    val tap = { index: Int, seconds: Long? ->
        val item = channels.getOrNull(index)
        val target = seconds ?: now
        val hit = item?.let { programmes[it.id] }.orEmpty().firstOrNull { it.start <= target && target < it.stop }
        // The name of the channel already picked, or the programme already picked, or a gap in its guide.
        val again = index == row && (seconds == null || hit == chosen)
        if (again) {
            play()
        } else {
            row = index
            show(hit?.start?.coerceAtLeast(windowStart) ?: target)
        }
    }
    // A sideways swipe moves the grid by half hours, as Left and Right do.
    var swiped by remember { mutableFloatStateOf(0f) }
    val earliest = halfHourOf(now)
    val latest = halfHourOf(now + REACH) - span

    Screen {
        TopBar(if (phone) heading else tf("TV Guide  |  {heading}", "heading" to heading))
        Column(Modifier.fillMaxSize().padding(horizontal = if (phone) 8.dp else 20.dp, vertical = 10.dp)) {
            // What the highlight is on.
            Column(Modifier.fillMaxWidth().height(92.dp)) {
                Text(
                    chosen?.title ?: channel?.let { if (it.blocked) "Locked channel" else "No programme information" }.orEmpty(),
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                    color = Color.White,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    listOfNotNull(channel?.title, chosen?.let { "${time(it.start)} - ${time(it.stop)}" }).joinToString("   "),
                    fontSize = 14.sp,
                    color = Teal,
                    maxLines = 1,
                )
                Text(chosen?.description.orEmpty(), fontSize = 13.sp, color = Muted, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = WrappedLines)
            }
            if (channels.isEmpty()) {
                Note("No channels in this category.")
                return@Column
            }
            BoxWithConstraints(
                Modifier
                    .fillMaxSize()
                    .focusRequester(grid)
                    .onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when (event.nativeKeyEvent.keyCode) {
                            KeyEvent.KEYCODE_DPAD_RIGHT -> show(chosen?.stop ?: (halfHourOf(at) + HALF_HOUR))
                            KeyEvent.KEYCODE_DPAD_LEFT -> {
                                val previous = rows.lastOrNull { it.stop <= (chosen?.start ?: at) && it.stop > (chosen?.start ?: at) - HALF_HOUR * 6 }
                                show(previous?.start ?: ((chosen?.start ?: halfHourOf(at)) - HALF_HOUR))
                            }
                            KeyEvent.KEYCODE_DPAD_UP -> moveRow(row - 1)
                            KeyEvent.KEYCODE_DPAD_DOWN -> moveRow(row + 1)
                            KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_PAGE_UP -> moveRow((row - 8).coerceAtLeast(0))
                            KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_PAGE_DOWN -> moveRow((row + 8).coerceAtMost(channels.lastIndex))
                            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> {
                                if (event.nativeKeyEvent.repeatCount == 0) play()
                            }
                            else -> return@onPreviewKeyEvent false
                        }
                        true
                    }
                    .focusable(),
            ) {
                val perSecond: Dp = (maxWidth - channelWidth) / span.toFloat()
                val halfHourPx = with(LocalDensity.current) { (perSecond * HALF_HOUR.toFloat()).toPx() }
                Column(Modifier.fillMaxSize()) {
                    // The half hours across the top.
                    Box(Modifier.fillMaxWidth().height(28.dp)) {
                        for (step in 0 until (span / HALF_HOUR).toInt()) {
                            val mark = windowStart + step * HALF_HOUR
                            Text(
                                time(mark),
                                fontSize = 13.sp,
                                color = Muted,
                                modifier = Modifier.offset(x = channelWidth + perSecond * (mark - windowStart).toFloat() + 6.dp),
                            )
                        }
                    }
                    Box(
                        Modifier.fillMaxSize().pointerInput(halfHourPx, earliest, latest) {
                            detectHorizontalDragGestures(onDragEnd = { swiped = 0f }) { change, amount ->
                                change.consume()
                                swiped += amount
                                // Dragging the grid right brings earlier times into view.
                                while (swiped >= halfHourPx && windowStart > earliest) {
                                    windowStart -= HALF_HOUR
                                    swiped -= halfHourPx
                                }
                                while (swiped <= -halfHourPx && windowStart < latest) {
                                    windowStart += HALF_HOUR
                                    swiped += halfHourPx
                                }
                            }
                        },
                    ) {
                        LazyColumn(state = list, verticalArrangement = Arrangement.spacedBy(3.dp), modifier = Modifier.fillMaxSize()) {
                            itemsIndexed(channels, key = { index, item -> "$index|${item.id}" }) { index, item ->
                                LaunchedEffect(item.id) {
                                    if (programmes[item.id] == null) {
                                        programmes[item.id] = runCatching { withContext(Dispatchers.IO) { store.programmes(item) } }.getOrDefault(emptyList())
                                    }
                                }
                                GuideRow(
                                    number = index + 1,
                                    channel = item,
                                    programmes = programmes[item.id],
                                    selected = index == row,
                                    at = at,
                                    windowStart = windowStart,
                                    perSecond = perSecond,
                                    now = now,
                                    span = span,
                                    channelWidth = channelWidth,
                                    onTap = { seconds -> tap(index, seconds) },
                                )
                            }
                        }
                        // Now, as a line through every row.
                        if (now in windowStart until windowStart + span) {
                            val x = channelWidth + perSecond * (now - windowStart).toFloat()
                            Canvas(Modifier.fillMaxHeight().width(2.dp).offset(x = x)) {
                                drawLine(NowLine, Offset(size.width / 2, 0f), Offset(size.width / 2, size.height), strokeWidth = size.width)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun GuideRow(
    number: Int,
    channel: Item,
    programmes: List<Programme>?,
    selected: Boolean,
    at: Long,
    windowStart: Long,
    perSecond: Dp,
    now: Long,
    span: Long,
    channelWidth: Dp,
    /** A tap: on the time it was at, or on the channel's name, which is null. */
    onTap: (Long?) -> Unit,
) {
    val windowEnd = windowStart + span
    val phone = isPhone()
    Row(Modifier.fillMaxWidth().height(ROW_HEIGHT)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .width(channelWidth)
                .pointerInput(Unit) { detectTapGestures { onTap(null) } }
                .fillMaxHeight()
                .padding(end = 4.dp)
                .background(if (selected) SurfaceColor else SurfaceRaised, RoundedCornerShape(6.dp))
                .padding(horizontal = 8.dp),
        ) {
            // A phone's narrow column keeps the logo and name.
            if (!phone) Text("$number", fontSize = 13.sp, color = Muted, modifier = Modifier.width(30.dp))
            Box(Modifier.size(if (phone) 28.dp else 34.dp).background(LogoBackdrop, RoundedCornerShape(4.dp)).padding(3.dp), contentAlignment = Alignment.Center) {
                if (channel.poster != null && !channel.blocked) {
                    AsyncImage(model = channel.poster, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
                }
            }
            Spacer(Modifier.width(if (phone) 6.dp else 8.dp))
            Text(channel.title, fontSize = if (phone) 12.sp else 14.sp, color = Color.White, maxLines = if (phone) 2 else 1, overflow = TextOverflow.Ellipsis, lineHeight = WrappedLines)
        }
        Box(
            Modifier.fillMaxSize().clip(RoundedCornerShape(6.dp)).pointerInput(windowStart, perSecond) {
                detectTapGestures { spot -> onTap(windowStart + (spot.x / perSecond.toPx()).toLong()) }
            },
        ) {
            val shown = programmes.orEmpty().filter { it.stop > windowStart && it.start < windowEnd }
            if (shown.isEmpty()) {
                // One block for the whole row, with what is known.
                GuideCell(
                    text = when {
                        channel.blocked -> "Locked"
                        programmes == null -> "Loading..."
                        else -> "No information"
                    },
                    left = 0.dp,
                    width = perSecond * span.toFloat(),
                    highlighted = selected,
                    airing = false,
                )
            }
            // The highlight in a gap the guide does not cover: its half hour.
            if (selected && shown.isNotEmpty() && shown.none { it.start <= at && at < it.stop }) {
                val from = maxOf(halfHourOf(at), windowStart)
                val to = minOf(halfHourOf(at) + HALF_HOUR, windowEnd)
                GuideCell(text = "No information", left = perSecond * (from - windowStart).toFloat(), width = perSecond * (to - from).toFloat(), highlighted = true, airing = false)
            }
            shown.forEach { programme ->
                val from = maxOf(programme.start, windowStart)
                val to = minOf(programme.stop, windowEnd)
                GuideCell(
                    text = programme.title,
                    left = perSecond * (from - windowStart).toFloat(),
                    width = perSecond * (to - from).toFloat(),
                    highlighted = selected && programme.start <= at && at < programme.stop,
                    airing = programme.start <= now && now < programme.stop,
                )
            }
        }
    }
}

@Composable
private fun GuideCell(text: String, left: Dp, width: Dp, highlighted: Boolean, airing: Boolean) {
    val shape = RoundedCornerShape(5.dp)
    Box(
        contentAlignment = Alignment.CenterStart,
        modifier = Modifier
            .offset(x = left)
            .width((width - 3.dp).coerceAtLeast(2.dp))
            .fillMaxHeight()
            .background(if (highlighted) Teal else if (airing) Color(0xFF1E3346) else HomeCard, shape)
            .then(if (highlighted) Modifier.border(2.dp, FocusRing, shape) else Modifier.border(1.dp, CardEdge, shape))
            .padding(horizontal = 8.dp),
    ) {
        Text(text, fontSize = 13.sp, color = Color.White, maxLines = 2, overflow = TextOverflow.Ellipsis, lineHeight = WrappedLines)
    }
}
