package io.github.udlhs.anydl.test

import org.json.JSONArray
import org.json.JSONObject

/** What a download is, which decides its colour and icon. */
enum class Type(val title: String, val colour: Long) {
    Video("Video", 0xFFD64545),
    Music("Music", 0xFF7A5BD0),
    Picture("Pictures", 0xFF1799B5),
    Zip("Files", 0xFFD98A00),
    Doc("Files", 0xFF2E9E4F),
    App("Files", 0xFF1F7AE0),
    Torrent("Torrents", 0xFF2B8A3E);

    companion object {
        fun of(kind: String, name: String): Type = when (kind) {
            "torrent" -> Torrent
            "photos" -> Picture
            else -> when (name.substringAfterLast('.', "").lowercase()) {
                "mp4", "mkv", "webm", "mov", "avi", "m4v", "3gp", "ts" -> Video
                "mp3", "m4a", "aac", "ogg", "opus", "wav", "flac" -> Music
                "jpg", "jpeg", "png", "webp", "gif", "heic", "bmp", "svg" -> Picture
                "zip", "rar", "7z", "gz", "tar", "xz", "iso" -> Zip
                "apk", "exe", "msi", "apks" -> App
                else -> Doc
            }
        }
    }
}

/** One download, as the engine last described it. */
data class Job(
    val id: Long,
    val name: String,
    val kind: String,
    val state: String,
    val error: String,
    val size: Long,
    val done: Long,
    val path: String,
    val speed: Long,
    val connections: Int,
    val stage: String,
    /** How full each piece of the strip is, 0 to 100. */
    val strip: List<Int>,
    val finished: Long,
    /** "TikTok, 1080p" */
    val from: String,
    val length: Int,
    val parts: List<String>,
    val out: String,
) {
    val type = Type.of(kind, name)
    val running get() = state == "active" || state == "merging"
    /** The background service must stay for these. */
    val busy get() = running || state == "waiting"
    val percent get() = if (kind == "photos") {
        strip.count { it == 100 } * 100 / strip.size.coerceAtLeast(1)
    } else if (size > 0) {
        (done * 100 / size).toInt().coerceIn(0, 100)
    } else {
        0
    }

    companion object {
        fun of(j: JSONObject): Job {
            val info = j.optJSONObject("info") ?: JSONObject()
            fun text(key: String) = if (j.isNull(key)) "" else j.optString(key)
            return Job(
                id = j.getLong("id"),
                // A second download of the same file is saved as "name (1)".
                name = text("path").substringAfterLast('/').ifEmpty { j.getString("name") },
                kind = j.getString("kind"),
                state = j.getString("state"),
                error = plain(text("error")),
                size = j.getLong("size"),
                done = j.getLong("done"),
                path = text("path"),
                speed = j.getLong("speed"),
                connections = j.getInt("connections"),
                stage = text("stage"),
                strip = j.getJSONArray("strip").map { getInt(it) },
                // Lists from the first test app have no time; the ID is when it was added.
                finished = j.getLong("finished").let { if (it > 0) it else j.getLong("id") },
                from = info.optString("from"),
                length = info.optInt("length"),
                parts = j.getJSONArray("parts").map { getString(it) },
                out = text("out"),
            )
        }
    }
}

inline fun <T> JSONArray.map(read: JSONArray.(Int) -> T): List<T> = List(length()) { read(it) }

/** The engine's errors, for people. */
fun plain(error: String): String {
    val low = error.lowercase()
    fun has(vararg words: String) = words.any { it in low }
    return when {
        error.isEmpty() -> ""
        has("lock acquisition") -> "Another app is using this file"
        has("no longer works") -> "The link has expired. Share the video again"
        has("web page instead") -> "The site sent a page, not the file. The link may have expired"
        has("no space", "not enough space", "os error 28") -> "The phone's storage is full"
        has("dns", "error sending", "timed out", "connection", "connect", "no data", "unreachable") -> "The connection was lost. Check the internet and try again"
        has("404", "410") -> "The file is no longer there"
        has("401", "403") -> "The site refused this download"
        has("no peers") -> "Nobody is sharing this torrent now"
        has("already exists") -> "A file with this name is already in Download/anydl"
        else -> error.replaceFirstChar { it.uppercase() }
    }
}

/** What a link leads to. */
sealed interface Found {
    val name: String
    val source: String

    data class Choice(val label: String, val lines: Int, val ext: String, val size: Long, val parts: JSONArray)

    data class Video(
        override val name: String, override val source: String, val site: String, val length: Int,
        val thumb: String, val choices: List<Choice>,
    ) : Found

    data class Photos(
        override val name: String, override val source: String, val site: String, val thumb: String, val parts: JSONArray,
    ) : Found

    data class Torrent(override val name: String, override val source: String, val files: List<Item>) : Found {
        data class Item(val index: Int, val name: String, val size: Long)
    }

    data class Plain(override val name: String, override val source: String, val size: Long, val resumable: Boolean) : Found
}
