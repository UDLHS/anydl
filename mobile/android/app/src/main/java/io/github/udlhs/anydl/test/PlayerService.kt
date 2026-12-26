package io.github.udlhs.anydl.test

import android.app.PendingIntent
import android.content.Intent
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import java.io.File
import java.util.Locale

/** Plays what was downloaded. Music goes on with the screen off. */
@OptIn(UnstableApi::class)
class PlayerService : MediaSessionService() {
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val player = ExoPlayer.Builder(this)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_LOCAL)
            .setSeekBackIncrementMs(10_000)
            .setSeekForwardIncrementMs(10_000)
            .build()
        val screen = PendingIntent.getActivity(this, 2, Intent(this, PlayerActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        session = MediaSession.Builder(this, player).setSessionActivity(screen).setCallback(object : MediaSession.Callback {
            // Only an ID arrives here: the path of a finished file.
            override fun onAddMediaItems(session: MediaSession, from: MediaSession.ControllerInfo, items: List<MediaItem>): ListenableFuture<List<MediaItem>> =
                Futures.immediateFuture(items.map { item(File(it.mediaId)) })
        }).build()
    }

    override fun onGetSession(from: MediaSession.ControllerInfo) = session

    /** anydl was swiped away. */
    override fun onTaskRemoved(rootIntent: Intent?) = pauseAllPlayersAndStopSelf()

    override fun onDestroy() {
        session?.run {
            player.release()
            release()
        }
        session = null
        super.onDestroy()
    }

    private fun item(file: File) = MediaItem.Builder()
        .setMediaId(file.path)
        .setUri(Uri.fromFile(file))
        .setMediaMetadata(MediaMetadata.Builder().setTitle(file.nameWithoutExtension).build())
        .setSubtitleConfigurations(subtitles(file))
        .build()

    /** Text files beside a video with its name, or all of them if it is the only video. */
    private fun subtitles(file: File): List<MediaItem.SubtitleConfiguration> {
        if (Type.of("file", file.name) != Type.Video) return emptyList()
        val near = file.parentFile?.listFiles().orEmpty().filter { it.isFile }
        val only = file.parentFile?.path != Files.folder && near.count { Type.of("file", it.name) == Type.Video } == 1
        val texts = near.sortedBy { it.name }.mapNotNull { text ->
            val kind = when (text.extension.lowercase()) {
                "srt" -> MimeTypes.APPLICATION_SUBRIP
                "vtt" -> MimeTypes.TEXT_VTT
                "ass", "ssa" -> MimeTypes.TEXT_SSA
                else -> return@mapNotNull null
            }
            if (!only && !text.name.startsWith(file.nameWithoutExtension)) return@mapNotNull null
            MediaItem.SubtitleConfiguration.Builder(Uri.fromFile(text)).setMimeType(kind)
                .setLabel(text.nameWithoutExtension.removePrefix(file.nameWithoutExtension).trim('.', ' ', '-').ifEmpty { "Subtitles" }).build()
        }
        // Shown without asking: in the phone's language, else English, else the first.
        fun speaks(text: MediaItem.SubtitleConfiguration, language: Locale) = text.label.orEmpty().lowercase().split(Regex("[^\\p{L}]+")).any {
            it == language.language || it == language.isO3Language || it == language.getDisplayLanguage(Locale.ENGLISH).lowercase()
        }
        val shown = texts.firstOrNull { speaks(it, Locale.getDefault()) } ?: texts.firstOrNull { speaks(it, Locale.ENGLISH) } ?: texts.firstOrNull()
        return texts.map { if (it === shown) it.buildUpon().setSelectionFlags(C.SELECTION_FLAG_DEFAULT).build() else it }
    }
}
