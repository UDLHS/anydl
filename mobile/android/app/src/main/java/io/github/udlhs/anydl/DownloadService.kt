package io.github.udlhs.anydl

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.MediaScannerConnection
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.text.format.Formatter
import java.io.File
import kotlin.concurrent.thread

/** Keeps the app running while anything downloads, and joins finished videos. */
class DownloadService : Service() {
    private lateinit var notes: NotificationManager
    private lateinit var wake: PowerManager.WakeLock
    private lateinit var wifi: WifiManager.WifiLock
    private var worker: Thread? = null
    private var finder: Thread? = null
    @Volatile private var lastStart = 0
    @Volatile private var stopped = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notes = getSystemService(NotificationManager::class.java)
        notes.createNotificationChannel(NotificationChannel(RUNNING, "Downloading", NotificationManager.IMPORTANCE_LOW))
        notes.createNotificationChannel(NotificationChannel(ENDED, "Finished downloads", NotificationManager.IMPORTANCE_DEFAULT))
        wake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "anydl:downloads")
        @Suppress("DEPRECATION") // The newer mode only works while the screen is on.
        wifi = getSystemService(WifiManager::class.java).createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "anydl:downloads")
        wake.setReferenceCounted(false)
        wifi.setReferenceCounted(false)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStart = startId
        val note = progress(emptyList())
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTE, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTE, note)
        }
        if (App.engineError.isNotEmpty()) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == PAUSE_ALL) {
            Engine.jobs().filter { it.pausable || it.state == "waiting" }.forEach { Engine.ask("pause", "id" to it.id) }
        }
        if (worker == null) worker = thread(name = "downloads") { watch() }
        return START_STICKY
    }

    override fun onDestroy() {
        stopped = true
        rest()
        super.onDestroy()
    }

    private fun rest() {
        if (wake.isHeld) wake.release()
        if (wifi.isHeld) wifi.release()
    }

    private fun watch() {
        val since = System.currentTimeMillis() - 10_000
        val told = mutableSetOf<Long>()
        var before = emptySet<Long>()
        while (!stopped) {
            val start = lastStart
            val jobs = Engine.jobs()
            val busy = jobs.filter { it.busy }
            told -= busy.map { it.id }.toSet()
            for (job in jobs) {
                val ended = job.state == "done" && job.finished > since || job.state == "failed" && job.id in before
                if (ended && told.add(job.id)) end(job)
            }
            before = busy.map { it.id }.toSet()
            // The phone may sleep while everything waits for Wi-Fi.
            if (busy.any { it.running }) {
                if (!wake.isHeld) wake.acquire()
                if (!wifi.isHeld) wifi.acquire()
            } else {
                rest()
            }
            // Does nothing if a new download asked for the service meanwhile.
            if (busy.isEmpty() && stopSelfResult(start)) return AppUpdate.quietly()
            if (busy.isNotEmpty()) notes.notify(NOTE, progress(busy))
            // One stays ready, so the next starts at once. More would expire.
            if (finder?.isAlive != true && busy.count { it.state == "active" } <= Settings.atOnce) {
                busy.filter { it.queued }.minByOrNull { it.id }?.let { next ->
                    finder = thread(name = "finder") {
                        Downloads.finding = next.id
                        find(next)
                        Downloads.finding = null
                    }
                }
            }
            busy.firstOrNull { it.state == "merging" }?.let(::join)
            Thread.sleep(1000)
        }
    }

    private fun find(job: Job) {
        var why = ""
        // Sites sometimes refuse one of many questions, and the internet may come back.
        for (pause in listOf(0L, 5_000L, 20_000L)) {
            Thread.sleep(pause)
            if (stopped || Engine.jobs().none { it.id == job.id && it.queued }) return
            why = runCatching { Downloads.find(job) }.exceptionOrNull()?.let { it.message ?: "It couldn't be found." } ?: return
        }
        runCatching { Engine.ask("failed", "id" to job.id, "error" to why) }
    }

    private fun join(job: Job) {
        try {
            val file = Muxer.join(this, job.parts, File(job.out), job.name)
            Engine.ask("merged", "id" to job.id, "path" to file.path)
        } catch (e: Exception) {
            // The job may have been removed while it was being joined.
            runCatching { Engine.ask("failed", "id" to job.id, "error" to "Couldn't join the video and its sound: ${e.message}") }
        }
    }

    /** Tells the gallery, and the user if the list isn't on screen. */
    private fun end(job: Job) {
        val done = job.state == "done"
        if (done) {
            val file = File(job.path)
            val files = if (file.isDirectory) file.walkTopDown().filter { it.isFile }.take(500).map { it.path }.toList() else listOf(job.path)
            MediaScannerConnection.scanFile(this, files.toTypedArray(), null, null)
        }
        if (App.visible) {
            if (done) mainExecutor.execute { Downloads.say("Finished: ${job.name}") }
            return
        }
        if (!Settings.tellWhenDone) return
        val id = job.id.toInt()
        val note = Notification.Builder(this, ENDED)
            .setSmallIcon(R.drawable.note)
            .setContentTitle(job.name)
            .setContentText(if (done) "Downloaded" else job.error)
            .setAutoCancel(true)
            .setContentIntent(screen())
        if (done) {
            Files.tapping(this, job)?.let { note.setContentIntent(activity(id, it)).addAction(action("Open", activity(id, it))) }
            Files.sharing(this, job)?.let { note.addAction(action("Share", activity(id + 1, it))) }
        }
        notes.notify("ended", id, note.build())
    }

    private fun action(title: String, intent: PendingIntent) = Notification.Action.Builder(null, title, intent).build()

    private fun activity(code: Int, intent: Intent) =
        PendingIntent.getActivity(this, code, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    private fun screen() = activity(0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    private fun progress(busy: List<Job>): Notification {
        val pause = PendingIntent.getService(
            this, 1, Intent(this, DownloadService::class.java).setAction(PAUSE_ALL), PendingIntent.FLAG_IMMUTABLE,
        )
        val running = busy.filter { it.running }
        val shown = running.ifEmpty { busy }
        val percent = if (shown.isEmpty()) 0 else shown.sumOf { it.percent } / shown.size
        val speed = Formatter.formatShortFileSize(this, running.sumOf { it.speed })
        return Notification.Builder(this, RUNNING)
            .setSmallIcon(R.drawable.note)
            .setContentTitle(shown.singleOrNull()?.name ?: if (shown.isEmpty()) "Starting" else count(shown.size, "download"))
            .setContentText(if (running.isEmpty() && busy.isNotEmpty()) "Waiting for Wi-Fi" else "$percent%, $speed/s")
            .setProgress(100, percent, shown.isEmpty())
            .setContentIntent(screen())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(action(if (shown.size > 1) "Pause all" else "Pause", pause))
            .build()
    }

    companion object {
        private const val RUNNING = "downloads"
        private const val ENDED = "ended"
        private const val NOTE = 1
        private const val PAUSE_ALL = "pause-all"

        fun start(context: Context) {
            context.startForegroundService(Intent(context, DownloadService::class.java))
        }
    }
}
