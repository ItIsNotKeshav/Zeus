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

private val mention = Regex("""@(\d{5,})""")

/**
 * WhatsApp's text: *bold*, _italic_, ~strike~, ```mono``` and tappable links.
 * `mentions` maps the number after an `@` to the name shown in its place.
 */
fun buildLinkified(
    text: String,
    linkColor: Color,
    mentions: Map<String, String> = emptyMap(),
    mentionColor: Color = linkColor,
): AnnotatedString = buildAnnotatedString {
    val tags = Tags(linkColor, mentions, mentionColor)
    var index = 0
    for (match in markup.findAll(text)) {
        appendLinks(text.substring(index, match.range.first), tags)
        val mono = match.groups[3]
        if (mono != null) {
            withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(mono.value) }
        } else {
            val style = when (match.groupValues[1]) {
                "*" -> SpanStyle(fontWeight = FontWeight.Bold)
                "_" -> SpanStyle(fontStyle = FontStyle.Italic)
                else -> SpanStyle(textDecoration = TextDecoration.LineThrough)
            }
            withStyle(style) { appendLinks(match.groupValues[2], tags) }
        }
        index = match.range.last + 1
    }
    appendLinks(text.substring(index), tags)
}

private class Tags(val linkColor: Color, val mentions: Map<String, String>, val mentionColor: Color)

private fun AnnotatedString.Builder.appendLinks(text: String, tags: Tags) {
    val linkColor = tags.linkColor
    var index = 0
    for (match in link.findAll(text)) {
        appendMentions(text.substring(index, match.range.first), tags)
        val raw = match.value.trimEnd('.', ',', ')', '!', '?')
        val url = if (raw.startsWith("www.")) "https://$raw" else raw
        withLink(
            LinkAnnotation.Url(
                url,
                TextLinkStyles(SpanStyle(color = linkColor, textDecoration = TextDecoration.Underline)),
            ),
        ) { append(raw) }
        appendMentions(match.value.removePrefix(raw), tags)
        index = match.range.last + 1
    }
    appendMentions(text.substring(index), tags)
}

private fun AnnotatedString.Builder.appendMentions(text: String, tags: Tags) {
    if (tags.mentions.isEmpty()) {
        append(text)
        return
    }
    var index = 0
    for (match in mention.findAll(text)) {
        val name = tags.mentions[match.groupValues[1]] ?: continue
        append(text.substring(index, match.range.first))
        withStyle(SpanStyle(color = tags.mentionColor, fontWeight = FontWeight.SemiBold)) { append("@$name") }
        index = match.range.last + 1
    }
    append(text.substring(index))
}
