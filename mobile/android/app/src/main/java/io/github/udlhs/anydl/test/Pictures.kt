package io.github.udlhs.anydl.test

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.ThumbnailUtils
import android.util.LruCache
import android.util.Size
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

/** Small pictures of videos and posts. */
object Pictures {
    lateinit var folder: File
    private const val SIDE = 480
    private const val MOST = 12 shl 20
    private val recent = object : LruCache<String, Bitmap>(24 shl 20) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }
    private val turns = Semaphore(4)

    fun ready(link: String): Bitmap? = recent[link]

    /** From the web. Null when it can't be had: a coloured tile is shown instead. */
    suspend fun fetch(link: String): Bitmap? = recent[link] ?: withContext(Dispatchers.IO) {
        turns.withPermit {
            runCatching {
                val web = URL(link).openConnection() as HttpURLConnection
                web.connectTimeout = 15_000
                web.readTimeout = 15_000
                web.setRequestProperty("User-Agent", "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36")
                try {
                    val data = ByteArrayOutputStream()
                    web.inputStream.use { from ->
                        val buffer = ByteArray(16 shl 10)
                        while (true) {
                            val n = from.read(buffer)
                            if (n < 0) break
                            data.write(buffer, 0, n)
                            check(data.size() <= MOST)
                        }
                    }
                    small(data.toByteArray())
                } finally {
                    web.disconnect()
                }
            }.getOrNull()?.also { recent.put(link, it) }
        }
    }

    private fun small(data: ByteArray): Bitmap? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(data, 0, data.size, size)
        var less = 1
        while (minOf(size.outWidth, size.outHeight) / (less * 2) >= SIDE) less *= 2
        return BitmapFactory.decodeByteArray(data, 0, data.size, BitmapFactory.Options().apply { inSampleSize = less })
    }

    private fun file(id: Long) = File(folder, "$id.jpg")

    /** Remembers the picture of a download, for when it is offline. */
    suspend fun keep(id: Long, link: String) {
        val picture = fetch(link) ?: return
        withContext(Dispatchers.IO) {
            runCatching { file(id).outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 85, it) } }
        }
        recent.put("job:$id", picture)
    }

    suspend fun of(job: Job): Bitmap? = recent["job:${job.id}"] ?: withContext(Dispatchers.IO) {
        val saved = file(job.id).takeIf { it.exists() }?.let { BitmapFactory.decodeFile(it.path) }
        (saved ?: if (job.state == "done") made(job) else null)?.also { recent.put("job:${job.id}", it) }
    }

    /** From the finished file itself, for links that came without a picture. */
    private fun made(job: Job): Bitmap? = runCatching {
        val path = File(job.path)
        val file = if (path.isDirectory && job.kind == "photos") path.listFiles().orEmpty().filter { it.isFile }.minBy { it.name } else path
        val size = Size(SIDE, SIDE)
        val picture = when (if (file.isFile) Type.of("file", file.name) else null) {
            Type.Video -> ThumbnailUtils.createVideoThumbnail(file, size, null)
            Type.Picture -> ThumbnailUtils.createImageThumbnail(file, size, null)
            else -> return@runCatching null
        }
        file(job.id).outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 85, it) }
        picture
    }.getOrNull()

    fun readyOf(id: Long): Bitmap? = recent["job:$id"]

    fun forget(id: Long) {
        recent.remove("job:$id")
        file(id).delete()
    }
}
