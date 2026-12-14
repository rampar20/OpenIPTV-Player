package org.openiptv.player

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.TextUnit
import uniffi.openiptv_mobile.ProfileInfo
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.DeviceFontFamilyName
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.tv.material3.LocalContentColor
import androidx.tv.material3.Border
import androidx.tv.material3.ClickableSurfaceDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.darkColorScheme
import coil.compose.AsyncImage
import coil.imageLoader
import coil.decode.SvgDecoder
import coil.request.ImageRequest
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

// The desktop's colors, from crates/openiptv-desktop/src/theme.rs.
internal val TextColor = Color(0xFFF5F8FF)
internal val Muted = Color(0xFFBAC6D6)
internal val Panel = Color(0xFF0B1220)
internal val SurfaceColor = Color(0xFF2D3748)
internal val SurfaceRaised = Color(0xFF1A2434)
internal val HomeCard = Color(0xFF162034)
internal val CardEdge = Color(0xFF3A4A66)
internal val Teal = Color(0xFF008080)
/** Behind channel logos, which are often transparent and drawn for a light page. Kept in one
 * place while the right shade is found, with the desktop's `LOGO_BACKDROP`. */
internal val LogoBackdrop = Color(0xFF137A80)
internal val TealFocused = Color(0xFF009696)
internal val Danger = Color(0xFFBA2A32)
internal val Problem = Color(0xFFFF8A80)
internal val FocusRing = Color(0xFFAAF5F5)
internal val SelectedEdge = Color(0xFFE2B33C)
internal val FieldFill = Color(0xFF182236)
private val MarkFill = Color(0xFF202A40)

/**
 * The line height for text that wraps. TV Material's default style keeps 24sp lines whatever
 * the font size, which leaves wide gaps between the lines of smaller text.
 */
internal val WrappedLines = 1.25.em

/** Stands in for the desktop's Impact, which Android does not have. */
internal val HeavyFont = FontFamily(Font(DeviceFontFamilyName("sans-serif-condensed"), FontWeight.Bold))

/** A screen's way of remembering what had focus, so coming back returns to it. */
internal class FocusMemory {
    private val requesters = HashMap<String, FocusRequester>()
    var last by mutableStateOf<String?>(null)
    /** A choice the screen keeps while a page opened from it is in front, as Favourites' section. */
    var chosen by mutableStateOf<String?>(null)
    fun of(key: String): FocusRequester = requesters.getOrPut(key) { FocusRequester() }

    fun restore(default: String) {
        val wanted = last ?: default
        if (!of(wanted).tryFocus() && wanted != default) of(default).tryFocus()
    }
}

/** False when nothing on screen uses this requester, such as a row scrolled out of view. */
internal fun FocusRequester.tryFocus(): Boolean = try {
    requestFocus()
} catch (_: IllegalStateException) {
    false
}

internal fun Modifier.remembered(memory: FocusMemory, key: String): Modifier =
    this.focusRequester(memory.of(key)).onFocusChanged { if (it.hasFocus) memory.last = key }

/**
 * As the last screen goes away, Android hands focus to this screen's first button before that
 * button is listening for it, and the button then draws no ring. So this waits until the screen's
 * buttons are listening, and clears focus first, because asking the button that has it does nothing.
 */
@Composable
internal fun RestoreFocus(memory: FocusMemory, default: String) {
    val focusManager = LocalFocusManager.current
    LaunchedEffect(Unit) {
        withFrameNanos {}
        withFrameNanos {}
        focusManager.clearFocus(force = true)
        memory.restore(default)
    }
}

@Composable
internal fun OpenIptvTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = darkColorScheme(surface = Panel, background = Panel, onSurface = TextColor), content = content)
}

@Composable
internal fun Screen(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxSize().background(Panel), content = content)
}

/**
 * Decodes Home's icons ahead of it at the largest size each is drawn, so its first frame has them.
 * One at a time: each holds the app's asset lock while it opens, and seven at once on a Shield
 * short of memory kept the splash waiting on that lock until Android called the app frozen.
 */
