package io.github.udlhs.anydl

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Environment
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.chaquo.python.android.PyApplication
import java.io.File
import kotlin.concurrent.thread

class App : PyApplication() {
    override fun onCreate() {
        super.onCreate()
        // From Android 11, an app may write its own files here without asking.
        val downloads = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        val work = getExternalFilesDir("parts") ?: File(filesDir, "parts")
        Settings.load(this)
        engineError = Engine.start(this, filesDir.path, File(downloads, "anydl").path, work.path)
        Updates.folder = File(filesDir, "yt-dlp").path
        AppUpdate.start(this)
        Pictures.folder = File(filesDir, "thumbs").apply { mkdirs() }
        if (engineError.isEmpty()) {
            Settings.tellEngine()
            if (Settings.sites.isEmpty()) {
                Connection.watch(this)
            } else {
                // Reading them loads the web view, which takes a moment.
                // Nothing downloads before the network is known.
                thread {
                    runCatching { Sites.tell() }
                    Connection.watch(this)
                }
            }
        }
    }

    companion object {
        /** Why the engine didn't start, or "". */
        var engineError = ""
            private set

        /** The list is on screen, so a notification would only repeat it. */
        @Volatile var visible = false
    }
}

/** What the phone is connected to. The engine holds downloads back with this. */
object Connection {
    var wifi by mutableStateOf(false)
        private set

    fun watch(context: Context) {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        wifi = manager.getNetworkCapabilities(manager.activeNetwork).isWifi()
        tell()
        manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, now: NetworkCapabilities) = set(now.isWifi())
            override fun onLost(network: Network) = set(false)
        })
    }

    private fun set(now: Boolean) {
        if (now == wifi) return
        wifi = now
        tell()
    }

    fun tell() {
        Engine.ask("network", "wifi" to wifi, "only_wifi" to Settings.onlyWifi)
    }

    private fun NetworkCapabilities?.isWifi() = this != null && (
        hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) ||
            hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        )
}
