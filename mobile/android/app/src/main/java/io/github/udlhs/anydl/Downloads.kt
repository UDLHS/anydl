package io.github.udlhs.anydl

import android.content.Context
import android.media.MediaScannerConnection
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job as Task
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** The list on screen, and what can be done with it. */
object Downloads {
    data class Message(val text: String, val action: String? = null, val act: () -> Unit = {})

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var all by mutableStateOf<List<Job>?>(null)
    /** Removed, but Undo can still bring them back. */
    private var leaving by mutableStateOf<Set<Long>>(emptySet())
    var message by mutableStateOf<Message?>(null)
        private set
    private var fading: Task? = null

    /** Null until the list was read for the first time. */
    val jobs get() = all?.filter { it.id !in leaving }

    suspend fun refresh() {
        all = withContext(Dispatchers.Default) { Engine.jobs() }
    }

    fun say(text: String, action: String? = null, act: () -> Unit = {}) {
        message = Message(text, action, act)
        fading?.cancel()
        fading = scope.launch {
            delay(5000)
            message = null
        }
    }

    fun hush() {
        fading?.cancel()
        message = null
    }

    private fun change(context: Context, change: () -> Unit) {
        runCatching(change).onFailure { say(plain(it.message.orEmpty())) }
        scope.launch {
            refresh()
            if (all.orEmpty().any { it.busy }) DownloadService.start(context)
        }
    }

    /** Pause, resume, start now or try again: whatever fits its state. */
    fun toggle(context: Context, job: Job) =
        change(context) { Engine.ask(if (job.pausable) "pause" else "resume", "id" to job.id) }

    /**
     * Gone from the list at once, and for good when Undo is no longer offered.
     * [files]: delete what was saved too. Unfinished ones are always deleted.
     */
    fun remove(context: Context, jobs: List<Job>, files: Boolean) {
        val app = context.applicationContext
        val ids = jobs.map { it.id }.toSet()
        val ran = jobs.filter { it.pausable || it.state == "waiting" }
        leaving = leaving + ids
        for (job in ran) runCatching { Engine.ask("pause", "id" to job.id) }
        val end = scope.launch {
            delay(5200)
            for (job in jobs) {
                val gone = if (files && job.state == "done") Files.all(job).map { it.path } else emptyList()
                runCatching { Engine.ask("remove", "id" to job.id, "files" to files) }
                    .onFailure { say("Couldn't delete it: ${it.message}") }
                Pictures.forget(job.id)
                // So that the gallery forgets them as well.
                if (gone.isNotEmpty()) MediaScannerConnection.scanFile(app, gone.toTypedArray(), null, null)
            }
            refresh()
            leaving = leaving - ids
        }
        val text = when {
            jobs.any { it.state != "done" } -> "Download removed"
            files -> "Deleted"
            jobs.size > 1 -> "List cleared. The files are still there"
            else -> "Removed. The file is still there"
        }
        say(text, "Undo") {
            end.cancel()
            leaving = leaving - ids
            for (job in ran) change(app) { Engine.ask("resume", "id" to job.id) }
        }
    }

    /**
     * Starts a download. [picked]: the choice of a video, or the numbers of
     * the pictures, torrent files or videos of a playlist. [wifi]: see
     * `Job.wifi` in the engine.
     */
    fun start(context: Context, found: Found, picked: Set<Int>, wifi: Boolean?) {
        val app = context.applicationContext
        if (found is Found.Many) return startAll(app, found.items.filterIndexed { i, _ -> i in picked }, found.site, wifi)
        var from = ""
        var thumb = ""
        var length = 0
        val info = JSONObject()
        val values = mutableListOf<Pair<String, Any?>>("source" to found.source, "wifi" to wifi)
        when (found) {
            is Found.Video -> {
                val choice = found.choices[picked.single()]
                // Only a real choice counts: a video that has no better picture must not lower it.
                if (picked.single() != usual(found.choices)) Settings.quality = choice.lines
                from = "${found.site}, ${choice.label.lowercase()}"
                thumb = found.thumb
                length = found.length
                values += listOf("kind" to "media", "name" to "${found.name}.${choice.ext}", "size" to choice.size, "parts" to choice.parts, "again" to found.again)
                info.put("lines", choice.lines).put("title", found.name)
            }
            is Found.Photos -> {
                from = "${found.site}, ${count(picked.size, "picture")}"
                thumb = found.thumb
                values += listOf("kind" to "photos", "name" to found.name, "parts" to JSONArray(picked.sorted().map { found.parts[it] }))
            }
            is Found.Many -> return
            is Found.Torrent -> {
                from = "Torrent"
                val files = found.files.filter { it.index in picked }
                values += listOf("kind" to "torrent", "name" to found.name, "size" to files.sumOf { it.size })
                if (files.size < found.files.size) values += "only" to JSONArray(files.map { it.index })
            }
            is Found.Plain -> {
                from = site(found.source)
                values += listOf("kind" to "file", "name" to found.name, "size" to found.size)
            }
        }
        values += "info" to info.put("from", from).put("length", length)
        change(app) {
            val id = (Engine.ask("add", *values.toTypedArray()) as Number).toLong()
            if (thumb.isNotEmpty()) scope.launch { Pictures.keep(id, thumb) }
        }
    }

    /** Every video becomes a download of its own, in the usual quality. */
    private fun startAll(app: Context, videos: List<Found.Many.Item>, site: String, wifi: Boolean?) {
        val lines = Settings.quality
        val ext = if (lines < 0) "m4a" else "mp4"
        scope.launch {
            val ids = withContext(Dispatchers.IO) {
                runCatching {
                    videos.map {
                        val info = JSONObject().put("from", site).put("length", it.length).put("lines", lines).put("title", it.name).put("item", it.item)
                        val id = Engine.ask("add", "kind" to "media", "later" to true, "source" to it.source, "name" to "${it.name}.$ext", "wifi" to wifi, "info" to info)
                        (id as Number).toLong()
                    }
                }
            }.onFailure { say(plain(it.message.orEmpty())) }.getOrDefault(emptyList())
            change(app) {}
            for ((id, video) in ids.zip(videos)) if (video.thumb.isNotEmpty()) Pictures.keep(id, video.thumb)
        }
    }

    /** The video of a playlist that is being looked up now. */
    var finding by mutableStateOf<Long?>(null)

    /** Looks up a video of a playlist, so that the engine can start it. Takes seconds. */
    fun find(job: Job) {
        val found = Engine.page(job.source, job.item) as? Found.Video ?: throw IllegalStateException("There is no video in this post.")
        val choice = found.choices[usual(found.choices, job.lines)]
        Engine.ask(
            "found", "id" to job.id, "name" to "${job.title}.${choice.ext}", "size" to choice.size, "parts" to choice.parts,
            "info" to JSONObject().put("from", "${found.site}, ${choice.label.lowercase()}").put("length", found.length)
                // For when it has to be looked up again.
                .put("lines", job.lines).put("title", job.title).put("item", job.item),
        )
    }
}

/** The usual quality, or the best one below it. */
fun usual(choices: List<Found.Choice>, lines: Int = Settings.quality): Int {
    val fits = choices.indexOfFirst { if (lines < 0) it.lines < 0 else it.lines in 0..lines }
    // All of them are bigger: the smallest that is still a video.
    return if (fits >= 0) fits else choices.indexOfLast { it.lines >= 0 }.coerceAtLeast(0)
}

fun count(n: Int, what: String) = if (n == 1) "1 $what" else "$n ${what}s"

fun site(link: String) = runCatching { java.net.URI(link).host.removePrefix("www.") }.getOrNull() ?: "Link"