internal suspend fun preloadHomeIcons(context: Context) {
    val density = context.resources.displayMetrics.density
    listOf(
        "OpenIPTV_logo" to 150,
        "LiveTV" to 76,
        "Movies" to 76,
        "Series" to 76,
        "Playlist" to 20,
        "Catchup" to 20,
        "Favorites" to 20,
    ).forEach { (name, dp) ->
        context.imageLoader.execute(
            ImageRequest.Builder(context)
                .data("file:///android_asset/$name.svg")
                .decoderFactory(SvgDecoder.Factory())
                .size((dp * density).toInt())
                .build(),
        )
    }
}

/** An SVG from assets/home_icons. A tint turns the white icons into any color. */
@Composable
internal fun AssetIcon(name: String, size: Dp, tint: Color? = null, modifier: Modifier = Modifier, width: Dp = size) {
    val context = LocalContext.current
    AsyncImage(
        model = remember(name) {
            ImageRequest.Builder(context)
                .data("file:///android_asset/$name.svg")
                .decoderFactory(SvgDecoder.Factory())
                .build()
        },
        contentDescription = null,
        contentScale = ContentScale.Fit,
        colorFilter = tint?.let { ColorFilter.tint(it) },
        modifier = modifier.size(width, size),
    )
}

@Composable
internal fun FocusCard(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(12.dp),
    container: Color = HomeCard,
    focused: Color = container,
    edge: Color = CardEdge,
    focusScale: Float = 1.02f,
    /** A long press of OK, as for a title's own menu. */
    onLongClick: (() -> Unit)? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    if (LocalForm.current.touch) {
        TouchCard(onClick, modifier, shape, container, focused, edge, onLongClick, content)
        return
    }
    Surface(
        onClick = onClick,
        onLongClick = onLongClick,
        modifier = modifier,
        shape = ClickableSurfaceDefaults.shape(shape),
        scale = ClickableSurfaceDefaults.scale(focusedScale = focusScale),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = container,
            contentColor = TextColor,
            focusedContainerColor = focused,
            focusedContentColor = Color.White,
            pressedContainerColor = focused,
            pressedContentColor = Color.White,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, edge), shape = shape),
            focusedBorder = Border(BorderStroke(3.dp, FocusRing), shape = shape),
            pressedBorder = Border(BorderStroke(3.dp, FocusRing), shape = shape),
        ),
        content = content,
    )
}

/**
 * `FocusCard` on a phone or tablet. TV Material's surface answers only a remote's keys, so a
 * touch device draws the same card and takes taps and long presses. In touch mode nothing takes
 * focus, so a screen asking for focus there changes nothing. A keyboard still moves a ring round.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TouchCard(
    onClick: () -> Unit,
    modifier: Modifier,
    shape: Shape,
    container: Color,
    focused: Color,
    edge: Color,
    onLongClick: (() -> Unit)?,
    content: @Composable BoxScope.() -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val hasFocus by interaction.collectIsFocusedAsState()
    Box(
        modifier
            .clip(shape)
            .background(if (hasFocus) focused else container)
            .then(if (pressed) Modifier.background(Color.White.copy(alpha = 0.14f)) else Modifier)
            .border(if (hasFocus) BorderStroke(3.dp, FocusRing) else BorderStroke(1.dp, edge), shape)
            .combinedClickable(interactionSource = interaction, indication = null, onLongClick = onLongClick, onClick = onClick),
    ) {
        CompositionLocalProvider(LocalContentColor provides TextColor) { content() }
    }
}

/** What the desktop draws while a playlist loads: twelve dots going round, with words beneath. */
@Composable
internal fun LoadingOverlay() {
    val turn by rememberInfiniteTransition(label = "loading").animateFloat(
        initialValue = 0f,
        targetValue = (2 * PI).toFloat(),
        animationSpec = infiniteRepeatable(tween(1_142, easing = LinearEasing)),
        label = "loading turn",
    )
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(14.dp),
            // So the words stay readable over whatever is behind them.
            modifier = Modifier.background(Color(0xB0000000), RoundedCornerShape(16.dp)).padding(horizontal = 28.dp, vertical = 20.dp),
        ) {
            Canvas(Modifier.size(106.dp)) {
                val ring = 46.dp.toPx()
                repeat(12) { dot ->
                    val phase = dot / 12f
                    val angle = turn - phase * (2 * PI).toFloat()
                    drawCircle(
                        Color.White.copy(alpha = 1f - phase * 0.8f),
                        radius = 7.dp.toPx(),
                        center = center + Offset(cos(angle) * ring, sin(angle) * ring),
                    )
                }
            }
            Text("Loading...", color = Color.White, fontSize = 16.sp)
        }
    }
}

