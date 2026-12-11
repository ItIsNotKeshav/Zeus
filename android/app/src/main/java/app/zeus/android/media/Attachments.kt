package app.zeus.android.media

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.core.content.FileProvider
import app.zeus.core.MessageKind
import app.zeus.core.OutgoingFile
import app.zeus.core.OutgoingMedia
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Turns what the person picked into a file the engine can send. */
object Attachments {
    private const val MAX_SIDE = 1600
    private const val THUMB_SIDE = 96

    data class Prepared(val file: OutgoingFile, val kind: MessageKind)

    suspend fun prepare(context: Context, uri: Uri, caption: String?, asDocument: Boolean = false): Prepared? =
        withContext(Dispatchers.IO) {
            val resolver = context.contentResolver
            val mime = resolver.getType(uri) ?: "application/octet-stream"
            val name = displayName(context, uri)
            val dir = File(context.filesDir, "media/outgoing").apply { mkdirs() }
            when {
                !asDocument && mime.startsWith("image/") && mime != "image/gif" -> {
                    val source = ImageDecoder.createSource(resolver, uri)
                    val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                        val side = maxOf(info.size.width, info.size.height)
                        if (side > MAX_SIDE) {
                            val scale = MAX_SIDE.toFloat() / side
                            decoder.setTargetSize((info.size.width * scale).toInt(), (info.size.height * scale).toInt())
                        }
                    }
                    val file = File(dir, "${UUID.randomUUID()}.jpg")
                    file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 85, it) }
                    Prepared(
                        OutgoingFile(
                            kind = OutgoingMedia.IMAGE,
                            path = file.path,
                            mime = "image/jpeg",
                            fileName = null,
                            caption = caption,
                            thumbnail = thumbnail(bitmap),
                            width = bitmap.width.toUInt(),
                            height = bitmap.height.toUInt(),
                            seconds = 0u,
                        ),
                        MessageKind.IMAGE,
                    ).also { bitmap.recycle() }
                }
                !asDocument && mime.startsWith("video/") -> {
                    val file = File(dir, "${UUID.randomUUID()}.${extension(mime, name) ?: "mp4"}")
                    resolver.openInputStream(uri)?.use { input -> file.outputStream().use { input.copyTo(it) } }
                    val retriever = MediaMetadataRetriever()
                    var thumb: ByteArray? = null
                    var width = 0
                    var height = 0
                    var seconds = 0
                    try {
                        retriever.setDataSource(file.path)
                        seconds = (retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0).div(1000).toInt()
                        width = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
                        height = retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
                        retriever.frameAtTime?.let { frame ->
                            thumb = thumbnail(frame)
                            frame.recycle()
                        }
                    } finally {
                        retriever.release()
                    }
                    Prepared(
                        OutgoingFile(
                            kind = OutgoingMedia.VIDEO,
                            path = file.path,
                            mime = if (mime == "video/mp4") mime else "video/mp4",
                            fileName = null,
                            caption = caption,
                            thumbnail = thumb,
                            width = width.toUInt(),
                            height = height.toUInt(),
                            seconds = seconds.toUInt(),
                        ),
                        MessageKind.VIDEO,
                    )
                }
                else -> {
                    val fileName = name ?: "file.${extension(mime, null) ?: "bin"}"
                    val file = File(dir, "${UUID.randomUUID()}-${fileName.replace('/', '_')}")
                    resolver.openInputStream(uri)?.use { input -> file.outputStream().use { input.copyTo(it) } }
                        ?: return@withContext null
                    Prepared(
                        OutgoingFile(
                            kind = OutgoingMedia.DOCUMENT,
                            path = file.path,
                            mime = mime,
                            fileName = fileName,
                            caption = caption,
                            thumbnail = null,
                            width = 0u,
                            height = 0u,
                            seconds = 0u,
                        ),
                        MessageKind.DOCUMENT,
                    )
                }
            }
        }

    fun voice(path: String, seconds: Int) = Prepared(
        OutgoingFile(
            kind = OutgoingMedia.VOICE,
            path = path,
            mime = "audio/ogg; codecs=opus",
            fileName = null,
            caption = null,
            thumbnail = null,
            width = 0u,
            height = 0u,
            seconds = seconds.toUInt(),
        ),
        MessageKind.VOICE,
    )

    private fun thumbnail(bitmap: Bitmap): ByteArray {
        val scale = THUMB_SIDE.toFloat() / maxOf(bitmap.width, bitmap.height)
        val small = Bitmap.createScaledBitmap(
            bitmap,
            maxOf(1, (bitmap.width * scale).toInt()),
            maxOf(1, (bitmap.height * scale).toInt()),
            true,
        )
        return ByteArrayOutputStream().use { out ->
            small.compress(Bitmap.CompressFormat.JPEG, 70, out)
            if (small !== bitmap) small.recycle()
            out.toByteArray()
        }
    }

    private fun displayName(context: Context, uri: Uri): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) cursor.getString(0) else null
        }

    private fun extension(mime: String, name: String?): String? =
        name?.substringAfterLast('.', "")?.takeIf { it.isNotEmpty() }
            ?: MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)

    /** Opens a file in the app the system picks for it. */
    fun open(context: Context, path: String, mime: String?) {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", File(path))
        val type = mime?.substringBefore(';') ?: context.contentResolver.getType(uri) ?: "*/*"
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(uri, type)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(context, "No app here opens this file", Toast.LENGTH_SHORT).show()
        }
    }
}
