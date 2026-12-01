package org.openiptv.player

import android.app.Application
import androidx.compose.runtime.mutableStateMapOf
import android.graphics.Typeface
import com.caverock.androidsvg.SVG
import com.caverock.androidsvg.SVGExternalFileResolver
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.disk.DiskCache
import coil.memory.MemoryCache
import java.io.File
import kotlinx.coroutines.MainScope
import uniffi.openiptv_mobile.ArtworkInfo
import uniffi.openiptv_mobile.Item
import uniffi.openiptv_mobile.PlaylistStore

/** What the player reports back on when it stops. None for an archive programme. */
internal class PlaySession(
    val item: Item,
    val watchId: String,
    val parentId: String,
    val url: String,
    val startSeconds: Double,
    /** Shown at the top left with the player's controls: the title, or series and episode. */
    val label: String = item.title,
    /** For a live channel, the list it was opened from, which channel up and down step through. */
    val channels: List<Item> = emptyList(),
)

class OpenIptvApp : Application(), ImageLoaderFactory {
    /** The channel the full-screen player last changed to, for the preview to show on Back. */
    internal var switchedTo: Item? = null

    internal val store: PlaylistStore by lazy {
        PlaylistStore(File(filesDir, "settings.json").path, cacheDir.path, KeystoreVault(this))
    }

    /** What TMDB has found so far, by title. Empty when the viewer has entered no key. */
    internal val artwork = mutableStateMapOf<String, ArtworkInfo>()

    /** Lets the account's connection go once the shared live stream stops. */
    internal val liveStream = LiveStream { store.endStream() }

    /** For work that outlives a screen, as asking the Sync Hub before the player opens. */
    internal val scope = MainScope()

    /** Set just before the player opens. An Intent cannot carry a store record. */
    internal var pendingPlay: PlaySession? = null

    override fun onCreate() {
        super.onCreate()
        Tr.follow(store)
        Connections.watchTaken(this)
        // Quitting, sleep, and another app playing close the app for good on a TV (#95).
        Leaving.watch(this)
        // OpenIPTV_logo.svg names Franklin Gothic, which Android does not have. Its usual
        // fallback is a serif too wide for the logo, so give it the closest system font.
        SVG.registerExternalFileResolver(object : SVGExternalFileResolver() {
            override fun resolveFont(fontFamily: String?, fontWeight: Int, fontStyle: String?): Typeface =
                Typeface.create("sans-serif-condensed", Typeface.BOLD)
        })
    }

    // Posters are the largest thing these low-memory devices hold, so the limits are tight.
    // On disk, 1% of the device's storage, between 30 and 100 MB: about 45 MB on an 8 GB box.
    override fun newImageLoader(): ImageLoader = ImageLoader.Builder(this)
        .memoryCache { MemoryCache.Builder(this).maxSizePercent(0.15).build() }
        .diskCache {
            DiskCache.Builder()
                .directory(File(cacheDir, "posters"))
                .maxSizePercent(0.01)
                .minimumMaxSizeBytes(30L * 1024 * 1024)
                .maximumMaxSizeBytes(100L * 1024 * 1024)
                .build()
        }
        .respectCacheHeaders(false)
        .crossfade(false)
        .build()
}
