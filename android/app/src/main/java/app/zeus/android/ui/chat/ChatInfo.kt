package app.zeus.android.ui.chat

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.NotificationsOff
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Unarchive
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.ZeusApp
import app.zeus.android.data.MessageEntity
import app.zeus.android.data.formatId
import app.zeus.android.ui.common.Avatar
import app.zeus.android.ui.common.Choice
import app.zeus.android.ui.common.ChoiceDialog
import app.zeus.android.ui.common.GlyphButton
import app.zeus.android.ui.common.nowSeconds
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import coil3.compose.AsyncImage
import java.io.File

/**
 * A chat's own page: who it is, what they say about themselves, the
 * members of a group, the photos shared and the chat's switches.
 */
@Composable
fun ChatInfo(
    app: ZeusApp,
    chatId: String,
    visible: Boolean,
    onClose: () -> Unit,
    onSearch: () -> Unit,
    onOpenImage: (String) -> Unit,
    onDeleted: () -> Unit,
) {
    AnimatedVisibility(
        visible = visible,
        enter = fadeIn(Motion.panel()) + slideInHorizontally(Motion.panel()) { it / 5 },
        exit = fadeOut(Motion.closing(Motion.PANEL)) + slideOutHorizontally(Motion.closing(Motion.PANEL)) { it / 5 },
    ) {
        InfoPage(app, chatId, onClose, onSearch, onOpenImage, onDeleted)
        BackHandler(onBack = onClose)
    }
}

@Composable
private fun InfoPage(
    app: ZeusApp,
    chatId: String,
    onClose: () -> Unit,
    onSearch: () -> Unit,
    onOpenImage: (String) -> Unit,
    onDeleted: () -> Unit,
) {
    val colors = Zeus.colors
    val engine = app.engine
    val row by app.db.chats().chat(chatId).collectAsStateWithLifecycle(null)
    val members by remember(chatId) { app.db.chats().members(chatId) }.collectAsStateWithLifecycle(emptyList())
    val media by remember(chatId) { app.db.messages().media(chatId) }.collectAsStateWithLifecycle(emptyList())
    val mediaCount by remember(chatId) { app.db.messages().mediaCount(chatId) }.collectAsStateWithLifecycle(0)
    val group = chatId.endsWith("@g.us")
    val title = row?.title ?: formatId(chatId)
    var about by remember(chatId) { mutableStateOf<String?>(null) }
    var askDelete by remember { mutableStateOf(false) }
    var askMute by remember { mutableStateOf(false) }

    LaunchedEffect(chatId) {
        if (group) engine.loadGroupInfo(chatId) else about = engine.about(chatId)
    }

    val chat = row?.chat
    val muted = chat != null && (chat.mutedUntil < 0 || chat.mutedUntil > nowSeconds())
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 24.dp

    Box(Modifier.fillMaxSize().background(colors.window), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            Modifier.widthIn(max = 640.dp).fillMaxSize().statusBarsPadding(),
            contentPadding = PaddingValues(bottom = bottom),
        ) {
            item(key = "top") {
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                    Row(Modifier.fillMaxWidth().padding(6.dp)) {
                        GlyphButton(Icons.AutoMirrored.Rounded.ArrowBack, "Back", onClick = onClose)
                    }
                    Avatar(title, chatId, 96.dp, group = group && row?.contactName == null && chat?.name == null)
                    Spacer(Modifier.height(12.dp))
                    Text(
                        title,
                        color = colors.text,
                        fontSize = 22.sp,
                        fontWeight = FontWeight.SemiBold,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    Text(
                        if (group) "Group · ${members.size.takeIf { it > 0 }?.let { "$it members" } ?: "members loading…"}" else formatId(chatId),
                        color = colors.secondary,
                        fontSize = 14.sp,
                    )
                    Spacer(Modifier.height(16.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        InfoAction("Search", Icons.Rounded.Search, onSearch)
                        InfoAction(
                            if (muted) "Unmute" else "Mute",
                            if (muted) Icons.Rounded.Notifications else Icons.Rounded.NotificationsOff,
                        ) { if (muted) engine.setChatMuted(chatId, 0) else askMute = true }
                        InfoAction(if (chat?.pinned == true) "Unpin" else "Pin", Icons.Rounded.PushPin) {
                            engine.setChatPinned(chatId, chat?.pinned != true)
                        }
                        InfoAction(
                            if (chat?.archived == true) "Unarchive" else "Archive",
                            if (chat?.archived == true) Icons.Rounded.Unarchive else Icons.Rounded.Archive,
                        ) { engine.setChatArchived(chatId, chat?.archived != true) }
                    }
                }
            }
            val text = if (group) chat?.description else about
            if (!text.isNullOrBlank()) {
                item(key = "about") {
                    Section(if (group) "Description" else "About") {
                        Text(text, color = colors.text, fontSize = 15.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp))
                    }
                }
            }
            if (media.isNotEmpty()) {
                item(key = "media") {
                    Section("Photos and videos · $mediaCount") {
                        MediaGrid(media.take(9), onOpenImage)
                    }
                }
            }
            if (group && members.isNotEmpty()) {
                item(key = "members-title") {
                    Text(
                        "${members.size} members",
                        color = colors.secondary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(start = 28.dp, top = 20.dp, bottom = 6.dp),
                    )
                }
                items(members, key = { "m-" + it.member.id }) { member ->
                    val name = member.name ?: formatId(member.member.id)
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Avatar(name, member.member.id, 40.dp)
                        Spacer(Modifier.width(12.dp))
                        Text(name, color = colors.text, fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        if (member.member.admin) {
                            Text(
                                "Admin",
                                color = colors.accent,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier
                                    .clip(Radius.pill)
                                    .background(colors.surface)
                                    .padding(horizontal = 8.dp, vertical = 3.dp),
                            )
                        }
                    }
                }
            }
            item(key = "delete") {
                Row(
                    Modifier
                        .padding(horizontal = 16.dp, vertical = 20.dp)
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(Radius.medium))
                        .background(colors.surface)
                        .pressable { askDelete = true }
                        .padding(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Delete, null, tint = colors.danger)
                    Spacer(Modifier.width(14.dp))
                    Text("Delete chat", color = colors.danger, fontSize = 16.sp)
                }
            }
        }
    }

    if (askMute) MuteDialog(onDismiss = { askMute = false }) { engine.setChatMuted(chatId, it) }
    if (askDelete) {
        ChoiceDialog(
            title = "Delete this chat?",
            message = "Its messages go from Zeus, your phone and your other linked devices.",
            choices = listOf(
                Choice("Delete chat", danger = true) {
                    engine.deleteChat(chatId)
                    onDeleted()
                },
            ),
            onDismiss = { askDelete = false },
        )
    }
}

