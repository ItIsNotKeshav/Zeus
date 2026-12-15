package app.zeus.android.ui.chat

import android.graphics.BitmapFactory
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Reply
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Block
import androidx.compose.material.icons.automirrored.rounded.Forward
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.data.MessageEntity
import app.zeus.android.data.ReactionEntity
import app.zeus.android.engine.Engine
import app.zeus.android.media.Attachments
import app.zeus.android.media.VoicePlayer
import app.zeus.android.notify.Notifier
import app.zeus.android.ui.common.StatusTick
import app.zeus.android.ui.common.clockTime
import app.zeus.android.ui.common.duration
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.MessageKind
import coil3.compose.AsyncImage
import java.io.File
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** Where a bubble sits in a run of messages from the same person. */
data class RunPlace(val first: Boolean, val last: Boolean)

@OptIn(ExperimentalFoundationApi::class)

/** How wide a bubble may grow: about three quarters of the chat, 300 dp on a phone. */
val LocalBubbleMax = androidx.compose.runtime.staticCompositionLocalOf { 300.dp }

/** Names of people by id, so a mention shows "@Asha" and not her number. */
val LocalNames = androidx.compose.runtime.compositionLocalOf<Map<String, String>> { emptyMap() }

/** The message to light up briefly, after a search or a tap on a pin. */
val LocalHighlight = androidx.compose.runtime.compositionLocalOf<String?> { null }

@Composable
fun Bubble(
    message: MessageEntity,
    place: RunPlace,
    group: Boolean,
    senderName: String?,
    quoted: MessageEntity?,
    quotedName: String?,
    reactions: List<ReactionEntity>,
    engine: Engine,
    onLongPress: () -> Unit,
    onReply: () -> Unit,
    onOpenImage: (String) -> Unit,
) {
    val colors = Zeus.colors
    val kind = MessageKind.entries[message.kind]
    val out = message.fromMe
    val big = Radius.bubble
    val join = Radius.bubbleJoin
    // Corners that meet a neighbour in the same run are tight, as on desktop.
    val shape = if (out) {
        RoundedCornerShape(big, if (place.first) big else join, if (place.last) big else join, big)
    } else {
        RoundedCornerShape(if (place.first) big else join, big, big, if (place.last) big else join)
    }
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val drag = remember { Animatable(0f) }
    val threshold = with(LocalDensity.current) { 64.dp.toPx() }
    val sticker = kind == MessageKind.STICKER
    val bare = sticker
    val lit by androidx.compose.animation.core.animateFloatAsState(
        if (LocalHighlight.current == message.id) 1f else 0f,
        Motion.panel(),
        label = "highlight",
    )
    Box(
        Modifier
            .fillMaxWidth()
            .padding(top = if (place.first) 6.dp else 1.5.dp)
            .pointerInput(message.id) {
                var fired = false
                detectHorizontalDragGestures(
                    onDragStart = { fired = false },
                    onDragEnd = {
                        scope.launch { drag.animateTo(0f, spring(dampingRatio = Spring.DampingRatioMediumBouncy)) }
                    },
                    onDragCancel = { scope.launch { drag.animateTo(0f, spring()) } },
                ) { change, amount ->
                    val next = (drag.value + amount * 0.6f).coerceIn(0f, threshold * 1.3f)
                    scope.launch { drag.snapTo(next) }
                    if (!fired && next >= threshold) {
                        fired = true
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        onReply()
                    }
                    change.consume()
                }
            },
    ) {
        // The reply arrow that grows as the bubble is pulled.
        Icon(
            Icons.AutoMirrored.Rounded.Reply,
            null,
            tint = colors.secondary,
            modifier = Modifier
                .align(Alignment.CenterStart)
                .padding(start = 12.dp)
                .alpha((drag.value / threshold).coerceIn(0f, 1f))
                .size(22.dp),
        )
        Column(
            Modifier
                .offset { IntOffset(drag.value.roundToInt(), 0) }
                .fillMaxWidth()
                .padding(horizontal = 10.dp),
            horizontalAlignment = if (out) Alignment.End else Alignment.Start,
        ) {
            Column(
                Modifier
                    .widthIn(max = LocalBubbleMax.current)
                    .then(if (bare) Modifier else Modifier.clip(shape).background(if (out) colors.bubbleOut else colors.bubbleIn))
                    .then(if (lit > 0f) Modifier.background(colors.accent.copy(alpha = 0.25f * lit)) else Modifier)
                    .combinedClickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = {},
                        onLongClick = {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            onLongPress()
                        },
                    ),
            ) {
                if (group && !out && place.first && senderName != null && !bare) {
                    Text(
                        senderName,
                        color = Color(Notifier.avatarColor(message.sender)).copy(alpha = 1f),
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 7.dp),
                    )
                }
                if (message.forwarded && !bare) {
                    Row(
                        Modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.AutoMirrored.Rounded.Forward, null, tint = colors.dim, modifier = Modifier.size(14.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Forwarded", color = colors.dim, fontSize = 12.sp, fontStyle = FontStyle.Italic)
                    }
                }
                if (quoted != null || message.quotedId != null) {
                    QuotedBlock(quoted, quotedName, out)
                }
                if (message.linkUrl != null && (message.linkTitle != null || message.thumbnail != null)) {
                    LinkCard(message, out)
                }
                Content(message, kind, out, engine, onOpenImage)
            }
            if (reactions.isNotEmpty()) {
                Reactions(reactions, Modifier.padding(horizontal = 8.dp).offset(y = (-4).dp))
            }
        }
    }
}

