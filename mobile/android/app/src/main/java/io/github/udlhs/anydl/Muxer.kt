package io.github.udlhs.anydl

import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import androidx.annotation.OptIn
import androidx.core.net.toUri
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.MediaExtractorCompat
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.abs

/**
 * Makes one MP4 (or M4A) of a video and its sound, or of a video that came in pieces. Without re-encoding.
 *
 * It reads with Media3: Android's own reader loses a picture at the end of every piece of a TS
 * stream, and packs several pieces of sound into one, which not every player can play.
 */
@OptIn(UnstableApi::class)
object Muxer {
    /** A track of a downloaded file becomes track [to] of the new one. */
    private class Track(val to: Int, val sound: Boolean) {
        var shift = 0L
        /** The latest time so far, or -1. */
        var end = -1L
    }

    private class Source(val file: MediaExtractorCompat) {
        /** By their number in the file. */
        val tracks = mutableMapOf<Int, Track>()
        private var shift = 0L

        /** The next sample. Null: no more. */
        var track: Track? = null
        var time = 0L

        /**
         * Finds the next sample. Where the stream's own clock jumps, as it does around adverts, the
         * time goes on. All tracks move by the same amount, so that they stay together.
         */
        fun look() {
            val t = tracks[file.sampleTrackIndex]
            track = t
            if (t == null) return
            val raw = file.sampleTime
            if (t.end >= 0 && abs(raw + t.shift - t.end) > JUMP) {
                if (abs(raw + shift - t.end) > JUMP) shift = t.end + STEP - raw
                t.shift = shift
            }
            time = raw + t.shift
            // Two sounds can't be at the same time. Pictures may come in another order than they are shown.
            if (t.sound && t.end >= 0) time = maxOf(time, t.end + 1)
            t.end = maxOf(t.end, time)
        }
    }

    /** Microseconds. */
    private const val JUMP = 10_000_000L
    private const val STEP = 20_000L

    fun join(context: Context, parts: List<String>, folder: File, name: String): File {
        folder.mkdirs()
        val working = File.createTempFile("joining", ".tmp", File(parts.first()).parentFile)
        val sources = mutableListOf<Source>()
        val soundOnly = name.endsWith(".m4a")
        try {
            val muxer = MediaMuxer(working.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            try {
                parts.forEachIndexed { i, path ->
                    val source = Source(MediaExtractorCompat(context)).also(sources::add)
                    val file = source.file
                    file.setDataSource(File(path).toUri(), 0)
                    val mimes = List(file.trackCount) { file.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty() }
                    val wanted = when {
                        soundOnly || i > 0 -> listOf("audio/")
                        parts.size > 1 -> listOf("video/")
                        else -> listOf("video/", "audio/")
                    }
                    val found = wanted.map { kind -> mimes.indexOfFirst { it.startsWith(kind) } }.filter { it >= 0 }
                    if (found.isEmpty()) error("no ${wanted.first().dropLast(1)} in the downloaded file")
                    for (at in found) {
                        val format = file.getTrackFormat(at)
                        if (format.containsKey(MediaFormat.KEY_ROTATION)) {
                            muxer.setOrientationHint(format.getInteger(MediaFormat.KEY_ROTATION))
                        }
                        file.selectTrack(at)
                        source.tracks[at] = Track(muxer.addTrack(format), mimes[at].startsWith("audio/"))
                    }
                }
                muxer.start()
                copy(sources, muxer)
                muxer.stop()
            } finally {
                muxer.release()
            }
            return publish(working, folder, name)
        } finally {
            sources.forEach { it.file.release() }
            working.delete()
        }
    }

    /** Always writes the earlier sample next, so players can stream the file. */
    private fun copy(sources: List<Source>, muxer: MediaMuxer) {
        val info = MediaCodec.BufferInfo()
        var buffer = ByteBuffer.allocateDirect(1 shl 20)
        sources.forEach { it.look() }
        // Streams don't always start at zero, and MP4 would show a still picture until then.
        val start = sources.filter { it.track != null }.minOfOrNull { it.time } ?: 0
        while (true) {
            val next = sources.filter { it.track != null }.minByOrNull { it.time } ?: return
            val file = next.file
            if (file.sampleSize > buffer.capacity()) buffer = ByteBuffer.allocateDirect(2 * file.sampleSize.toInt())
            var size = file.readSampleData(buffer, 0)
            if (size < 0) return
            var sample = buffer
            if (!next.track!!.sound) {
                sample = longMarkers(buffer, size)
                size = sample.remaining()
            }
            val key = file.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0
            info.set(0, size, (next.time - start).coerceAtLeast(0), if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
            muxer.writeSampleData(next.track!!.to, sample, info)
            file.advance()
            next.look()
        }
    }

    /**
     * The units of an H.264 or H.265 picture begin with 0 0 1 or 0 0 0 1. Android's writer expects
     * the long one, and cuts the last byte off a unit that a short one follows.
     */
    private fun longMarkers(buffer: ByteBuffer, size: Int): ByteBuffer {
        val from = ByteArray(size)
        buffer.position(0)
        buffer.get(from, 0, size)
        val short = mutableListOf<Int>()
        var i = 2
        while (i < size) {
            val b = from[i].toInt()
            if (b == 1 && from[i - 1].toInt() == 0 && from[i - 2].toInt() == 0) {
                if (i == 2 || from[i - 3].toInt() != 0) short += i - 2
                i += 3
            } else {
                // Only a 0 or 1 can be part of a marker that ends within the next two bytes.
                i += if (b in 0..1) 1 else 3
            }
        }
        val to = ByteBuffer.allocateDirect(size + short.size)
        var at = 0
        for (marker in short) {
            to.put(from, at, marker - at).put(0)
            at = marker
        }
        to.put(from, at, size - at).flip()
        return to
    }

    /** Copies to a free name: "clip.mp4", "clip (1).mp4", and so on. */
    private fun publish(file: File, folder: File, name: String): File {
        val ext = if (name.endsWith(".m4a")) "m4a" else "mp4"
        val stem = name.removeSuffix(".$ext")
        val target = generateSequence(0) { it + 1 }
            .map { File(folder, if (it == 0) "$stem.$ext" else "$stem ($it).$ext") }
            .first { it.createNewFile() }
        try {
            file.copyTo(target, overwrite = true)
        } catch (e: Exception) {
            target.delete()
            throw e
        }
        return target
    }
}
