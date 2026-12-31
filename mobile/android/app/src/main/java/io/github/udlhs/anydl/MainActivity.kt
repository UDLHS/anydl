package io.github.udlhs.anydl

import android.Manifest
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.textclassifier.TextClassifier
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import java.io.File
import kotlinx.coroutines.delay

/** The list of downloads and the settings. */
class MainActivity : ComponentActivity() {
    private var link by mutableStateOf<String?>(null)
    private var copied by mutableStateOf(false)
    private var settings by mutableStateOf(false)
    private var shown by mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        settings = savedInstanceState?.getBoolean("settings") == true
        if (App.engineError.isEmpty()) {
            if (Build.VERSION.SDK_INT >= 33 && !Settings.askedToNotify) {
                Settings.askedToNotify = true
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
            }
            // Downloads that were running when the app was closed have continued.
            if (Engine.jobs().any { it.busy }) DownloadService.start(this)
        }
        setContent {
            AnydlTheme {
                if (App.engineError.isNotEmpty()) {
                    Box(Modifier.fillMaxSize().background(Look.colours.back).padding(28.dp), Alignment.Center) {
                        Text("anydl couldn't start: ${App.engineError}")
                    }
                    return@AnydlTheme
                }
                LaunchedEffect(shown) {
                    while (shown) {
                        Downloads.refresh()
                        delay(500)
                    }
                }
                if (settings) {
                    BackHandler { settings = false }
                    SettingsScreen { settings = false }
                } else {
                    DownloadsScreen(copied, ::useCopied, ::dropCopied, ::useCopied, { link = it }) { settings = true }
                }
                link?.let { now ->
                    FindSheet(now, { link = null }) { waits -> if (waits) Downloads.say("Will start on Wi-Fi") }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        shown = true
        App.visible = true
        Updates.daily()
        AppUpdate.shown(this)
    }

    /** Changing the theme starts this screen again. */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean("settings", settings)
    }

    override fun onStop() {
        shown = false
        App.visible = false
        super.onStop()
        AppUpdate.quietly()
    }

    /** Android shows the clipboard only to the app that has the focus. */
    override fun onWindowFocusChanged(focus: Boolean) {
        super.onWindowFocusChanged(focus)
        if (focus && link == null) copied = Settings.offerCopied && hasCopiedLink()
    }

    private val board get() = getSystemService(ClipboardManager::class.java)

    /** Decided without reading the text, so Android has nothing to warn about. */
    private fun hasCopiedLink(): Boolean {
        val about = board.primaryClipDescription ?: return false
        if (about.timestamp == Settings.seenCopy) return false
        if (!about.hasMimeType("text/*")) return false
        if (Build.VERSION.SDK_INT < 31) return LINK.containsMatchIn(text(board.primaryClip))
        return about.classificationStatus == ClipDescription.CLASSIFICATION_COMPLETE && about.getConfidenceScore(TextClassifier.TYPE_URL) > .5f
    }

    private fun text(clip: ClipData?) = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()

    private fun useCopied() {
        val text = text(board.primaryClip)
        dropCopied()
        if (LINK.containsMatchIn(text)) link = text else Downloads.say("There is no link to paste")
    }

    private fun dropCopied() {
        board.primaryClipDescription?.let { Settings.seenCopy = it.timestamp }
        copied = false
    }

    private companion object {
        val LINK = Regex("""https?://|magnet:|www\.|\b[a-zA-Z0-9]{40}\b""")
    }
}

/** The sheet over TikTok, YouTube or a browser after Share, and for magnets. */
class ShareActivity : ComponentActivity() {
    private var link by mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        link = read(intent)
        if (link == null || App.engineError.isNotEmpty()) {
            say(App.engineError.ifEmpty { "There is no link in what you shared" })
            return finish()
        }
        setContent {
            AnydlTheme {
                link?.let { now ->
                    FindSheet(now, ::finish) { waits -> say(if (waits) "Will download on Wi-Fi" else "Downloading") }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        read(intent)?.let { link = it }
    }

    private fun say(text: String) = Toast.makeText(applicationContext, text, Toast.LENGTH_SHORT).show()

    private fun read(intent: Intent): String? {
        val data = intent.data
        return when {
            intent.action == Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
            intent.action != Intent.ACTION_VIEW || data == null -> null
            data.scheme == "content" -> {
                val copy = File.createTempFile("opened", ".torrent", cacheDir)
                val copied = runCatching {
                    contentResolver.openInputStream(data)!!.use { from ->
                        copy.outputStream().use { to ->
                            // Another app decides what comes, so it must not fill the phone.
                            val buffer = ByteArray(64 shl 10)
                            var size = 0
                            while (true) {
                                val n = from.read(buffer)
                                if (n < 0) break
                                size += n
                                check(size <= BIGGEST)
                                to.write(buffer, 0, n)
                            }
                        }
                    }
                }
                if (copied.isSuccess) copy.path else null.also { copy.delete() }
            }
            else -> data.toString()
        }
    }

    private companion object {
        /** Far more than any real .torrent file. */
        const val BIGGEST = 64 shl 20
    }
}
