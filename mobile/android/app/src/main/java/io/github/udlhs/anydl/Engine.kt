package io.github.udlhs.anydl

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/** The Rust engine and download list in mobile/core. */
object Engine {
    init {
        System.loadLibrary("anydl_mobile")
    }

    /** Returns an error text, or "" when the engine runs. */
    @JvmStatic
    external fun start(context: Context, files: String, out: String, work: String): String

    @JvmStatic
    private external fun call(message: String): String

    /** Sends one message. Throws with the engine's own words when it fails. */
    fun ask(action: String, vararg values: Pair<String, Any?>): Any? {
        val message = JSONObject().put("do", action)
        for ((key, value) in values) message.put(key, value)
        val answer = JSONObject(call(message.toString()))
        if (answer.has("error")) throw IllegalStateException(answer.getString("error"))
        return answer.opt("ok")
    }

    fun jobs(): List<Job> = (ask("list") as JSONArray).map { Job.of(getJSONObject(it)) }

    /** Finds out what a link is. Takes seconds: never on the main thread. */
    fun find(text: String): Found {
        val first = try {
            ask("inspect", "text" to text) as JSONObject
        } catch (e: IllegalStateException) {
            val why = e.message.orEmpty()
            throw Trouble(if ("no link" in why) "There is no link in that text." else plain(why), LINK.find(text)?.value)
        }
        val source = first.getString("source")
        return when (first.getString("kind")) {
            "torrent" -> Found.Torrent(
                first.getString("name"), source,
                first.getJSONArray("files").map { i ->
                    getJSONObject(i).let { Found.Torrent.Item(it.getInt("index"), it.getString("name"), it.getLong("size")) }
                },
            )
            "file" -> Found.Plain(first.getString("name"), source, first.optLong("size"), first.optBoolean("resumable"))
            else -> page(source)
        }
    }

    /**
     * Why a link can't be downloaded. [link]: its page, if looking at it may help.
     * [play]: nothing is known about the site, but opening the page may show a video.
     */
    class Trouble(text: String, val link: String?, val signIn: Boolean = false, val play: Boolean = false) : Exception(text)

    private val LINK = Regex("https?://\\S+")

    /** [item]: one of the videos on that page. Takes seconds. */
    fun page(link: String, item: Int? = null): Found =
        read(link, Updates.python.callAttr("look_up", link, Sites.text, Updates.allowed, item).toString(), again = true)

    /** The best of what [link] played in a web view called [title]. Takes seconds. */
    fun played(link: String, played: Played, title: String, agent: String): Found =
        read(link, Updates.python.callAttr("look_up_played", played.json(), link, title, agent, played.cookies()).toString())

    private fun read(link: String, answer: String, again: Boolean = false): Found {
        val found = JSONObject(answer)
        if (found.has("error")) {
            val hidden = found.optBoolean("sign_in")
            // Google refuses sign-ins inside other apps.
            if (hidden && Sites.host(link).let { it == "youtube.com" || it == "youtu.be" }) {
                throw Trouble("YouTube shows this only to people who are signed in, and it doesn't allow signing in inside other apps.", null)
            }
            throw Trouble(found.getString("error"), link, hidden, found.optBoolean("play"))
        }
        Updates.daily()
        val thumb = if (found.isNull("thumb")) "" else found.getString("thumb")
        return when (found.getString("kind")) {
            "photos" -> Found.Photos(found.getString("name"), found.getString("source"), found.getString("site"), thumb, found.getJSONArray("parts"))
            "list" -> Found.Many(
                found.getString("name"), found.getString("source"), found.getString("site"), thumb,
                found.getJSONArray("items").map { i ->
                    getJSONObject(i).let {
                        Found.Many.Item(
                            it.getString("name").ifEmpty { "Video ${i + 1}" }, it.getString("source"),
                            if (it.isNull("item")) null else it.getInt("item"), it.getInt("length"), it.getString("thumb"),
                        )
                    }
                },
                found.getBoolean("more"),
            )
            else -> Found.Video(
                found.getString("name"), found.getString("source"), found.getString("site"), found.getInt("length"), thumb,
                found.getJSONArray("options").map { i ->
                    getJSONObject(i).let {
                        Found.Choice(it.getString("label"), it.getInt("lines"), it.getString("ext"), it.getLong("size"), it.getJSONArray("parts"))
                    }
                },
                again,
            )
        }
    }
}
