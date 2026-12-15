package app.zeus.android.engine

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.text.Html
import app.zeus.android.diag.Logs
import app.zeus.core.OutgoingPreview
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.URI
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Reads a link's page for the preview card a sent message carries, the way
 * desktop Zeus does: the page's Open Graph title, description and picture,
 * within five seconds, from public addresses only.
 */
object LinkPreviews {
    private const val TAG = "LinkPreview"
    private const val PAGE_LIMIT = 512 * 1024
    private const val IMAGE_LIMIT = 2 * 1024 * 1024
    private const val THUMB_SIDE = 300

    private val urlPattern = Regex("""(https?://[^\s]+|www\.[^\s]+)""")
    private val metaTag = Regex("""<meta\s[^>]*>""", RegexOption.IGNORE_CASE)
    private val attribute = Regex("""([a-zA-Z:_-]+)\s*=\s*("([^"]*)"|'([^']*)')""")
    private val titleTag = Regex("""<title[^>]*>([\s\S]*?)</title>""", RegexOption.IGNORE_CASE)

    /** The first link in `text`, as it is written there. */
    fun firstLink(text: String): String? =
        urlPattern.find(text)?.value?.trimEnd('.', ',', ')', '!', '?', '"', '\'')

    /** The card for `link`, or null when the page has nothing to show or takes too long. */
    suspend fun fetch(link: String): OutgoingPreview? = withContext(Dispatchers.IO) {
        withTimeoutOrNull(5_000) {
            runCatching { read(link) }
                .onFailure { Logs.d(TAG, "no preview: ${it.javaClass.simpleName}") }
                .getOrNull()
        }
    }

    private fun read(link: String): OutgoingPreview? {
        val address = if (link.startsWith("www.")) "https://$link" else link
        val uri = URI(address)
        val host = uri.host?.lowercase() ?: return null
        val youtube = youtubeId(uri)
        val instagram = host == "instagram.com" || host.endsWith(".instagram.com")
        val agent = if (instagram) "WhatsApp/2.24.24.80 W" else "Mozilla/5.0 (Linux; Android) Zeus"
        val html = download(address, PAGE_LIMIT, agent)?.toString(Charsets.UTF_8) ?: return null
        val metas = HashMap<String, String>()
        for (tag in metaTag.findAll(html)) {
            var key: String? = null
            var content: String? = null
            for (attr in attribute.findAll(tag.value)) {
                val name = attr.groupValues[1].lowercase()
                val value = attr.groups[3]?.value ?: attr.groups[4]?.value ?: ""
                when (name) {
                    "property", "name" -> key = value.lowercase()
                    "content" -> content = value
                }
            }
            if (key != null && content != null) metas.putIfAbsent(key, decode(content))
        }
        val title = metas["og:title"] ?: metas["twitter:title"]
            ?: titleTag.find(html)?.groupValues?.get(1)?.let { decode(it) }
        val description = metas["og:description"] ?: metas["twitter:description"] ?: metas["description"]
        val image = youtube?.let { "https://img.youtube.com/vi/$it/hqdefault.jpg" }
            ?: metas["og:image"] ?: metas["twitter:image"]
        if (title.isNullOrBlank() && description.isNullOrBlank()) return null
        val thumb = image?.let { runCatching { thumbnail(URL(URL(address), it).toString(), agent) }.getOrNull() }
        return OutgoingPreview(
            url = link,
            title = title?.trim()?.take(300),
            description = description?.trim()?.take(500),
            thumbnail = thumb?.bytes,
            thumbnailWidth = (thumb?.width ?: 0).toUInt(),
            thumbnailHeight = (thumb?.height ?: 0).toUInt(),
        )
    }

    private fun decode(text: String): String =
        Html.fromHtml(text, Html.FROM_HTML_MODE_LEGACY).toString().trim()

    private fun youtubeId(uri: URI): String? {
        val host = uri.host?.lowercase() ?: return null
        val path = uri.path.orEmpty()
        val id = when {
            host == "youtu.be" -> path.trim('/').substringBefore('/')
            host.endsWith("youtube.com") && path.startsWith("/watch") ->
                uri.rawQuery.orEmpty().split('&').firstOrNull { it.startsWith("v=") }?.removePrefix("v=")
            host.endsWith("youtube.com") && (path.startsWith("/shorts/") || path.startsWith("/live/")) ->
                path.split('/').getOrNull(2)
            else -> null
        }
        return id?.takeIf { it.matches(Regex("[A-Za-z0-9_-]{6,20}")) }
    }

    private class Thumb(val bytes: ByteArray, val width: Int, val height: Int)

    private fun thumbnail(address: String, agent: String): Thumb? {
        val bytes = download(address, IMAGE_LIMIT, agent) ?: return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= THUMB_SIDE && bounds.outHeight / (sample * 2) >= THUMB_SIDE) sample *= 2
        val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
            ?: return null
        val scale = THUMB_SIDE.toFloat() / maxOf(decoded.width, decoded.height)
        val bitmap = if (scale < 1f) {
            Bitmap.createScaledBitmap(decoded, (decoded.width * scale).toInt().coerceAtLeast(1), (decoded.height * scale).toInt().coerceAtLeast(1), true)
        } else {
            decoded
        }
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.JPEG, 70, out)
        return Thumb(out.toByteArray(), bitmap.width, bitmap.height)
    }

    /** Fetches up to `limit` bytes, following redirects only to public hosts. */
    private fun download(start: String, limit: Int, agent: String): ByteArray? {
        var address = start
        repeat(5) {
            val url = URL(address)
            if (url.protocol != "https" && url.protocol != "http") return null
            if (!isPublic(url.host)) return null
            val connection = (url.openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = false
                connectTimeout = 4_000
                readTimeout = 4_000
                setRequestProperty("User-Agent", agent)
                setRequestProperty("Accept-Language", "en")
            }
            try {
                val code = connection.responseCode
                if (code in 300..399) {
                    address = URL(url, connection.getHeaderField("Location") ?: return null).toString()
                    return@repeat
                }
                if (code !in 200..299) return null
                return connection.inputStream.use { it.readAtMost(limit) }
            } finally {
                connection.disconnect()
            }
        }
        return null
    }

    private fun InputStream.readAtMost(limit: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(16 * 1024)
        while (out.size() < limit) {
            val read = read(buffer, 0, minOf(buffer.size, limit - out.size()))
            if (read < 0) break
            out.write(buffer, 0, read)
        }
        return out.toByteArray()
    }

    /** No previews from this phone's own network or the device itself. */
    private fun isPublic(host: String): Boolean = runCatching {
        InetAddress.getAllByName(host).all { address ->
            !address.isLoopbackAddress && !address.isSiteLocalAddress && !address.isLinkLocalAddress &&
                !address.isAnyLocalAddress && !address.isMulticastAddress &&
                // IPv6 unique local addresses (fc00::/7).
                !(address.address.size == 16 && (address.address[0].toInt() and 0xfe) == 0xfc)
        }
    }.getOrDefault(false)
}
