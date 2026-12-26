package io.github.udlhs.anydl.test

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import androidx.media3.ui.PlayerView
import com.google.common.util.concurrent.ListenableFuture
import java.io.File

/** The screen of the player. The playing itself is in [PlayerService]. */
@OptIn(UnstableApi::class)
class PlayerActivity : ComponentActivity() {
    private lateinit var view: PlayerView
    private var connecting: ListenableFuture<MediaController>? = null
    private var player: MediaController? = null
    private var title by mutableStateOf("")
    private var buttons by mutableStateOf(true)
    /** Why it can't be played here, or "". */
    private var trouble by mutableStateOf("")
    private val places by lazy { getSharedPreferences("places", MODE_PRIVATE) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(0), SystemBarStyle.dark(0))
        view = PlayerView(this).apply {
            setShowSubtitleButton(true)
            setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING)
            defaultArtwork = getDrawable(R.drawable.sound)
            setShutterBackgroundColor(android.graphics.Color.BLACK)
            setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { showBars(it == android.view.View.VISIBLE) })
        }
        setContent { AnydlTheme { Screen() } }
        connecting = MediaController.Builder(this, SessionToken(this, ComponentName(this, PlayerService::class.java))).buildAsync().also { wait ->
            wait.addListener({ runCatching { wait.get() }.onSuccess { begin(it, savedInstanceState == null) } }, ContextCompat.getMainExecutor(this))
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        player?.let { open(it) }
    }

    private fun begin(now: MediaController, fresh: Boolean) {
        player = now
        view.player = now
        now.addListener(object : Player.Listener {
            override fun onMediaItemTransition(item: MediaItem?, reason: Int) {
                title = item?.mediaId?.let { File(it).nameWithoutExtension }.orEmpty()
                trouble = ""
            }

            override fun onVideoSizeChanged(size: VideoSize) = turn(size)

            override fun onIsPlayingChanged(playing: Boolean) {
                view.keepScreenOn = playing && now.videoSize.width > 0
            }

            override fun onPlayerError(error: PlaybackException) {
                trouble = "This phone can't play this file here."
            }

            override fun onTracksChanged(tracks: Tracks) {
                // It would play in silence, or as a black picture.
                fun mute(kind: Int) = tracks.containsType(kind) && !tracks.isTypeSupported(kind)
                trouble = when {
                    mute(C.TRACK_TYPE_VIDEO) -> "This phone can't show this kind of video here."
                    mute(C.TRACK_TYPE_AUDIO) -> "This phone can't play the sound of this video here."
                    else -> ""
                }
                if (trouble.isNotEmpty()) now.pause()
            }

            override fun onPositionDiscontinuity(old: Player.PositionInfo, new: Player.PositionInfo, reason: Int) {
                if (old.mediaItemIndex != new.mediaItemIndex) old.mediaItem?.let { places.edit().remove(it.mediaId).apply() }
            }

            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) now.currentMediaItem?.let { places.edit().remove(it.mediaId).apply() }
            }
        })
        title = now.currentMediaItem?.mediaId?.let { File(it).nameWithoutExtension }.orEmpty()
        turn(now.videoSize)
        if (fresh) open(now)
    }

    private fun open(now: MediaController) {
        val files = intent.getStringArrayExtra(FILES) ?: return
        // Opened again while it is already playing.
        if (now.currentMediaItem?.mediaId in files && now.isPlaying) return
        val first = files.first()
        now.setMediaItems(files.map { MediaItem.Builder().setMediaId(it).build() }, 0, places.getLong(first, 0))
        now.prepare()
        now.play()
    }

    private fun turn(size: VideoSize) {
        if (size.width == 0) return
        requestedOrientation = if (size.width > size.height) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
    }

    private fun showBars(show: Boolean) {
        buttons = show
        WindowCompat.getInsetsController(window, window.decorView).run {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (show) show(WindowInsetsCompat.Type.systemBars()) else hide(WindowInsetsCompat.Type.systemBars())
        }
    }

    @Composable
    private fun Screen() {
        Box(Modifier.fillMaxSize().background(Color.Black)) {
            AndroidView({ view }, Modifier.fillMaxSize().safeDrawingPadding())
            AnimatedVisibility(buttons || trouble.isNotEmpty(), enter = fadeIn(), exit = fadeOut()) {
                Row(
                    Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color(0xB3000000), Color.Transparent))).safeDrawingPadding().padding(4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(Icons.back, "Back", colour = Color.White) { finish() }
                    Text(title, Modifier.weight(1f).padding(horizontal = 6.dp), Color.White, style = Look.strong, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (trouble.isNotEmpty()) {
                Column(
                    Modifier.align(Alignment.Center).padding(24.dp).widthIn(max = 360.dp).background(Look.colours.card, Look.card).padding(20.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally,
                ) {
                    Text(trouble, textAlign = TextAlign.Center)
                    BigButton("Use another player") {
                        player?.currentMediaItem?.let { Files.openWith(this@PlayerActivity, File(it.mediaId)) }
                        finish()
                    }
                }
            }
        }
    }

    /** Films stop when you leave; music doesn't. */
    override fun onStop() {
        player?.let { now ->
            now.currentMediaItem?.let { item ->
                // Near the start or the end, begin again next time.
                val at = now.currentPosition
                if (at > 10_000 && at < now.duration - 10_000) places.edit().putLong(item.mediaId, at).apply() else places.edit().remove(item.mediaId).apply()
            }
            if (now.currentTracks.isTypeSelected(C.TRACK_TYPE_VIDEO)) now.pause()
        }
        super.onStop()
    }

    override fun onDestroy() {
        player?.let { if (isFinishing && !it.isPlaying) it.clearMediaItems() }
        view.player = null
        connecting?.let(MediaController::releaseFuture)
        super.onDestroy()
    }

    companion object {
        private const val FILES = "files"

        fun intent(context: Context, files: List<File>): Intent =
            Intent(context, PlayerActivity::class.java).putExtra(FILES, files.map { it.path }.toTypedArray())
    }
}
