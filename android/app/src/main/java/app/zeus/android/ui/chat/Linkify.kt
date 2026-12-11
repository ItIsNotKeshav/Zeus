package app.zeus.android.ui.chat

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle

private val link = Regex("""(https?://[^\s]+|www\.[^\s]+)""")
private val markup = Regex("""(?<![\w*_~`])([*_~])(?=\S)(.+?)(?<=\S)\1(?![\w*_~`])|```([\s\S]+?)```""")

/**
 * WhatsApp's text: *bold*, _italic_, ~strike~, ```mono``` and tappable links.
 */
fun buildLinkified(text: String, linkColor: Color): AnnotatedString = buildAnnotatedString {
    var index = 0
    for (match in markup.findAll(text)) {
        appendLinks(text.substring(index, match.range.first), linkColor)
        val mono = match.groups[3]
        if (mono != null) {
            withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(mono.value) }
        } else {
            val style = when (match.groupValues[1]) {
                "*" -> SpanStyle(fontWeight = FontWeight.Bold)
                "_" -> SpanStyle(fontStyle = FontStyle.Italic)
                else -> SpanStyle(textDecoration = TextDecoration.LineThrough)
            }
            withStyle(style) { appendLinks(match.groupValues[2], linkColor) }
        }
        index = match.range.last + 1
    }
    appendLinks(text.substring(index), linkColor)
}

private fun AnnotatedString.Builder.appendLinks(text: String, linkColor: Color) {
    var index = 0
    for (match in link.findAll(text)) {
        append(text.substring(index, match.range.first))
        val raw = match.value.trimEnd('.', ',', ')', '!', '?')
        val url = if (raw.startsWith("www.")) "https://$raw" else raw
        withLink(
            LinkAnnotation.Url(
                url,
                TextLinkStyles(SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline)),
            ),
        ) { append(raw) }
        append(match.value.removePrefix(raw))
        index = match.range.last + 1
    }
    append(text.substring(index))
}
