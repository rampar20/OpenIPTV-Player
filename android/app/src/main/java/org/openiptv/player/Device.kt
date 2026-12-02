package org.openiptv.player

import android.app.UiModeManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf

/**
 * What the app runs on. A TV is driven by its remote. Phones and tablets are touched: a tablet
 * keeps the TV's layout, which its screen has room for, and a phone has its own, upright.
 */
internal enum class Form { Tv, Tablet, Phone }

internal val LocalForm = staticCompositionLocalOf { Form.Tv }

internal fun Context.form(): Form {
    val ui = getSystemService(UiModeManager::class.java)
    if (ui?.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION || packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK)) {
        return Form.Tv
    }
    return if (resources.configuration.smallestScreenWidthDp >= TABLET_WIDTH_DP) Form.Tablet else Form.Phone
}

/**
 * What the viewer calls this device, as its settings show it (#100): "Living Room TV" rather
 * than "SHIELD Android TV". The Sync Hub lists it by this. Its model's name when it has none.
 */
internal fun Context.deviceName(): String {
    val named = listOf(
        // Settings.Global.DEVICE_NAME, by its value, since the constant needs Android 7.1.
        { android.provider.Settings.Global.getString(contentResolver, "device_name") },
        // Where older TVs and phones keep the name they show other devices.
        { android.provider.Settings.Secure.getString(contentResolver, "bluetooth_name") },
    ).firstNotNullOfOrNull { read -> runCatching(read).getOrNull()?.trim()?.takeIf { it.isNotEmpty() } }
    return named ?: android.os.Build.MODEL.ifBlank { "Android TV" }
}

/** Android's own line between phones and tablets. */
private const val TABLET_WIDTH_DP = 600

internal val Form.touch: Boolean get() = this != Form.Tv

/** A phone or tablet, where a tap does what a remote's OK and arrows do on a TV. */
@Composable
internal fun isTouch(): Boolean = LocalForm.current.touch

/** What the app calls the device it runs on, as in "this TV keeps its own settings". */
@Composable
internal fun deviceNoun(): String = when (LocalForm.current) {
    // Translated alone, to sit in sentences such as "this {deviceNoun}".
    Form.Tv -> tr("TV")
    Form.Tablet -> tr("tablet")
    Form.Phone -> tr("phone")
}

/** A phone, which has its own upright layouts. */
@Composable
internal fun isPhone(): Boolean = LocalForm.current == Form.Phone

/**
 * The screen's way back, for the arrow at the left of a touch device's top bar. Null on Home.
 * A TV's remote has Back, so its bars show no arrow.
 */
internal val LocalBack = compositionLocalOf<(() -> Unit)?> { null }
