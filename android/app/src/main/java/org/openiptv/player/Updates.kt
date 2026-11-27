package org.openiptv.player

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.util.Log
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.openiptv_mobile.AppUpdateOffer
import java.io.File
import java.net.HttpURLConnection
import java.net.URL

/**
 * A newer build from the Sync Hub, found at a sync check. Home's footer and Settings say so,
 * and Settings' Update page installs it. Android installs it only when it is signed with this
 * app's key, so the download from the hub over plain HTTP cannot be another app.
 */
internal object Updates {
    var offer by mutableStateOf<AppUpdateOffer?>(null)

    /** Downloads the offered build into the cache, reporting each whole percent. */
    suspend fun download(context: Context, offer: AppUpdateOffer, onProgress: (Int) -> Unit): File = withContext(Dispatchers.IO) {
        val dir = File(context.cacheDir, "updates").apply { mkdirs() }
        dir.listFiles()?.forEach { it.delete() }
        val file = File(dir, "OpenIPTV-${offer.version}.apk")
        val connection = URL(offer.url).openConnection() as HttpURLConnection
        connection.setRequestProperty("x-openiptv-device", offer.deviceId)
        connection.connectTimeout = 10_000
        connection.readTimeout = 30_000
        try {
            if (connection.responseCode != 200) throw IllegalStateException(tf("The Sync Hub answered {responseCode}.", "responseCode" to connection.responseCode))
            val total = connection.contentLengthLong.takeIf { it > 0 } ?: offer.size.toLong()
            connection.inputStream.use { input ->
                file.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    var done = 0L
                    var shown = -1
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        output.write(buffer, 0, read)
                        done += read
                        val percent = if (total > 0) (done * 100 / total).toInt() else 0
                        if (percent != shown) {
                            shown = percent
                            withContext(Dispatchers.Main) { onProgress(percent) }
                        }
                    }
                }
            }
        } finally {
            connection.disconnect()
        }
        file
    }

    /** Hands the APK to Android's installer, which asks the viewer to confirm. */
    fun install(context: Context, apk: File) {
        val installer = context.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            session.openWrite("openiptv.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            val status = Intent(context, UpdateReceiver::class.java)
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
            session.commit(PendingIntent.getBroadcast(context, id, status, flags).intentSender)
        }
    }
}

/** What Android's installer says. Its confirmation is an activity it asks this app to open. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
                context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            PackageInstaller.STATUS_SUCCESS -> Unit
            else -> {
                val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
                Log.w("OpenIPTV", "Update not installed: $status $message")
                val text = if (status == PackageInstaller.STATUS_FAILURE_ABORTED) "The update was cancelled." else "The update could not be installed."
                Toast.makeText(context, text, Toast.LENGTH_LONG).show()
            }
        }
    }
}
