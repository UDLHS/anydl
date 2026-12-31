package io.github.udlhs.anydl

import android.app.ActivityManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread
import org.json.JSONArray

/**
 * Keeps anydl itself new, from its releases on GitHub. Android checks that a
 * new version has the same signature. Once the user has allowed anydl to install
 * its updates, they install while it isn't on screen, from Android 12 on.
 */
object AppUpdate {
    /** [version] of a release, the address of its APK, its size and SHA-256. */
    data class Release(val version: String, val link: String, val size: Long, val sha256: String)

    /** Newer than this anydl. */
    var found by mutableStateOf<Release?>(null)
        private set
    /** Downloaded, and only has to be installed. */
    var ready by mutableStateOf(false)
        private set
    /** Percent of the download, or -1. */
    var percent by mutableIntStateOf(-1)
        private set
    var checking by mutableStateOf(false)
        private set

    /** The user pressed the button: install as soon as it can, also on screen. */
    var wanted by mutableStateOf(false)
        private set
    var installing by mutableStateOf(false)
        private set

    /** Sent to the phone's settings to allow updates. */
    private var asked = false
    private lateinit var app: Context
    private lateinit var folder: File
    private val main = Handler(Looper.getMainLooper())
    private val file get() = File(folder, "anydl.apk")
    val version by lazy { app.packageManager.getPackageInfo(app.packageName, 0).versionName.orEmpty() }

    fun start(context: Context) {
        app = context
        folder = File(context.filesDir, "update")
        // What is left there is older than this version, or broken off.
        thread { folder.deleteRecursively() }
    }

    /** anydl came on screen. */
    fun shown(context: Context) {
        context.getSystemService(NotificationManager::class.java).cancel(UpdatedReceiver.CHANNEL, 0)
        if (asked && app.packageManager.canRequestPackageInstalls()) update(context) else daily()
        asked = false
    }

    /** At most once a day, and silent. The file is big, so only on Wi-Fi. */
    private fun daily() {
        if (!Settings.selfUpdate) return
        val then = { _: Boolean -> if (found != null && Connection.wifi) get {} }
        // Android may have ended anydl since it was found, so look again for the rest.
        val known = Settings.newestSelf.let { it.isNotEmpty() && newer(it, version) }
        if (found != null) then(false) else if (known || System.currentTimeMillis() - Settings.checkedSelf !in 0..DAY) look(then)
    }

    /** The user asked. */
    fun now(context: Context) {
        if (found != null) return update(context)
        look { error ->
            Downloads.say(if (error) "Couldn't check. Look at your internet and try again" else if (found == null) "Already the newest" else "anydl ${found?.version} is there")
        }
    }