@Composable
private fun QuotedBlock(quoted: MessageEntity?, name: String?, out: Boolean) {
    val colors = Zeus.colors
    Row(
        Modifier
            .padding(start = 6.dp, end = 6.dp, top = 6.dp)
            .clip(RoundedCornerShape(Radius.small))
            .background(colors.tintField)
            .heightIn(min = 40.dp),
    ) {
        Box(Modifier.width(3.dp).height(44.dp).background(if (out) colors.text.copy(alpha = 0.5f) else colors.accent))
        Column(Modifier.padding(horizontal = 9.dp, vertical = 6.dp)) {
            Text(
                name ?: "Message",
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                color = colors.text,
                maxLines = 1,
            )
            Text(
                quoted?.let { Engine.previewText(it) } ?: "Original message not loaded",
                fontSize = 13.sp,
                color = colors.secondary,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ColumnScope.Content(
    message: MessageEntity,
    kind: MessageKind,
    out: Boolean,
    engine: Engine,
    onOpenImage: (String) -> Unit,
) {
    val colors = Zeus.colors
    val context = LocalContext.current
    when (kind) {
        MessageKind.IMAGE, MessageKind.VIDEO, MessageKind.GIF -> {
            val ratio = if (message.width > 0 && message.height > 0) {
                (message.width.toFloat() / message.height).coerceIn(0.6f, 1.8f)
            } else {
                1.3f
            }
            val path = message.localPath?.takeIf { File(it).exists() }
            Box(
                Modifier
                    .padding(3.dp)
                    .width(260.dp)
                    .aspectRatio(ratio)
                    .clip(RoundedCornerShape(Radius.bubble - 3.dp))
                    .background(colors.surface)
                    .pressable {
                        when {
                            path == null -> engine.download(message)
                            kind == MessageKind.IMAGE -> onOpenImage(path)
                            else -> Attachments.open(context, path, message.mime ?: "video/mp4")
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                val thumb = remember(message.thumbnail) {
                    message.thumbnail?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }
                }
                if (thumb != null) {
                    Image(
                        thumb,
                        null,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.matchParentSize().blur(if (path == null && kind == MessageKind.IMAGE) 8.dp else 0.dp),
                    )
                }
                if (path != null && kind == MessageKind.IMAGE) {
                    AsyncImage(
                        model = File(path),
                        contentDescription = message.text,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.matchParentSize(),
                    )
                }
                if (kind != MessageKind.IMAGE || path == null) {
                    MediaBadge(
                        icon = if (path == null) Icons.Rounded.Download else Icons.Rounded.PlayArrow,
                        busy = path == null && engine.isDownloading(message),
                    )
                }
                if (kind != MessageKind.IMAGE && message.seconds > 0) {
                    Text(
                        if (kind == MessageKind.GIF) "GIF" else duration(message.seconds),
                        color = Color.White,
                        fontSize = 12.sp,
                        modifier = Modifier
                            .align(Alignment.BottomStart)
                            .padding(8.dp)
                            .clip(Radius.pill)
                            .background(Color.Black.copy(alpha = 0.45f))
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                    )
                }
                if (message.text.isNullOrEmpty()) {
                    Footer(
                        message,
                        onMedia = true,
                        modifier = Modifier
                            .align(Alignment.BottomEnd)
                            .padding(6.dp)
                            .clip(Radius.pill)
                            .background(Color.Black.copy(alpha = 0.45f))
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                    )
                }
            }
            message.text?.takeIf { it.isNotEmpty() }?.let { TextBody(it, message) }
        }
        MessageKind.STICKER -> {
            val path = message.localPath?.takeIf { File(it).exists() }
            Box(Modifier.size(150.dp), contentAlignment = Alignment.Center) {
                if (path != null) {
                    AsyncImage(model = File(path), contentDescription = "Sticker", modifier = Modifier.size(150.dp))
                } else {
                    Box(Modifier.size(120.dp).clip(RoundedCornerShape(Radius.card)).background(colors.surface).pressable { engine.download(message) })
                }
                Footer(
                    message,
                    onMedia = true,
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .clip(Radius.pill)
                        .background(Color.Black.copy(alpha = 0.45f))
                        .padding(horizontal = 7.dp, vertical = 2.dp),
                )
            }
        }
        MessageKind.VOICE, MessageKind.AUDIO -> VoiceBody(message, engine)
        MessageKind.DOCUMENT -> {
            val path = message.localPath?.takeIf { File(it).exists() }
            Row(
                Modifier
                    .padding(6.dp)
                    .widthIn(min = 220.dp)
                    .clip(RoundedCornerShape(Radius.control))
                    .background(colors.tintField)
                    .pressable {
                        if (path == null) engine.download(message) else Attachments.open(context, path, message.mime)
                    }
                    .padding(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Rounded.Description, null, tint = colors.text, modifier = Modifier.size(30.dp))
                Spacer(Modifier.width(10.dp))
                Column(Modifier.weight(1f, fill = false)) {
                    Text(message.fileName ?: "Document", color = colors.text, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(
                        (message.mime?.substringAfter('/')?.uppercase() ?: "FILE") + if (path == null) " · Tap to download" else "",
                        color = colors.secondary,
                        fontSize = 12.sp,
                    )
                }
                if (path == null) {
                    Spacer(Modifier.width(8.dp))
                    if (engine.isDownloading(message)) {
                        CircularProgressIndicator(Modifier.size(20.dp), color = colors.text, strokeWidth = 2.dp)
                    } else {
                        Icon(Icons.Rounded.Download, null, tint = colors.secondary)
                    }
                }
            }
            message.text?.takeIf { it.isNotEmpty() }?.let { TextBody(it, message) } ?: Footer(
                message,
                onMedia = false,
                modifier = Modifier.align(Alignment.End).padding(end = 10.dp, bottom = 6.dp),
            )
        }
        MessageKind.DELETED -> Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Rounded.Block, null, tint = colors.dim, modifier = Modifier.size(16.dp))
            Spacer(Modifier.width(6.dp))
            Text("This message was deleted", color = colors.dim, fontStyle = FontStyle.Italic)
            Spacer(Modifier.width(8.dp))
            Footer(message, onMedia = false)
        }
        MessageKind.UNSUPPORTED -> TextBody("This kind of message isn't shown in Zeus yet. Open it on your phone.", message, dim = true)
        MessageKind.LOCATION -> {
            val thumb = remember(message.thumbnail) {
                message.thumbnail?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }
            }
            if (thumb != null) {
                Image(thumb, null, contentScale = ContentScale.Crop, modifier = Modifier.padding(3.dp).width(240.dp).height(130.dp).clip(RoundedCornerShape(Radius.bubble - 3.dp)))
            }
            TextBody("📍 " + (message.text ?: "Location"), message)
        }
        MessageKind.CONTACT -> TextBody("👤 " + (message.text ?: "Contact"), message)
        MessageKind.POLL -> TextBody("📊 " + (message.text ?: "Poll"), message)
        MessageKind.TEXT -> TextBody(message.text.orEmpty(), message)
    }
}

@Composable
private fun MediaBadge(icon: androidx.compose.ui.graphics.vector.ImageVector, busy: Boolean) {
    Box(
        Modifier.size(48.dp).clip(Radius.pill).background(Color.Black.copy(alpha = 0.5f)),
        contentAlignment = Alignment.Center,
    ) {
        if (busy) {
            CircularProgressIndicator(Modifier.size(24.dp), color = Color.White, strokeWidth = 2.dp)
        } else {
            Icon(icon, null, tint = Color.White, modifier = Modifier.size(28.dp))
        }
    }
}

/** Text with the time tucked into its last line, like every good messenger. */
@Composable
private fun TextBody(text: String, message: MessageEntity, dim: Boolean = false) {
    val colors = Zeus.colors
    val names = LocalNames.current
    val mentions = remember(message.mentions, names) {
        message.mentionList().associate { (user, id) -> user to (names[id] ?: app.zeus.android.data.formatId(id)) }
    }
    Box(Modifier.padding(start = 12.dp, end = 10.dp, top = 7.dp, bottom = 6.dp)) {
        Text(
            buildLinkified(text, colors.link, mentions, colors.accent) + androidx.compose.ui.text.AnnotatedString(footerSpacer(message)),
            color = if (dim) colors.dim else colors.text,
            fontSize = 16.sp,
            lineHeight = 21.sp,
            fontStyle = if (dim) FontStyle.Italic else FontStyle.Normal,
        )
        Footer(message, onMedia = false, modifier = Modifier.align(Alignment.BottomEnd).offset(y = 2.dp))
    }
}

/** Invisible room at the end of the text for the time and ticks. */
private fun footerSpacer(message: MessageEntity): String {
    val base = if (message.fromMe) "         " else "       "
    return if (message.edited) base + "    " else base
}

@Composable
private fun Footer(message: MessageEntity, onMedia: Boolean, modifier: Modifier = Modifier) {
    val colors = Zeus.colors
    val tint = if (onMedia) Color.White.copy(alpha = 0.9f) else colors.dim
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        if (message.starred) Icon(Icons.Rounded.Star, "Starred", tint = tint, modifier = Modifier.size(12.dp))
        if (message.edited) Text("edited", fontSize = 11.sp, color = tint)
        Text(clockTime(message.timestamp), fontSize = 11.sp, color = tint)
        if (message.fromMe) StatusTick(message.status, tint)
    }
}

@Composable
private fun VoiceBody(message: MessageEntity, engine: Engine) {
    val colors = Zeus.colors
    val state by VoicePlayer.state.collectAsStateWithLifecycle()
    val key = "${message.chat}/${message.id}"
    val mine = state?.takeIf { it.key == key }
    val path = message.localPath?.takeIf { File(it).exists() }
    Column(Modifier.padding(start = 8.dp, end = 10.dp, top = 8.dp, bottom = 6.dp).width(240.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(40.dp)
                    .clip(Radius.pill)
                    .background(colors.tintSelected)
                    .pressable {
                        if (path == null) engine.download(message) else VoicePlayer.toggle(key, path)
                    },
                contentAlignment = Alignment.Center,
            ) {
                when {
                    path == null && engine.isDownloading(message) ->
                        CircularProgressIndicator(Modifier.size(20.dp), color = colors.text, strokeWidth = 2.dp)
                    path == null -> Icon(Icons.Rounded.Download, "Download", tint = colors.text)
                    mine?.playing == true -> Icon(Icons.Rounded.Pause, "Pause", tint = colors.text)
                    else -> Icon(Icons.Rounded.PlayArrow, "Play", tint = colors.text)
                }
            }
            Spacer(Modifier.width(10.dp))
            val progress = mine?.let { if (it.duration > 0) it.position.toFloat() / it.duration else 0f } ?: 0f
            Waveform(seed = message.id, progress = progress, modifier = Modifier.weight(1f).height(28.dp)) { fraction ->
                VoicePlayer.seek(key, fraction)
            }
        }
        Row(Modifier.fillMaxWidth().padding(start = 50.dp, top = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                duration(mine?.let { it.position / 1000 } ?: message.seconds),
                fontSize = 11.sp,
                color = colors.dim,
                modifier = Modifier.weight(1f),
            )
            Footer(message, onMedia = false)
        }
    }
}

@Composable
private fun Waveform(seed: String, progress: Float, modifier: Modifier, onSeek: (Float) -> Unit) {
    val colors = Zeus.colors
    // WhatsApp sends no waveform we keep yet; draw a steady one per message.
    val bars = remember(seed) {
        val random = java.util.Random(seed.hashCode().toLong())
        List(36) { 0.25f + random.nextFloat() * 0.75f }
    }
    androidx.compose.foundation.Canvas(
        modifier.pointerInput(seed) {
            detectTapGestures { offset -> onSeek(offset.x / size.width) }
        },
    ) {
        val gap = 2.dp.toPx()
        val width = (size.width - gap * (bars.size - 1)) / bars.size
        bars.forEachIndexed { index, height ->
            val x = index * (width + gap)
            val h = size.height * height
            val played = index.toFloat() / bars.size < progress
            drawRoundRect(
                color = if (played) colors.text else colors.text.copy(alpha = 0.35f),
                topLeft = androidx.compose.ui.geometry.Offset(x, (size.height - h) / 2),
                size = androidx.compose.ui.geometry.Size(width, h),
                cornerRadius = androidx.compose.ui.geometry.CornerRadius(width / 2),
            )
        }
    }
}

@Composable
private fun Reactions(reactions: List<ReactionEntity>, modifier: Modifier) {
    val colors = Zeus.colors
    val counts = remember(reactions) { reactions.groupingBy { it.emoji }.eachCount().entries.sortedByDescending { it.value } }
    Row(
        modifier
            .clip(Radius.pill)
            .background(colors.surface)
            .padding(horizontal = 7.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        counts.take(3).forEach { Text(it.key, fontSize = 14.sp) }
        if (reactions.size > 1) {
            Spacer(Modifier.width(3.dp))
            Text(reactions.size.toString(), fontSize = 12.sp, color = colors.secondary)
        }
    }
}

/** The page a link points to, as the sender's phone saw it. */
@Composable
private fun LinkCard(message: MessageEntity, out: Boolean) {
    val colors = Zeus.colors
    val context = LocalContext.current
    val thumb = remember(message.id, message.thumbnail) {
        message.thumbnail?.let { runCatching { android.graphics.BitmapFactory.decodeByteArray(it, 0, it.size) }.getOrNull() }
    }
    Row(
        Modifier
            .padding(start = 4.dp, end = 4.dp, top = 4.dp)
            .fillMaxWidth()
            .clip(RoundedCornerShape(Radius.bubble - 4.dp))
            .background(if (out) Color.Black.copy(alpha = 0.10f) else colors.surface)
            .pressable {
                val url = message.linkUrl ?: return@pressable
                val target = if (url.startsWith("http")) url else "https://$url"
                runCatching {
                    context.startActivity(
                        android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(target))
                            .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK),
                    )
                }
            },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (thumb != null) {
            androidx.compose.foundation.Image(
                thumb.asImageBitmap(),
                null,
                contentScale = androidx.compose.ui.layout.ContentScale.Crop,
                modifier = Modifier.size(64.dp),
            )
        }
        Column(Modifier.weight(1f).padding(horizontal = 10.dp, vertical = 8.dp)) {
            message.linkTitle?.let {
                Text(it, color = colors.text, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            message.linkDescription?.let {
                Text(it, color = colors.secondary, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Text(
                message.linkUrl.orEmpty().substringAfter("://").substringBefore('/'),
                color = colors.dim,
                fontSize = 11.sp,
                maxLines = 1,
            )
        }
    }
}
