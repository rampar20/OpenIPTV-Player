package org.openiptv.player

import android.app.Activity
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.AudioPlaybackConfiguration
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.util.Log
import kotlin.concurrent.thread

/**
 * Leaving the app for good (#95), rather than leaving it in the background. A TV asks before
 * Back leaves Home, and starts again as new after it sleeps or another app plays something.
 */
internal object Leaving {
    private const val TAG = "OpenIPTV"

    /** What is open, so quitting can close all of it. */
    private val open = mutableListOf<Activity>()
    private var started = 0
    /** When the app last went to the background, by the system clock that counts sleep. */
    private var backgroundSince = 0L
    private var quitting = false

    /**
     * Playback seen this soon after the app went to the background may still be this app's own,
     * as the preview handing its stream on, so it is not taken as another app's.
     */
    private const val SETTLE_MS = 5_000L

    fun watch(app: Application) {
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, saved: Bundle?) { open += activity }
            override fun onActivityDestroyed(activity: Activity) { open -= activity }
            override fun onActivityStarted(activity: Activity) { started += 1 }
            override fun onActivityStopped(activity: Activity) {
                started -= 1
                if (started == 0) backgroundSince = SystemClock.elapsedRealtime()
            }
            override fun onActivityResumed(activity: Activity) {}
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) {}
        })
        // Phones and tablets keep Android's usual way: an app stays where it was left.
        if (app.form() != Form.Tv) return
        // Sleep: the TV starts OpenIPTV again from the start when it wakes.
        app.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                Log.i(TAG, "The TV went to sleep, so the app closes and starts as new next time")
                quit(context)
            }
        }, IntentFilter(Intent.ACTION_SCREEN_OFF))
        // Another app playing while this one waits in the background. Nothing of this app plays
        // there: the preview and the player stop as their screens pause.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val audio = app.getSystemService(AudioManager::class.java) ?: return
            audio.registerAudioPlaybackCallback(object : AudioManager.AudioPlaybackCallback() {
                override fun onPlaybackConfigChanged(configs: MutableList<AudioPlaybackConfiguration>) {
                    if (started > 0 || SystemClock.elapsedRealtime() - backgroundSince < SETTLE_MS) return
                    if (configs.any { it.audioAttributes.usage == AudioAttributes.USAGE_MEDIA }) {
                        Log.i(TAG, "Another app is playing, so this one closes and starts as new next time")
                        quit(app)
                    }
                }
            }, Handler(Looper.getMainLooper()))
        }
    }

    /**
     * Closes every screen, stops what plays, lets the Sync Hub have the connection back, and
     * ends the process, so the next launch starts as new.
     */
    fun quit(context: Context) {
        if (quitting) return
        quitting = true
        val app = context.openIptvApp()
        app.liveStream.stop()
        open.toList().forEach { it.finishAndRemoveTask() }
        // Telling the hub can take a moment on the network. The process ends either way.
        val release = thread(name = "openiptv-quit") { runCatching { app.store.endStream() } }
        Handler(Looper.getMainLooper()).postDelayed({
            release.join(QUIT_WAIT_MS)
            Process.killProcess(Process.myPid())
        }, SCREENS_CLOSE_MS)
    }

    /** Long enough for the screens to close and the player to let go of its stream. */
    private const val SCREENS_CLOSE_MS = 400L
    private const val QUIT_WAIT_MS = 1_500L
}

/**
 * "Are you still watching?" (#95): live TV left playing with nothing pressed for this long asks,
 * and closes the app unless Yes is chosen within a minute, so a channel does not play to an
 * empty room for days and hold the account's connection. The wait is two and a half hours, or
 * what the Sync Hub's Device Settings choose (#115).
 */
internal object StillWatching {
    /** When the viewer last pressed or touched anything. */
    @Volatile
    private var lastInput = SystemClock.elapsedRealtime()

    const val ANSWER_SECONDS = 60

    fun touched() {
        lastInput = SystemClock.elapsedRealtime()
    }

    /** Whether live TV has played on with nothing pressed for the wait. */
    fun due(context: Context): Boolean = SystemClock.elapsedRealtime() - lastInput >= quietMs(context)

    /**
     * The hub's wait, else the app's own (core's `still_watching_wait`). A debug build can shorten
     * it for testing: `adb shell setprop debug.openiptv.still_ms 60000`.
     */
    private fun quietMs(context: Context): Long {
        val wait = context.openIptvApp().store.stillWatchingMinutes().toLong() * 60 * 1000
        if (context.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE == 0) return wait
        val set = runCatching {
            Class.forName("android.os.SystemProperties").getMethod("get", String::class.java).invoke(null, "debug.openiptv.still_ms") as String
        }.getOrNull()
        return set?.toLongOrNull()?.takeIf { it > 0 } ?: wait
    }
}
