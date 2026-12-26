package io.github.udlhs.anydl.test

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.chaquo.python.Python
import kotlin.concurrent.thread

/** Keeps yt-dlp new, which reads the video sites. The work is in updates.py. */
object Updates {
    lateinit var folder: String

    val python by lazy { Python.getInstance().getModule("updates").apply { callAttr("start", folder) } }

    /** Of yt-dlp, "" until it was asked for. */
    var version by mutableStateOf("")
        private set
    var busy by mutableStateOf(false)
        private set

    /** An update is 3 MB. */
    val allowed get() = !Settings.onlyWifi || Connection.wifi

    private val main = Handler(Looper.getMainLooper())

    /** At most once a day, and silent. */
    fun daily() {
        if (allowed && System.currentTimeMillis() - Settings.checked !in 0..DAY) main.post { check {} }
    }

    /** The user asked. */
    fun now() = check { result ->
        Downloads.say(
            result.fold(
                { new -> if (new) "Updated to $version" else "Already the newest" },
                { "Couldn't check. Look at your internet and try again" },
            ),
        )
    }

    fun show() {
        thread { runCatching { python.callAttr("version").toString() }.onSuccess { main.post { version = it } } }
    }

    private fun check(then: (Result<Boolean>) -> Unit) {
        if (busy) return
        busy = true
        thread {
            val result = runCatching { python.callAttr("check").toBoolean() }
            val now = runCatching { python.callAttr("version").toString() }.getOrDefault("")
            main.post {
                busy = false
                version = now
                if (result.isSuccess) Settings.checked = System.currentTimeMillis()
                then(result)
            }
        }
    }

    private const val DAY = 24 * 60 * 60 * 1000L
}