/** Mute for 8 hours, a week or always; hands back the "until" the engine takes. */
@Composable
fun MuteDialog(onDismiss: () -> Unit, onMute: (Long) -> Unit) {
    ChoiceDialog(
        title = "Mute notifications for…",
        message = null,
        choices = listOf(
            Choice("8 hours") { onMute(nowSeconds() + 8 * 3_600L) },
            Choice("1 week") { onMute(nowSeconds() + 7 * 86_400L) },
            Choice("Always") { onMute(-1) },
        ),
        onDismiss = onDismiss,
    )
}

@Composable
private fun InfoAction(label: String, icon: ImageVector, onClick: () -> Unit) {
    val colors = Zeus.colors
    Column(
        Modifier
            .width(76.dp)
            .clip(RoundedCornerShape(Radius.medium))
            .background(colors.surface)
            .pressable(onClick)
            .padding(vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, tint = colors.accent, modifier = Modifier.size(22.dp))
        Spacer(Modifier.height(4.dp))
        Text(label, color = colors.text, fontSize = 12.sp)
    }
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    val colors = Zeus.colors
    Column(Modifier.padding(horizontal = 16.dp).padding(top = 20.dp)) {
        Text(
            title,
            color = colors.secondary,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(start = 12.dp, bottom = 6.dp),
        )
        Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius.medium)).background(colors.surface)) {
            content()
        }
    }
}

@Composable
private fun MediaGrid(media: List<MessageEntity>, onOpenImage: (String) -> Unit) {
    val colors = Zeus.colors
    Column(Modifier.padding(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        media.chunked(3).forEach { line ->
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                for (index in 0 until 3) {
                    val message = line.getOrNull(index)
                    Box(
                        Modifier
                            .weight(1f)
                            .aspectRatio(1f)
                            .clip(RoundedCornerShape(Radius.small))
                            .background(if (message != null) colors.window else androidx.compose.ui.graphics.Color.Transparent),
                    ) {
                        if (message != null) MediaTile(message, onOpenImage)
                    }
                }
            }
        }
    }
}

@Composable
private fun MediaTile(message: MessageEntity, onOpenImage: (String) -> Unit) {
    val path = message.localPath?.takeIf { File(it).exists() }
    val thumb = remember(message.id, message.thumbnail) {
        message.thumbnail?.let { runCatching { android.graphics.BitmapFactory.decodeByteArray(it, 0, it.size) }.getOrNull() }
    }
    val image = app.zeus.core.MessageKind.entries[message.kind] == app.zeus.core.MessageKind.IMAGE
    val modifier = Modifier
        .fillMaxSize()
        .then(if (path != null && image) Modifier.pressable { onOpenImage(path) } else Modifier)
    when {
        path != null && image -> AsyncImage(model = File(path), contentDescription = null, contentScale = ContentScale.Crop, modifier = modifier)
        thumb != null -> Image(thumb.asImageBitmap(), null, contentScale = ContentScale.Crop, modifier = modifier)
    }
}
