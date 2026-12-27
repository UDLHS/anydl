package io.github.udlhs.anydl

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.addCallback
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

/** A small browser: to sign in to a site, and to download from its pages. */
class BrowserActivity : ComponentActivity() {
    private lateinit var web: WebView
    private val played = Played()
    private var address by mutableStateOf("")
    private var loaded by mutableIntStateOf(0)
    private var link by mutableStateOf<String?>(null)
    /** Opened to sign in, and not signed in yet. */
    private var signIn by mutableStateOf(false)
    /** Sites that showed a password field, so their cookies may be a sign-in. */
    private val logins = mutableSetOf<String>()

    @SuppressLint("SetJavaScriptEnabled") // No site can be signed in to without it.
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        signIn = savedInstanceState?.getBoolean(SIGN_IN) ?: intent.getBooleanExtra(SIGN_IN, false)
        web = WebView(this)
        // Without a size of its own, sites are told the page is 0 high and stay blank.
        web.layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        web.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            useWideViewPort = true
            loadWithOverviewMode = true
        }
        web.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView, percent: Int) {
                loaded = percent
            }
        }
        web.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                played.note(request)
                return null
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                val to = request.url
                if (to.scheme == "http" || to.scheme == "https") return false
                // Others are mostly "open our app" links, which would lead away.
                if (to.scheme == "magnet") link = to.toString()
                return true
            }

            override fun onPageStarted(view: WebView, url: String, icon: Bitmap?) {
                address = url
            }

            // Also called when a page changes its address without loading.
            override fun doUpdateVisitedHistory(view: WebView, url: String, reload: Boolean) {
                address = url
                if (signIn && Sites.signedIn(url)) done(url)
            }

            override fun onPageFinished(view: WebView, url: String) {
                view.evaluateJavascript("!!document.querySelector('input[type=password]')") { if (it == "true") logins += Sites.host(url) }
                if (signIn && Sites.signedIn(url)) done(url)
            }
        }
        web.setDownloadListener { url, _, _, _, _ ->
            if (url.startsWith("http")) {
                keep(url)
                link = url
            } else {
                say("anydl can't download this one")
            }
        }
        if (savedInstanceState == null || web.restoreState(savedInstanceState) == null) web.loadUrl(intent.getStringExtra(ADDRESS)!!)
        onBackPressedDispatcher.addCallback(this) { if (web.canGoBack()) web.goBack() else finish() }
        setContent {
            AnydlTheme {
                Screen()
                link?.let { now ->
                    FindSheet(now, { link = null }, web to played) { waits ->
                        say(if (waits) "Will download on Wi-Fi" else "Downloading")
                        if (now == intent.getStringExtra(THEN)) finish()
                    }
                }
            }
        }
    }

    @Composable
    private fun Screen() {
        val c = Look.colours
        Column(Modifier.fillMaxSize().background(c.back).statusBarsPadding()) {
            Row(Modifier.padding(start = 4.dp, end = 16.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(Icons.close, "Close") { finish() }
                Column(Modifier.weight(1f).padding(start = 4.dp)) {
                    Line(Sites.host(address).ifEmpty { "Opening" })
                    Note(
                        when {
                            address.startsWith("http:") -> "Not secure: others on this network could read what you type"
                            signIn -> "anydl doesn't read your password"
                            else -> "Tap a file, or play the video and download it"
                        },
                        lines = 2,
                    )
                }
            }
            Box(Modifier.fillMaxWidth().height(3.dp)) {
                if (loaded < 100) Box(Modifier.fillMaxWidth(loaded / 100f).height(3.dp).background(c.accent))
            }
            AndroidView({ web }, Modifier.weight(1f).fillMaxWidth())
            Row(
                Modifier.fillMaxWidth().background(c.back).windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)).padding(start = 6.dp, end = 14.dp, top = 8.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(Icons.back, "Previous page") { if (web.canGoBack()) web.goBack() else finish() }
                Box(Modifier.weight(1f))
                if (signIn) {
                    Pill("I've signed in", height = 48.dp) { if (Sites.of(address) == null) done(address) else notYet() }
                } else {
                    Pill("Download this page", height = 48.dp) {
                        keep(address)
                        link = address
                    }
                }
            }
        }
    }

    /** Signed in while looking around: the download needs it too. */
    private fun keep(url: String) {
        if (Sites.signedIn(url) || Sites.host(url) in logins) Sites.remember(url)
    }

    private fun notYet() = if (Sites.signedIn(address)) done(address) else say("${Sites.name(address)} says you aren't signed in yet")

    private fun done(url: String) {
        if (!signIn) return
        if (!Sites.remember(url)) return say("This page has no sign-in to remember")
        signIn = false
        say("Signed in to ${Sites.name(url)}")
        // Back to what the user wanted in the first place.
        link = intent.getStringExtra(THEN) ?: return finish()
    }

    private fun say(text: String) = Toast.makeText(applicationContext, text, Toast.LENGTH_SHORT).show()

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(SIGN_IN, signIn)
        web.saveState(outState)
    }

    override fun onResume() {
        super.onResume()
        web.onResume()
    }

    override fun onPause() {
        web.onPause()
        super.onPause()
    }

    override fun onDestroy() {
        super.onDestroy()
        web.destroy()
    }

    companion object {
        private const val ADDRESS = "address"
        private const val SIGN_IN = "sign-in"
        private const val THEN = "then"

        fun open(context: Context, address: String) = start(context, address, false, null)

        /** [then]: what to download once signed in. */
        fun signIn(context: Context, address: String, then: String? = null) =
            start(context, Sites.of(address)?.login ?: address, true, then)

        private fun start(context: Context, address: String, signIn: Boolean, then: String?) = context.startActivity(
            // In anydl's own task: people leave to fetch a code and must find it again.
            Intent(context, BrowserActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                .putExtra(ADDRESS, address).putExtra(SIGN_IN, signIn).putExtra(THEN, then),
        )
    }
}