/** The desktop's mark on the open playlist: whether it loaded. */
@Composable
internal fun LinkPill(connected: Boolean, modifier: Modifier = Modifier) {
    val color = if (connected) Color(0xFF22C55E) else Color(0xFFDC4040)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        modifier = modifier.height(24.dp).border(1.5.dp, color, RoundedCornerShape(12.dp)).padding(start = 6.dp, end = 10.dp),
    ) {
        Canvas(Modifier.size(14.dp)) {
            drawCircle(color)
            val unit = size.width / 14f
            fun stroke(fromX: Float, fromY: Float, toX: Float, toY: Float) = drawLine(
                Color.White,
                center + Offset(fromX * unit, fromY * unit),
                center + Offset(toX * unit, toY * unit),
                strokeWidth = 1.6f * unit,
            )
            if (connected) {
                stroke(-2.8f, 0.3f, -0.7f, 2.4f)
                stroke(-0.7f, 2.4f, 3.1f, -2.4f)
            } else {
                stroke(-2.6f, -2.6f, 2.6f, 2.6f)
                stroke(-2.6f, 2.6f, 2.6f, -2.6f)
            }
        }
        Text(if (connected) "Connected" else "Not connected", color = color, fontSize = 13.sp, maxLines = 1)
    }
}

/** Who uses a playlist on other devices, in red, shaped as `LinkPill` is (#49). */
@Composable
internal fun InUsePill(text: String, modifier: Modifier = Modifier) {
    val color = Color(0xFFDC4040)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        modifier = modifier.height(24.dp).border(1.5.dp, color, RoundedCornerShape(12.dp)).padding(start = 6.dp, end = 10.dp),
    ) {
        // A person, white on a red dot.
        Canvas(Modifier.size(14.dp)) {
            drawCircle(color)
            val unit = size.width / 14f
            drawCircle(Color.White, radius = 2.1f * unit, center = center + Offset(0f, -1.6f * unit))
            drawArc(
                Color.White,
                startAngle = 180f,
                sweepAngle = 180f,
                useCenter = true,
                topLeft = center + Offset(-3.6f * unit, 1.4f * unit),
                size = androidx.compose.ui.geometry.Size(7.2f * unit, 5.4f * unit),
            )
        }
        Text(text, color = color, fontSize = 13.sp, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
    }
}

/** The desktop's pill: teal when selected, otherwise slate. */
@Composable
internal fun Pill(label: String, selected: Boolean = false, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FocusCard(
        onClick = onClick,
        modifier = modifier.height(36.dp),
        shape = RoundedCornerShape(18.dp),
        container = if (selected) Teal else SurfaceColor,
        focused = if (selected) TealFocused else SurfaceColor,
    ) {
        Text(
            label,
            color = Color.White,
            fontSize = 15.sp,
            maxLines = 1,
            modifier = Modifier.align(Alignment.Center).padding(horizontal = 20.dp),
        )
    }
}

internal enum class Tone { Primary, Plain, Warning }

@Composable
internal fun ActionButton(label: String, tone: Tone = Tone.Plain, modifier: Modifier = Modifier, onClick: () -> Unit) =
    InsetButton(label, tone, modifier, 18.dp, onClick)

/** An `ActionButton` with less room beside its word, for a narrow place. */
@Composable
internal fun SlimButton(label: String, modifier: Modifier = Modifier, onClick: () -> Unit) = InsetButton(label, Tone.Plain, modifier, 4.dp, onClick)

