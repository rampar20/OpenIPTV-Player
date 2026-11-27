package org.openiptv.player

import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.isSpecified
import androidx.compose.ui.unit.sp
import androidx.tv.material3.LocalTextStyle
import uniffi.openiptv_mobile.PlaylistStore
import uniffi.openiptv_mobile.labelFitting
import uniffi.openiptv_mobile.translations

/**
 * The app's words in the language chosen, from core's catalogs (`i18n` in openiptv-core). Text is
 * written in English, and the English is the key. `words` is Compose state, so every screen draws
 * again when the language changes.
 */
object Tr {
    private var language = ""
    var words by mutableStateOf<Map<String, String>>(emptyMap())
        private set
    private val fitting by lazy { labelFitting() }
    val longest get() = fitting.longest.toInt()
    val smallest get() = fitting.smallest
    val slack get() = fitting.slack

    /** Takes the language the settings choose, as at launch, after a sync, and after Language. */
    fun follow(store: PlaylistStore) {
        val chosen = store.preferences().language
        if (chosen == language) return
        language = chosen
        words = translations(chosen)
    }
}

/** `english` in the language shown, or as it is when there is no translation. */
fun tr(english: String): String = Tr.words[english] ?: english

/** A sentence with `{name}` marks, translated, then filled: `tf("Playing {title}", "title" to name)`. */
fun tf(template: String, vararg values: Pair<String, Any?>): String {
    var out = tr(template)
    for ((name, value) in values) out = out.replace("{$name}", value?.toString().orEmpty())
    return out
}

/**
 * TV Material's `Text`, translated. A short label whose translation is wider than the English
 * keeps the English width with a smaller font, so no button or card changes size.
 */
@Composable
fun Text(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    fontSize: TextUnit = TextUnit.Unspecified,
    fontStyle: FontStyle? = null,
    fontWeight: FontWeight? = null,
    fontFamily: FontFamily? = null,
    letterSpacing: TextUnit = TextUnit.Unspecified,
    textDecoration: TextDecoration? = null,
    textAlign: TextAlign? = null,
    lineHeight: TextUnit = TextUnit.Unspecified,
    overflow: TextOverflow = TextOverflow.Clip,
    softWrap: Boolean = true,
    maxLines: Int = Int.MAX_VALUE,
    minLines: Int = 1,
    onTextLayout: (TextLayoutResult) -> Unit = {},
    style: TextStyle = LocalTextStyle.current,
) {
    val shown = tr(text)
    val size = fittedSize(text, shown, fontSize, fontWeight, fontFamily, letterSpacing, style)
    androidx.tv.material3.Text(
        text = shown, modifier = modifier, color = color, fontSize = size, fontStyle = fontStyle, fontWeight = fontWeight,
        fontFamily = fontFamily, letterSpacing = letterSpacing, textDecoration = textDecoration, textAlign = textAlign,
        lineHeight = lineHeight, overflow = overflow, softWrap = softWrap, maxLines = maxLines, minLines = minLines,
        onTextLayout = onTextLayout, style = style,
    )
}

/** TV Material's `Text` for styled text, which is already in the language shown. */
@Composable
fun Text(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    fontSize: TextUnit = TextUnit.Unspecified,
    fontStyle: FontStyle? = null,
    fontWeight: FontWeight? = null,
    fontFamily: FontFamily? = null,
    letterSpacing: TextUnit = TextUnit.Unspecified,
    textDecoration: TextDecoration? = null,
    textAlign: TextAlign? = null,
    lineHeight: TextUnit = TextUnit.Unspecified,
    overflow: TextOverflow = TextOverflow.Clip,
    softWrap: Boolean = true,
    maxLines: Int = Int.MAX_VALUE,
    minLines: Int = 1,
    inlineContent: Map<String, InlineTextContent> = mapOf(),
    onTextLayout: (TextLayoutResult) -> Unit = {},
    style: TextStyle = LocalTextStyle.current,
) = androidx.tv.material3.Text(
    text = text, modifier = modifier, color = color, fontSize = fontSize, fontStyle = fontStyle, fontWeight = fontWeight,
    fontFamily = fontFamily, letterSpacing = letterSpacing, textDecoration = textDecoration, textAlign = textAlign,
    lineHeight = lineHeight, overflow = overflow, softWrap = softWrap, maxLines = maxLines, minLines = minLines,
    inlineContent = inlineContent, onTextLayout = onTextLayout, style = style,
)

/** The size to draw a translated label at so it is no wider than its English. */
@Composable
private fun fittedSize(
    english: String,
    shown: String,
    fontSize: TextUnit,
    fontWeight: FontWeight?,
    fontFamily: FontFamily?,
    letterSpacing: TextUnit,
    style: TextStyle,
): TextUnit {
    if (shown == english || english.length > Tr.longest) return fontSize
    val base = when {
        fontSize.isSpecified -> fontSize
        style.fontSize.isSpecified -> style.fontSize
        else -> 14.sp
    }
    val measurer = rememberTextMeasurer()
    val measured = style.merge(TextStyle(fontSize = base, fontWeight = fontWeight, fontFamily = fontFamily, letterSpacing = letterSpacing))
    val scale = remember(english, shown, measured) {
        val englishWidth = measurer.measure(english, measured, softWrap = false, maxLines = 1).size.width
        val shownWidth = measurer.measure(shown, measured, softWrap = false, maxLines = 1).size.width
        val room = englishWidth * Tr.slack
        if (shownWidth > room && englishWidth > 0) maxOf(room / shownWidth, Tr.smallest) else 1f
    }
    return if (scale < 1f) base * scale else fontSize
}
