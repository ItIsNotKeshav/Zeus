package app.zeus.android.ui.chat

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.ZeusApp
import app.zeus.android.data.MemberRow
import app.zeus.android.data.MessageEntity
import app.zeus.android.data.Status
import app.zeus.android.data.formatId
import app.zeus.android.engine.Engine
import app.zeus.android.engine.Older
import app.zeus.android.ui.common.Avatar
import app.zeus.android.ui.common.GlyphButton
import app.zeus.android.ui.common.clockTime
import app.zeus.android.ui.common.dayLabel
import app.zeus.android.ui.common.glass
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.OutgoingPreview
import dev.chrisbanes.haze.HazeState

/** WhatsApp lets you forward one message to up to five chats at once. */
private const val FORWARD_MAX = 5

/** The pinned message under the header; tapping it jumps there. */
@Composable
fun PinnedBanner(message: MessageEntity, count: Int, haze: HazeState, modifier: Modifier, onClick: () -> Unit) {
    val colors = Zeus.colors
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp)
            .glass(haze, Radius.menu)
            .pressable(onClick)
            .padding(horizontal = 14.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Rounded.PushPin, null, tint = colors.secondary, modifier = Modifier.size(16.dp))
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(
                if (count > 1) "Pinned message · $count" else "Pinned message",
                color = colors.accent,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                Engine.previewText(message),
                color = colors.text,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Find in this chat: the words, how many matches, and up and down between them. */
@Composable
fun SearchBar(
    query: String,
    onQuery: (String) -> Unit,
    found: Int,
    at: Int,
    onOlder: () -> Unit,
    onNewer: () -> Unit,
    onClose: () -> Unit,
    haze: HazeState,
    modifier: Modifier,
) {
    val colors = Zeus.colors
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    Row(
        modifier
            .statusBarsPadding()
            .padding(horizontal = 10.dp, vertical = 6.dp)
            .fillMaxWidth()
            .glass(haze, Radius.panel)
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlyphButton(Icons.AutoMirrored.Rounded.ArrowBack, "Close search", onClick = onClose)
        BasicTextField(
            value = query,
            onValueChange = onQuery,
            singleLine = true,
            textStyle = TextStyle(color = colors.text, fontSize = 16.sp),
            cursorBrush = SolidColor(colors.text),
            modifier = Modifier.weight(1f).focusRequester(focus).padding(vertical = 10.dp),
            decorationBox = { inner ->
                if (query.isEmpty()) Text("Search this chat", color = colors.dim, fontSize = 16.sp)
                inner()
            },
        )
        if (query.isNotBlank()) {
            Text(
                if (found == 0) "No results" else "${at + 1} of $found",
                color = colors.secondary,
                fontSize = 13.sp,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
        GlyphButton(Icons.Rounded.KeyboardArrowUp, "Older match", tint = if (found > at + 1) colors.text else colors.dim, onClick = onOlder)
        GlyphButton(Icons.Rounded.KeyboardArrowDown, "Newer match", tint = if (at > 0) colors.text else colors.dim, onClick = onNewer)
    }
    BackHandler(onBack = onClose)
}

/** Escapes `%`, `_` and `\` so a search finds them as typed. */
fun likeEscape(text: String): String =
    text.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")

/** The row at the very top of a chat: asks the phone for older messages. */
@Composable
fun OlderRow(state: Older?, onLoad: () -> Unit) {
    val colors = Zeus.colors
    Box(Modifier.fillMaxWidth().padding(vertical = 12.dp), contentAlignment = Alignment.Center) {
        when {
            state == Older.Loading -> Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(16.dp), color = colors.secondary, strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Text("Getting older messages from your phone…", color = colors.secondary, fontSize = 13.sp)
            }
            state is Older.Done && !state.more -> Text(
                "No older messages on your phone",
                color = colors.dim,
                fontSize = 12.sp,
            )
            else -> Text(
                "Load older messages from your phone",
                color = colors.text,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                modifier = Modifier
                    .clip(Radius.pill)
                    .background(colors.surface)
                    .pressable(onLoad)
                    .padding(horizontal = 14.dp, vertical = 7.dp),
            )
        }
    }
}

/** Pick up to five chats to forward a message to. */
@Composable
fun ForwardPicker(app: ZeusApp, visible: Boolean, onDismiss: () -> Unit, onSend: (List<String>) -> Unit) {
    val colors = Zeus.colors
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(Motion.quick()) + slideInVertically(Motion.panel()) { it / 6 },
        exit = fadeOut(Motion.closing(Motion.PANEL)) + slideOutVertically(Motion.closing(Motion.PANEL)) { it / 6 },
    ) {
        val chats by app.db.chats().chats().collectAsStateWithLifecycle(emptyList())
        var query by remember { mutableStateOf("") }
        val picked = remember { mutableStateListOf<String>() }
        val shown = remember(chats, query) {
            chats.filter { query.isBlank() || it.title.contains(query, ignoreCase = true) }
        }
        Box(
            Modifier.fillMaxSize().background(colors.window),
            contentAlignment = Alignment.TopCenter,
        ) {
            Column(Modifier.widthIn(max = 640.dp).fillMaxSize().statusBarsPadding()) {
                Row(Modifier.padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    GlyphButton(Icons.Rounded.Close, "Cancel", onClick = {
                        picked.clear()
                        onDismiss()
                    })
                    Text("Forward to…", color = colors.text, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                    Text("${picked.size}/$FORWARD_MAX", color = colors.secondary, fontSize = 13.sp, modifier = Modifier.padding(end = 12.dp))
                }
                Row(
                    Modifier
                        .padding(horizontal = 16.dp)
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(Radius.control))
                        .background(colors.surface)
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Search, null, tint = colors.dim, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.width(8.dp))
                    BasicTextField(
                        value = query,
                        onValueChange = { query = it },
                        singleLine = true,
                        textStyle = TextStyle(color = colors.text, fontSize = 16.sp),
                        cursorBrush = SolidColor(colors.text),
                        modifier = Modifier.weight(1f),
                        decorationBox = { inner ->
                            if (query.isEmpty()) Text("Search", color = colors.dim, fontSize = 16.sp)
                            inner()
                        },
                    )
                }
                LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(vertical = 8.dp, horizontal = 8.dp)) {
                    items(shown, key = { it.chat.id }) { row ->
                        val on = row.chat.id in picked
                        val fill by animateColorAsState(if (on) colors.tintSelected else Color.Transparent, Motion.quick(), label = "pick")
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(Radius.medium))
                                .background(fill)
                                .pressable {
                                    when {
                                        on -> picked.remove(row.chat.id)
                                        picked.size < FORWARD_MAX -> picked.add(row.chat.id)
                                    }
                                }
                                .padding(horizontal = 12.dp, vertical = 9.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Avatar(row.title, row.chat.id, 44.dp, group = row.chat.isGroup && row.contactName == null && row.chat.name == null)
                            Spacer(Modifier.width(12.dp))
                            Text(row.title, color = colors.text, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            AnimatedVisibility(visible = on, enter = fadeIn(Motion.quick()), exit = fadeOut(Motion.quick())) {
                                Box(Modifier.size(24.dp).clip(Radius.pill).background(colors.accent), contentAlignment = Alignment.Center) {
                                    Icon(Icons.Rounded.Check, null, tint = colors.onAccent, modifier = Modifier.size(16.dp))
                                }
                            }
                        }
                    }
                }
                AnimatedVisibility(visible = picked.isNotEmpty(), enter = fadeIn(Motion.quick()), exit = fadeOut(Motion.quick())) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .navigationBarsPadding()
                            .padding(16.dp),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        Row(
                            Modifier
                                .clip(Radius.pill)
                                .background(colors.accent)
                                .pressable {
                                    val chosen = picked.toList()
                                    picked.clear()
                                    onSend(chosen)
                                }
                                .padding(horizontal = 18.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text("Send", color = colors.onAccent, fontWeight = FontWeight.SemiBold)
                            Spacer(Modifier.width(8.dp))
                            Icon(Icons.AutoMirrored.Rounded.Send, null, tint = colors.onAccent, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
        BackHandler {
            picked.clear()
            onDismiss()
        }
    }
}

/** When a message was sent, and how far it got. */
@Composable
fun MessageInfoDialog(message: MessageEntity, onDismiss: () -> Unit) {
    val colors = Zeus.colors
    val status = when (message.status) {
        Status.PENDING -> "Waiting to send"
        Status.SENT -> "Sent"
        Status.DELIVERED -> "Delivered"
        Status.READ -> "Read"
        Status.PLAYED -> "Played"
        Status.FAILED -> "Not sent"
        else -> null
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        shape = RoundedCornerShape(Radius.dialog),
        containerColor = colors.panel,
        title = { Text("Message info", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("${dayLabel(message.timestamp)}, ${clockTime(message.timestamp)}", color = colors.text)
                if (message.fromMe && status != null) Text(status, color = colors.secondary)
                if (message.edited) Text("Edited", color = colors.secondary)
                if (message.forwarded) Text("Forwarded", color = colors.secondary)
                if (message.starred) Text("Starred", color = colors.secondary)
                Text(
                    "Zeus only knows the last tick it heard about. Per-person read times in groups are on your phone.",
                    color = colors.dim,
                    fontSize = 12.sp,
                )
            }
        },
        confirmButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Done", color = colors.accent) }
        },
    )
}

/** Members whose name starts with what follows the `@` being typed. */
@Composable
fun MentionSuggestions(
    members: List<MemberRow>,
    query: String,
    me: String?,
    names: Map<String, String>,
    haze: HazeState,
    onPick: (name: String, wireId: String) -> Unit,
) {
    val colors = Zeus.colors
    val matches = remember(members, query, names) {
        val everyone = listOf(Triple("Everyone", Engine.MENTION_ALL, ""))
        val people = members
            .filter { it.member.id != me }
            .map { row ->
                val name = row.name ?: names[row.member.id] ?: formatId(row.member.wireId)
                Triple(name, row.member.wireId, row.member.id)
            }
        (everyone + people.sortedBy { it.first.lowercase() })
            .filter { query.isEmpty() || it.first.contains(query, ignoreCase = true) }
            .take(6)
    }
    if (matches.isEmpty()) return
    Column(
        Modifier
            .fillMaxWidth()
            .padding(bottom = 6.dp)
            .glass(haze, Radius.menu)
            .padding(vertical = 4.dp),
    ) {
        matches.forEach { (name, wire, id) ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .pressable { onPick(name, wire) }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Avatar(name, id.ifEmpty { "everyone" }, 30.dp, group = wire == Engine.MENTION_ALL)
                Spacer(Modifier.width(10.dp))
                Text(name, color = colors.text, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** The page a link in the composer points to, sent along unless dismissed. */
@Composable
fun ComposerLinkCard(preview: OutgoingPreview, haze: HazeState, onDismiss: () -> Unit) {
    val colors = Zeus.colors
    val thumb = remember(preview.url, preview.thumbnail) {
        preview.thumbnail?.let { runCatching { android.graphics.BitmapFactory.decodeByteArray(it, 0, it.size) }.getOrNull() }
    }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(bottom = 6.dp)
            .glass(haze, Radius.menu)
            .padding(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (thumb != null) {
            androidx.compose.foundation.Image(
                thumb.asImageBitmap(),
                null,
                contentScale = androidx.compose.ui.layout.ContentScale.Crop,
                modifier = Modifier.size(52.dp).clip(RoundedCornerShape(Radius.small)),
            )
            Spacer(Modifier.width(10.dp))
        } else {
            Spacer(Modifier.width(8.dp))
        }
        Column(Modifier.weight(1f).heightIn(min = 40.dp), verticalArrangement = Arrangement.Center) {
            Text(
                preview.title ?: preview.url,
                color = colors.text,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            preview.description?.let {
                Text(it, color = colors.secondary, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        GlyphButton(Icons.Rounded.Close, "Don't send the preview", tint = colors.secondary, onClick = onDismiss)
    }
}