@Composable
private fun InsetButton(label: String, tone: Tone, modifier: Modifier, inset: Dp, onClick: () -> Unit) {
    val fill = when (tone) {
        Tone.Primary -> Teal
        Tone.Plain -> SurfaceColor
        Tone.Warning -> Danger
    }
    FocusCard(
        onClick = onClick,
        modifier = modifier.height(40.dp),
        shape = RoundedCornerShape(8.dp),
        container = fill,
        focused = if (tone == Tone.Primary) TealFocused else fill,
    ) {
        Text(label, color = Color.White, fontSize = 15.sp, maxLines = 1, modifier = Modifier.align(Alignment.Center).padding(horizontal = inset))
    }
}

/** The desktop's magnifying glass, drawn so it needs no asset. */
@Composable
private fun SearchGlyph() {
    Canvas(Modifier.size(16.dp)) {
        val unit = size.width / 16f
        val middle = Offset(6.5f * unit, 6.5f * unit)
        drawCircle(Muted, radius = 5f * unit, center = middle, style = Stroke(width = 1.4f * unit))
        drawLine(Muted, middle + Offset(3.6f * unit, 3.6f * unit), middle + Offset(7f * unit, 7f * unit), strokeWidth = 1.6f * unit)
    }
}

/**
 * A search box that takes its text where it stands. OK opens the keyboard, and `onDone` follows
 * however the viewer finishes, because a remote's Back is as likely as the keyboard's Done.
 */
