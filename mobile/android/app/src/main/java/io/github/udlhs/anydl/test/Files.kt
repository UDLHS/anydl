package io.github.udlhs.anydl.test

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File

/** Opening and sharing what was downloaded. */
object Files {
    const val folder = "/storage/emulated/0/Download/anydl"

    fun all(job: Job): List<File> = File(job.path).let { if (it.isDirectory) inside(it) else listOf(it).filter { f -> f.isFile } }

    /** The videos and music of a download. */
    fun playable(job: Job) = all(job).filter { Type.of("file", it.name).let { t -> t == Type.Video || t == Type.Music } }

    /** What a tap does: play it the way the user likes, or open it. */
    fun tapping(context: Context, job: Job): Intent? {
        val media = if (Settings.playHere) playable(job) else emptyList()
        return if (media.isEmpty()) opening(context, job) else PlayerActivity.intent(context, media).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    fun tap(context: Context, job: Job) = go(context, tapping(context, job))

    fun playHere(context: Context, job: Job) = go(context, playable(job).takeIf { it.isNotEmpty() }?.let { PlayerActivity.intent(context, it) })

    /** Lets the user pick the app, even if one is the default. */
    fun openWith(context: Context, file: File) = go(
        context,
        Intent.createChooser(
            Intent(Intent.ACTION_VIEW).setDataAndType(link(context, file), kind(file)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), null,
        ),
    )

    private fun link(context: Context, file: File): Uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)

    private fun kind(file: File) =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"

    private fun inside(folder: File) = folder.walkTopDown().filter { it.isFile }.sortedBy { it.path }.toList()

    /** Null when the files are gone. */
    fun opening(context: Context, job: Job): Intent? {
        val file = File(job.path)
        val view = Intent(Intent.ACTION_VIEW).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        return when {
            file.isFile -> view.setDataAndType(link(context, file), kind(file))
            !file.isDirectory -> null
            job.kind == "photos" -> inside(file).firstOrNull()?.let { view.setDataAndType(link(context, it), kind(it)) }
            playable(job).size == 1 -> playable(job).single().let { view.setDataAndType(link(context, it), kind(it)) }
            else -> view.setDataAndType(folder(file), DocumentsContract.Document.MIME_TYPE_DIR)
        }
    }

    fun sharing(context: Context, job: Job): Intent? {
        val file = File(job.path)
        val files = if (file.isDirectory) inside(file) else listOf(file).filter { it.isFile }
        if (files.isEmpty()) return null
        val links = ArrayList(files.take(100).map { link(context, it) })
        val kinds = files.map(::kind).distinct()
        val send = Intent(if (links.size == 1) Intent.ACTION_SEND else Intent.ACTION_SEND_MULTIPLE)
        send.type = kinds.singleOrNull() ?: if (kinds.all { it.startsWith("image/") }) "image/*" else "*/*"
        if (links.size == 1) send.putExtra(Intent.EXTRA_STREAM, links[0]) else send.putParcelableArrayListExtra(Intent.EXTRA_STREAM, links)
        // The clip is what passes the permission on to the chosen app.
        send.clipData = ClipData.newRawUri(null, links[0]).apply { links.drop(1).forEach { addItem(ClipData.Item(it)) } }
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    /** The folder in the phone's own file manager. */
    private fun folder(folder: File): Uri = DocumentsContract.buildDocumentUri(
        "com.android.externalstorage.documents", "primary:" + folder.path.substringAfter("/storage/emulated/0/"),
    )

    fun share(context: Context, job: Job) = go(context, sharing(context, job))

    fun openFolder(context: Context, path: String) = go(
        context,
        Intent(Intent.ACTION_VIEW).setDataAndType(folder(File(path)), DocumentsContract.Document.MIME_TYPE_DIR)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
    )

    private fun go(context: Context, intent: Intent?) {
        if (intent == null) return Downloads.say("The file was moved or deleted")
        try {
            context.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            Downloads.say("No app on this phone can open it")
        }
    }
}