    /** The user wants the new version, whatever it takes. */
    fun update(context: Context) {
        if (!app.packageManager.canRequestPackageInstalls()) {
            asked = true
            Downloads.say("Allow anydl to install its updates, then come back")
            context.startActivity(Intent(ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${app.packageName}")))
            return
        }
        if (installing) return
        wanted = true
        if (ready) quietly() else get {}
    }

    /** The notes of the new version, in the browser. */
    fun news(context: Context) {
        val page = Uri.parse("https://github.com/UDLHS/anydl/releases/tag/$TAG${found?.version ?: return}")
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, page)) }
    }

    /** Can it install without the user? */
    val alone get() = Build.VERSION.SDK_INT >= 31 && Settings.selfUpdate && !Settings.asksToUpdate && app.packageManager.canRequestPackageInstalls()

    /** anydl left the screen or finished its downloads, so maybe nobody notices an update now. */
    fun quietly() {
        if (!ready) return
        if (wanted && !busy()) return install()
        if (!alone) return
        main.postDelayed({
            // Not under a video, music or another of its screens either.
            val now = ActivityManager.RunningAppProcessInfo().also(ActivityManager::getMyMemoryState)
            val unseen = now.importance > ActivityManager.RunningAppProcessInfo.IMPORTANCE_PERCEPTIBLE
            if (ready && unseen && !busy()) install()
        }, 3_000)
    }

    private fun busy() = runCatching { Engine.jobs().any { it.busy } }.getOrDefault(true)

    private fun look(then: (error: Boolean) -> Unit) {
        if (checking) return
        checking = true
        thread {
            val result = runCatching { newest(open(app.getString(R.string.releases)).inputStream.use { it.reader().readText() }, version) }
            main.post {
                checking = false
                result.onSuccess {
                    if (it != found) ready = false
                    found = it
                    Settings.checkedSelf = System.currentTimeMillis()
                    Settings.newestSelf = it?.version.orEmpty()
                }
                then(result.isFailure)
            }
        }
    }

    private fun get(then: (error: Boolean) -> Unit) {
        val release = found ?: return
        if (ready || percent >= 0) return
        percent = 0
        thread {
            val result = runCatching { download(release) }
            main.post {
                percent = -1
                ready = result.isSuccess
                if (wanted && result.isFailure) Downloads.say("Couldn't get the update. Try again")
                if (result.isFailure) wanted = false
                then(result.isFailure)
                quietly()
            }
        }
    }

    private fun download(release: Release) {
        folder.mkdirs()
        val hash = MessageDigest.getInstance("SHA-256")
        var size = 0L
        open(release.link).inputStream.use { from ->
            file.outputStream().use { to ->
                val buffer = ByteArray(128 shl 10)
                while (true) {
                    val n = from.read(buffer)
                    if (n < 0) break
                    size += n
                    check(size <= release.size) { "too long" }
                    hash.update(buffer, 0, n)
                    to.write(buffer, 0, n)
                    val now = (size * 100 / release.size).toInt()
                    if (now != percent) main.post { if (percent >= 0) percent = now }
                }
            }
        }
        val got = hash.digest().joinToString("") { "%02x".format(it) }
        check(got == release.sha256) { file.delete(); "not the published file" }
    }

    private fun open(link: String) = (URL(link).openConnection() as HttpURLConnection).apply {
        connectTimeout = 20_000
        readTimeout = 30_000
        setRequestProperty("User-Agent", "anydl")
    }

    /** Android ends anydl when it replaces it. */
    private fun install() {
        ready = false
        Settings.tellUpdated = wanted
        wanted = false
        installing = true
        thread {
            val result = runCatching {
                val installer = app.packageManager.packageInstaller
                val about = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                about.setAppPackageName(app.packageName)
                about.setSize(file.length())
                if (Build.VERSION.SDK_INT >= 31) about.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                val id = installer.createSession(about)
                installer.openSession(id).use { session ->
                    session.openWrite("anydl", 0, file.length()).use { to ->
                        file.inputStream().use { it.copyTo(to) }
                        session.fsync(to)
                    }
                    val answer = Intent(app, UpdateReceiver::class.java)
                    // Android adds its answer to this intent, so it must be mutable.
                    session.commit(PendingIntent.getBroadcast(app, id, answer, PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT).intentSender)
                }
            }
            main.post { if (result.isFailure) failed() }
        }
    }

    fun failed() {
        installing = false
        Settings.tellUpdated = false
        ready = file.exists()
        if (App.visible) Downloads.say("The update wasn't installed")
    }

    /** The newest phone release in GitHub's [answer] if it is newer than [mine]. */
    fun newest(answer: String, mine: String): Release? {
        val all = JSONArray(answer)
        return (0 until all.length()).map(all::getJSONObject)
            .filter { !it.getBoolean("draft") && !it.getBoolean("prerelease") && it.getString("tag_name").startsWith(TAG) }
            .mapNotNull { release ->
                val files = release.getJSONArray("assets")
                (0 until files.length()).map(files::getJSONObject).firstOrNull { it.getString("name").endsWith(".apk") }?.let {
                    val sum = it.optString("digest").removePrefix("sha256:")
                    Release(release.getString("tag_name").removePrefix(TAG), it.getString("browser_download_url"), it.getLong("size"), sum)
                }
            }
            .filter { it.sha256.length == 64 && newer(it.version, mine) }
            .reduceOrNull { a, b -> if (newer(b.version, a.version)) b else a }
    }

    private fun newer(a: String, b: String): Boolean {
        fun parts(v: String) = v.split('.').map { it.toIntOrNull() ?: -1 }
        val (x, y) = parts(a) to parts(b)
        for (i in 0 until maxOf(x.size, y.size)) {
            val (m, n) = (x.getOrNull(i) ?: 0) to (y.getOrNull(i) ?: 0)
            if (m != n) return m > n
        }
        return false
    }

    private const val TAG = "mobile-v"
    private const val DAY = 24 * 3600 * 1000L
}

/** Android ended anydl to replace it, and doesn't let it open itself again. */
class UpdatedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED || !Settings.tellUpdated) return
        Settings.tellUpdated = false
        val notes = context.getSystemService(NotificationManager::class.java)
        notes.createNotificationChannel(NotificationChannel(CHANNEL, "Updates of anydl", NotificationManager.IMPORTANCE_HIGH))
        val open = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        notes.notify(
            CHANNEL, 0,
            Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.note)
                .setContentTitle("anydl is updated")
                .setContentText("You now have ${AppUpdate.version}. Tap to open it")
                .setAutoCancel(true)
                .setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
                .build(),
        )
    }

    companion object {
        const val CHANNEL = "updated"
    }
}

/** Android's answer to an update. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                // This phone wants to ask every time, so don't try it unseen again.
                Settings.asksToUpdate = true
                @Suppress("DEPRECATION")
                val ask = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                if (ask != null && App.visible) context.startActivity(ask.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) else AppUpdate.failed()
            }
            PackageInstaller.STATUS_SUCCESS -> {}
            else -> AppUpdate.failed()
        }
    }
}