@Composable
internal fun SearchField(
    hint: String,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onDone: () -> Unit = {},
    /** Right at the text's end went on to the ×, so whatever `onDone` starts should leave focus there. */
    onToClear: () -> Unit = {},
    /** Raised by another control, as the search page's keyboard button, to start typing. */
    editRequest: Int = 0,
) {
    var editing by remember { mutableStateOf(false) }
    LaunchedEffect(editRequest) { if (editRequest > 0) editing = true }
    var returnFocus by remember { mutableStateOf(false) }
    // Where focus goes once typing ends: the × rather than the box, after Right at the text's end.
    var toClear by remember { mutableStateOf(false) }
    val touch = LocalForm.current.touch
    val fieldFocus = remember { FocusRequester() }
    val pillFocus = remember { FocusRequester() }
    val clearFocus = remember { FocusRequester() }
    val shape = RoundedCornerShape(18.dp)

    if (editing) {
        val finish = { keepFocus: Boolean ->
            if (editing) {
                editing = false
                returnFocus = keepFocus
                onDone()
            }
        }
        var held by remember { mutableStateOf(false) }
        // Kept with the cursor, so Right can tell when it is at the end of the text.
        var field by remember { mutableStateOf(TextFieldValue(value, TextRange(value.length))) }
        if (field.text != value) field = TextFieldValue(value, TextRange(value.length))
        BackHandler { finish(true) }
        LaunchedEffect(Unit) { fieldFocus.tryFocus() }
        BasicTextField(
            value = field,
            onValueChange = {
                field = it
                if (it.text != value) onChange(it.text)
            },
            singleLine = true,
            textStyle = FieldText.copy(fontSize = 15.sp),
            cursorBrush = SolidColor(Color.White),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { finish(true) }),
            decorationBox = { inner ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxSize()) {
                    SearchGlyph()
                    Box(Modifier.weight(1f)) { inner() }
                    // A tap empties it while typing on a touch screen (#82).
                    if (value.isNotEmpty()) {
                        ClearGlyph(Modifier.semantics { contentDescription = tr("Clear") }.clickable { onChange("") })
                    }
                }
            },
            modifier = modifier
                .height(36.dp)
                .focusRequester(fieldFocus)
                // On a remote, Right at the end of the text goes on to the × (#93), which typing
                // cannot otherwise reach. Anywhere else in the text it still moves the cursor.
                .onPreviewKeyEvent { event ->
                    val atEnd = field.selection.collapsed && field.selection.end == field.text.length
                    if (!touch && event.key == Key.DirectionRight && atEnd && value.isNotEmpty()) {
                        if (event.type == KeyEventType.KeyDown) {
                            toClear = true
                            onToClear()
                            finish(true)
                        }
                        true
                    } else {
                        false
                    }
                }
                .onFocusChanged {
                    // Up or Down from the keyboard moves on, which finishes too.
                    if (held && !it.isFocused) finish(false)
                    held = it.isFocused
                }
                .background(FieldFill, shape)
                .border(2.dp, FocusRing, shape)
                .padding(horizontal = 14.dp),
        )
    } else {
        LaunchedEffect(returnFocus) {
            if (returnFocus) {
                if (toClear && value.isNotEmpty()) clearFocus.tryFocus() else pillFocus.tryFocus()
                toClear = false
                returnFocus = false
            }
        }
        // With text in it, a round × at its right end empties it (#82): Right from the box on a
        // remote, or a tap. It sits inside the box's own width, so nothing around it moves. Being
        // inside the box, Right would never find it by position, so the box names it (#93).
        Box(modifier.height(36.dp)) {
            FocusCard(
                onClick = { if (enabled) editing = true },
                modifier = Modifier.fillMaxSize().focusRequester(pillFocus).focusProperties {
                    if (value.isNotEmpty()) right = clearFocus
                },
                shape = shape,
                container = FieldFill,
                focusScale = 1.01f,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier.align(Alignment.CenterStart).padding(start = 14.dp, end = if (value.isEmpty()) 14.dp else 40.dp),
                ) {
                    SearchGlyph()
                    Text(value.ifEmpty { hint }, color = if (value.isEmpty()) Muted else TextColor, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (value.isNotEmpty()) {
                FocusCard(
                    onClick = {
                        onChange("")
                        onDone()
                        pillFocus.tryFocus()
                    },
                    modifier = Modifier.align(Alignment.CenterEnd).padding(end = 6.dp).size(26.dp)
                        .focusRequester(clearFocus)
                        .focusProperties { left = pillFocus }
                        .semantics { contentDescription = tr("Clear") },
                    shape = RoundedCornerShape(13.dp),
                    container = FieldFill,
                ) {
                    ClearGlyph(Modifier.align(Alignment.Center))
                }
            }
        }
    }
}

/** A round × that empties a search box, drawn as the desktop's is. */
@Composable
private fun ClearGlyph(modifier: Modifier = Modifier) {
    Canvas(modifier.size(18.dp)) {
        val unit = size.width / 18f
        drawCircle(Muted, radius = 9f * unit)
        val arm = 3.6f * unit
        drawLine(FieldFill, center + Offset(-arm, -arm), center + Offset(arm, arm), strokeWidth = 1.8f * unit)
        drawLine(FieldFill, center + Offset(-arm, arm), center + Offset(arm, -arm), strokeWidth = 1.8f * unit)
    }
}

@Composable
internal fun RoundIcon(asset: String? = null, glyph: String? = null, modifier: Modifier = Modifier, onClick: () -> Unit) {
    FocusCard(onClick = onClick, modifier = modifier.size(36.dp), shape = RoundedCornerShape(18.dp)) {
        if (asset != null) AssetIcon(asset, 18.dp, Color.White, Modifier.align(Alignment.Center))
        if (glyph == "⚙") {
            GearIcon(18.dp, Modifier.align(Alignment.Center))
        } else if (glyph != null) {
            Text(glyph, color = Color.White, fontSize = 16.sp, modifier = Modifier.align(Alignment.Center))
        }
    }
}

/**
 * The settings gear, drawn: Samsung's Android 7 font drew "⚙" as a green emoji.
 */
@Composable
internal fun GearIcon(size: Dp, modifier: Modifier = Modifier, color: Color = Color.White) {
    Canvas(modifier.size(size)) {
        val side = this.size.minDimension
        repeat(8) { tooth ->
            val angle = tooth * PI.toFloat() / 4f
            val direction = Offset(cos(angle), sin(angle))
            drawLine(color, center + direction * (side * 0.30f), center + direction * (side * 0.47f), strokeWidth = side * 0.15f)
        }
        drawCircle(color, radius = side * 0.27f, style = Stroke(width = side * 0.12f))
        drawCircle(color, radius = side * 0.08f)
    }
}

/**
 * A phone's menu at the right of its top bar (#50): three lines that open Profile Menu (while a
 * profile is open), Playlists, and Settings, in place of a button each, leaving room for more.
 */
@Composable
internal fun PhoneMenu(onPlaylists: () -> Unit, onSettings: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val badge = LocalProfileBadge.current
    val below = with(androidx.compose.ui.platform.LocalDensity.current) { 44.dp.roundToPx() }
    Box {
        FocusCard(onClick = { open = true }, modifier = Modifier.size(40.dp).semantics { contentDescription = tr("Menu") }, shape = RoundedCornerShape(20.dp)) {
            Canvas(Modifier.size(18.dp).align(Alignment.Center)) {
                val stroke = size.height / 9f
                for (row in 0..2) {
                    val y = stroke / 2 + row * (size.height - stroke) / 2
                    drawLine(Color.White, Offset(0f, y), Offset(size.width, y), strokeWidth = stroke, cap = androidx.compose.ui.graphics.StrokeCap.Round)
                }
            }
        }
        if (open) {
            androidx.compose.ui.window.Popup(
                alignment = Alignment.TopEnd,
                offset = androidx.compose.ui.unit.IntOffset(0, below),
                onDismissRequest = { open = false },
                properties = androidx.compose.ui.window.PopupProperties(focusable = true),
            ) {
                Column(
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                    modifier = Modifier.width(220.dp).background(SurfaceRaised, RoundedCornerShape(12.dp)).border(1.dp, CardEdge, RoundedCornerShape(12.dp)).padding(6.dp),
                ) {
                    val pick = { then: () -> Unit -> open = false; then() }
                    // Not for a phone signed in as its profile, which has no other (#101).
                    val profileMenu = badge?.onClick
                    if (badge != null && profileMenu != null) {
                        PhoneMenuRow("Profile Menu", { pick(profileMenu) }) {
                            Box(Modifier.size(26.dp).clip(CircleShape).background(HomeCard)) { ProfilePicture(badge.profile, 13.sp) }
                        }
                    }
                    PhoneMenuRow("Playlists", { pick(onPlaylists) }) { AssetIcon("Playlist", 20.dp, Color.White) }
                    PhoneMenuRow("Settings", { pick(onSettings) }) { GearIcon(18.dp) }
                }
            }
        }
    }
}

@Composable
private fun PhoneMenuRow(label: String, onClick: () -> Unit, icon: @Composable () -> Unit) {
    FocusCard(onClick = onClick, modifier = Modifier.fillMaxWidth().height(48.dp), shape = RoundedCornerShape(8.dp), container = SurfaceRaised, edge = SurfaceRaised) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            modifier = Modifier.fillMaxSize().padding(horizontal = 12.dp),
        ) {
            Box(Modifier.size(26.dp), contentAlignment = Alignment.Center) { icon() }
            Text(label, color = TextColor, fontSize = 16.sp, maxLines = 1)
        }
    }
}

