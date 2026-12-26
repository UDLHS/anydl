package io.github.udlhs.anydl.test

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import java.io.File
import java.nio.ByteBuffer

/** Joins a video and its sound into one MP4 without re-encoding. */
object Muxer {
    private class Track(val source: MediaExtractor, val index: Int)

    fun join(parts: List<String>, folder: File, name: String): File {
        folder.mkdirs()
        val working = File.createTempFile("joining", ".mp4", File(parts.first()).parentFile)
        val sources = mutableListOf<MediaExtractor>()
        try {
            val muxer = MediaMuxer(working.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            try {
                var size = 1 shl 20
                val tracks = parts.mapIndexed { i, path ->
                    val source = MediaExtractor().also(sources::add)
                    source.setDataSource(path)
                    val wanted = if (i == 0) "video/" else "audio/"
                    val at = (0 until source.trackCount).firstOrNull {
                        source.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty().startsWith(wanted)
                    } ?: error("no ${wanted.dropLast(1)} in the downloaded file")
                    val format = source.getTrackFormat(at)
                    if (format.containsKey(MediaFormat.KEY_MAX_INPUT_SIZE)) {
                        size = maxOf(size, format.getInteger(MediaFormat.KEY_MAX_INPUT_SIZE))
                    }
                    if (format.containsKey(MediaFormat.KEY_ROTATION)) {
                        muxer.setOrientationHint(format.getInteger(MediaFormat.KEY_ROTATION))
                    }
                    source.selectTrack(at)
                    Track(source, muxer.addTrack(format))
                }
                muxer.start()
                copy(tracks, muxer, ByteBuffer.allocateDirect(size))
                muxer.stop()
            } finally {
                muxer.release()
            }
            return publish(working, folder, name)
        } finally {
            sources.forEach { it.release() }
            working.delete()
        }
    }

    /** Always writes the earlier sample next, so players can stream the file. */
    private fun copy(tracks: List<Track>, muxer: MediaMuxer, buffer: ByteBuffer) {
        val info = MediaCodec.BufferInfo()
        while (true) {
            val next = tracks.filter { it.source.sampleTime >= 0 }.minByOrNull { it.source.sampleTime } ?: return
            val size = next.source.readSampleData(buffer, 0)
            if (size < 0) return
            val key = next.source.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0
            info.set(0, size, next.source.sampleTime, if (key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
            muxer.writeSampleData(next.index, buffer, info)
            next.source.advance()
        }
    }

    /** Copies to a free name: "clip.mp4", "clip (1).mp4", and so on. */
    private fun publish(file: File, folder: File, name: String): File {
        val stem = name.removeSuffix(".mp4")
        val target = generateSequence(0) { it + 1 }
            .map { File(folder, if (it == 0) "$stem.mp4" else "$stem ($it).mp4") }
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
