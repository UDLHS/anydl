package io.github.udlhs.anydl

import android.annotation.SuppressLint
import android.content.Context
import android.os.SystemClock
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject

/** The videos a web page loads, noted from its requests. Also sees frames of other sites. */
class Played {
    private val all = LinkedHashMap<String, String>()
    private var lists = false
    private var last = 0L

    /** Called by the web view for every request, on its own thread. */
    @Synchronized
    fun note(request: WebResourceRequest) {
        val url = request.url.toString()
        // Another page: what the old one played is over.
        if (request.isForMainFrame) {
            all.clear()
            lists = false
            return
        }
        val list = LIST.containsMatchIn(url)
        if (!list && (!FILE.containsMatchIn(url) || PIECE.containsMatchIn(url))) return
        if (!url.startsWith("http") || url in all || all.size >= 40) return
        all[url] = request.requestHeaders.entries.find { it.key.equals("Referer", true) }?.value.orEmpty()
        lists = lists || list
        last = SystemClock.elapsedRealtime()
    }

    @get:Synchronized
    val any get() = all.isNotEmpty()

    /** Nothing new for a moment. Plain files get longer: an ad may come before the video. */
    @get:Synchronized
    val settled get() = any && SystemClock.elapsedRealtime() - last > if (lists) 2500 else 6000

    /** For lookup.py. */
    @Synchronized
    fun json() = JSONArray(all.map { (url, referer) -> JSONObject().put("url", url).put("referer", referer) }).toString()

    /** Cookies for these addresses only, as a cookies.txt. */
    @Synchronized
    fun cookies() = all.keys.toList().joinToString("\n") { Sites.lines(it) }

    companion object {
        private val LIST = Regex("""\.(m3u8|mpd)([?#&/]|$)""", RegexOption.IGNORE_CASE)
        private val FILE = Regex("""\.(mp4|webm|m4v|mov|mkv)([?#]|$)""", RegexOption.IGNORE_CASE)
        private val PIECE = Regex("""[?&](range|bytestart)=|/seg-|/chunk-|segment""", RegexOption.IGNORE_CASE)

        /** Presses play, without sound, in every frame. */
        private const val PLAY = """(() => {
            let n = 0;
            const t = setInterval(() => {
                for (const v of document.querySelectorAll('video')) if (v.paused) { v.muted = true; v.play().catch(() => {}); }
                if (++n > 25) clearInterval(t);
            }, 800);
        })()"""

        /** A web view nobody sees, which opens [link] and plays what is there. */
        @SuppressLint("SetJavaScriptEnabled") // Players are scripts.
        fun hidden(context: Context, link: String, played: Played) = WebView(context).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.mediaPlaybackRequiresUserGesture = false
            if (WebViewFeature.isFeatureSupported(WebViewFeature.MUTE_AUDIO)) WebViewCompat.setAudioMuted(this, true)
            if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
                WebViewCompat.addDocumentStartJavaScript(this, PLAY, setOf("*"))
            }
            webViewClient = object : WebViewClient() {
                override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                    played.note(request)
                    return null
                }

                // Nobody is there to follow "open our app" links.
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
                    request.url.scheme != "http" && request.url.scheme != "https"
            }
            loadUrl(link)
        }

        /** Until the page played something, or 25 seconds. */
        suspend fun wait(played: Played) {
            val end = SystemClock.elapsedRealtime() + 25_000
            while (!played.settled && SystemClock.elapsedRealtime() < end) delay(300)
        }
    }
}