/** The Sync Hub's profile open now, which every top bar shows at its far right. */
internal class ProfileBadge(val profile: ProfileInfo, val onClick: (() -> Unit)?)

/** Null while the hub has profiles off, or this device is not on a hub. */
internal val LocalProfileBadge = compositionLocalOf<ProfileBadge?> { null }

/** A profile's picture from the Sync Hub, filling its circle, or its initial when it has none. */
@Composable
internal fun BoxScope.ProfilePicture(profile: ProfileInfo, initialSize: TextUnit) {
    val picture = remember(profile.picture) {
        profile.picture?.let { bytes -> BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap() }
    }
    if (picture != null) {
        Image(picture, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize().clip(CircleShape))
    } else {
        Text(
            profile.name.trim().take(1).uppercase(),
            color = Color.White,
            fontSize = initialSize,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.align(Alignment.Center),
        )
    }
}

/** The open profile's circle. Pressing it brings up the profile list. */
@Composable
internal fun ProfileButton(badge: ProfileBadge, modifier: Modifier = Modifier) {
    val onClick = badge.onClick
    if (onClick == null) {
        // Signed in as this profile (#101): who it is, with nothing to press.
        Box(modifier.size(40.dp).clip(CircleShape).background(SurfaceRaised).semantics { contentDescription = tf("Profile: {name}", "name" to badge.profile.name) }) {
            ProfilePicture(badge.profile, 18.sp)
        }
        return
    }
    FocusCard(
        onClick = onClick,
        modifier = modifier.size(40.dp).semantics { contentDescription = tf("Profile: {name}", "name" to badge.profile.name) },
        shape = CircleShape,
        container = SurfaceRaised,
        focused = Teal,
    ) {
        ProfilePicture(badge.profile, 18.sp)
    }
}

/** The bar across the top of every screen except Home, with the logo mark at its left and the profile at its right. */
@Composable
internal fun TopBar(title: String? = null, content: @Composable RowScope.() -> Unit = {}) {
    val phone = isPhone()
    val back = LocalBack.current.takeIf { isTouch() }
    Column {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (phone) 8.dp else 12.dp),
            modifier = Modifier.fillMaxWidth().height(if (phone) 56.dp else 68.dp).padding(horizontal = if (phone) 8.dp else 32.dp),
        ) {
            // A touch screen's way back, where a TV has its remote's Back.
            if (back != null) BackArrow(onClick = back)
            // The mark's frame fits its drawing (#72), so it is 1.27 times as wide as tall.
            if (!phone || back == null) {
                val tall = if (phone) 24.dp else 32.dp
                AssetIcon("OpenIPTV_icon", tall, width = tall * 1.27f)
            }
            if (title != null) {
                Text(
                    if (phone) tr(title) else "|  " + tr(title),
                    color = TextColor,
                    fontSize = if (phone) 17.sp else 18.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    // On a phone the title takes the room, so the profile sits at the far right.
                    modifier = if (phone) Modifier.weight(1f) else Modifier,
                )
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                modifier = if (phone && title != null) Modifier else Modifier.weight(1f),
            ) {
                content()
            }
            LocalProfileBadge.current?.let { ProfileButton(it) }
        }
        Spacer(Modifier.fillMaxWidth().height(1.dp).background(CardEdge))
    }
}

/**
 * A row, or on a phone a column. `share` is what each widening child takes: its part of the
 * row, or the column's whole width.
 */
@Composable
internal fun AcrossOrDown(content: @Composable (share: Modifier) -> Unit) {
    if (isPhone()) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) { content(Modifier.fillMaxWidth()) }
    } else {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) { content(Modifier.weight(1f)) }
    }
}

/** A touch screen's back arrow, drawn so it needs no asset. */
@Composable
internal fun BackArrow(modifier: Modifier = Modifier, onClick: () -> Unit) {
    FocusCard(
        onClick = onClick,
        modifier = modifier.size(40.dp).semantics { contentDescription = tr("Back") },
        shape = CircleShape,
        container = Color.Transparent,
        edge = Color.Transparent,
    ) {
        Canvas(Modifier.size(20.dp).align(Alignment.Center)) {
            val unit = size.width / 20f
            val stroke = 2.2f * unit
            drawLine(Color.White, Offset(3f * unit, 10f * unit), Offset(17f * unit, 10f * unit), strokeWidth = stroke)
            drawLine(Color.White, Offset(3f * unit, 10f * unit), Offset(9.5f * unit, 3.5f * unit), strokeWidth = stroke)
            drawLine(Color.White, Offset(3f * unit, 10f * unit), Offset(9.5f * unit, 16.5f * unit), strokeWidth = stroke)
        }
    }
}

/** What the Sync Hub decides: its notes, and the settings it manages, in this yellow (#35). */
internal val HubYellow = Color(0xFFF5C518)

@Composable
internal fun Heading(text: String, modifier: Modifier = Modifier, color: Color = TextColor) {
    Text(text, color = color, fontSize = 18.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = modifier)
}

@Composable
internal fun Note(text: String, color: Color = Muted, modifier: Modifier = Modifier, maxLines: Int = 3) {
    Text(text, color = color, fontSize = 14.sp, maxLines = maxLines, overflow = TextOverflow.Ellipsis, modifier = modifier)
}

/** A padlock drawn from text, so it needs no asset. */
@Composable
internal fun LockMark(modifier: Modifier = Modifier) {
    Padlock(16.dp, Muted, modifier)
}

/** The same mark on a poster, where it needs a dark circle to show up. */
@Composable
internal fun PosterLockMark(modifier: Modifier = Modifier) {
    Box(modifier.size(24.dp).background(Color.Black.copy(alpha = 0.75f), CircleShape), contentAlignment = Alignment.Center) {
        Padlock(16.dp, Color.White)
    }
}

/** Drawn with shapes in the desktop's proportions, so it does not depend on the device's fonts. */
@Composable
internal fun Padlock(size: Dp, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier.size(size)) {
        val side = this.size.minDimension
        val bodyWidth = side * 0.72f
        val bodyHeight = side * 0.54f
        val bodyTop = center.y + side * 0.18f - bodyHeight / 2
        val radius = side * 0.22f
        drawArc(
            color = color,
            startAngle = 180f,
            sweepAngle = 180f,
            useCenter = false,
            topLeft = Offset(center.x - radius, bodyTop - radius),
            size = Size(radius * 2, radius * 2),
            style = Stroke(width = maxOf(side * 0.11f, 1.2.dp.toPx())),
        )
        drawRoundRect(
            color = color,
            topLeft = Offset(center.x - bodyWidth / 2, bodyTop),
            size = Size(bodyWidth, bodyHeight),
            cornerRadius = CornerRadius(2.dp.toPx()),
        )
    }
}

/** The desktop's square icon button, teal when on. With no asset, it is the padlock. */
@Composable
internal fun MarkButton(
    label: String,
    selected: Boolean = false,
    modifier: Modifier = Modifier,
    asset: String? = null,
    size: Dp = 40.dp,
    onClick: () -> Unit,
) {
    val fill = if (selected) Teal else MarkFill
    FocusCard(
        onClick = onClick,
        // The icon replaces the word, so a screen reader still needs it.
        modifier = modifier.size(size).semantics { contentDescription = label },
        shape = RoundedCornerShape(8.dp),
        container = fill,
        focused = if (selected) TealFocused else fill,
        edge = fill,
    ) {
        if (asset != null) {
            AssetIcon(asset, size * 0.55f, Color.White, Modifier.align(Alignment.Center))
        } else {
            Padlock(size * 0.6f, Color.White, Modifier.align(Alignment.Center))
        }
    }
}

@Composable
internal fun SelectedEdgeBox(selected: Boolean, shape: Shape, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(if (selected) modifier.border(1.dp, SelectedEdge, shape) else modifier) { content() }
}

internal val FieldText = TextStyle(color = Color.White, fontSize = 16.sp)

/** The red LIVE pill, as on the desktop (#38): on Live TV's preview, at its bottom left. */
@Composable
fun LivePill(modifier: Modifier = Modifier) {
    Text(
        "●  LIVE",
        color = Color.White,
        fontSize = 12.sp,
        fontWeight = FontWeight.Bold,
        letterSpacing = 0.7.sp,
        maxLines = 1,
        modifier = modifier
            .background(Color(0xFFE10600), RoundedCornerShape(50))
            .padding(start = 9.dp, end = 11.dp, top = 3.dp, bottom = 3.dp),
    )
}

/** On a movie or episode stopped part way through, with more than a tenth left (#42). */
@Composable
fun ContinueLabel(modifier: Modifier = Modifier) {
    Text(
        "Continue Watching",
        color = Color.Black,
        fontSize = 10.sp,
        fontWeight = FontWeight.Bold,
        maxLines = 1,
        modifier = modifier
            .background(Color(0xFFF5C518), RoundedCornerShape(4.dp))
            .padding(horizontal = 5.dp, vertical = 2.dp),
    )
}
