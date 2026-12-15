package app.zeus.android.ui.chats

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Archive
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.MarkChatRead
import androidx.compose.material.icons.rounded.MarkChatUnread
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Unarchive
import androidx.compose.material.icons.rounded.ChatBubble
import androidx.compose.material.icons.rounded.ChatBubbleOutline
import androidx.compose.material.icons.rounded.NotificationsOff
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.ZeusApp
import app.zeus.android.data.ChatRow
import app.zeus.android.engine.Engine
import app.zeus.android.ui.chat.MuteDialog
import app.zeus.android.ui.common.ActionSheet
import app.zeus.android.ui.common.Avatar
import app.zeus.android.ui.common.Choice
import app.zeus.android.ui.common.ChoiceDialog
import app.zeus.android.ui.common.SheetItem
import app.zeus.android.ui.common.nowSeconds
import app.zeus.android.ui.common.StatusTick
import app.zeus.android.ui.common.glass
import app.zeus.android.ui.common.listTime
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.settings.SettingsScreen
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.LinkState
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState

private enum class Tab { Chats, Settings }
private enum class Filter(val label: String) { All("All"), Unread("Unread"), Groups("Groups"), Archived("Archived") }

@Composable
fun HomeScreen(app: ZeusApp, selected: String?, onOpenChat: (String) -> Unit) {
    val haze = rememberHazeState()
    var tab by rememberSaveable { mutableStateOf(Tab.Chats) }
    var sheetFor by remember { mutableStateOf<ChatRow?>(null) }
    Box(Modifier.fillMaxSize().background(Zeus.colors.window)) {
        AnimatedContent(
            targetState = tab,
            transitionSpec = { fadeIn(Motion.panel()).togetherWith(fadeOut(Motion.closing(Motion.PANEL))) },
            modifier = Modifier.fillMaxSize().hazeSource(haze),
            label = "tab",
        ) { target ->
            when (target) {
                Tab.Chats -> ChatList(app, selected, onOpenChat) { sheetFor = it }
                Tab.Settings -> SettingsScreen(app)
            }
        }
        TabBar(
            tab = tab,
            onTab = { tab = it },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .navigationBarsPadding()
                .padding(bottom = 12.dp)
                .glass(haze, 30.dp),
        )
        ChatActions(app, sheetFor) { sheetFor = null }
    }
}

/** What a long press on a chat offers: pin, mute, archive, unread and delete. */
@Composable
private fun ChatActions(app: ZeusApp, row: ChatRow?, onClose: () -> Unit) {
    val engine = app.engine
    val context = androidx.compose.ui.platform.LocalContext.current
    val chats by app.db.chats().chats().collectAsStateWithLifecycle(emptyList())
    val shown = remember { mutableStateOf<ChatRow?>(null) }
    row?.let { shown.value = it }
    var muting by remember { mutableStateOf<String?>(null) }
    var deleting by remember { mutableStateOf<ChatRow?>(null) }
    ActionSheet(visible = row != null, onDismiss = onClose, title = shown.value?.title) {
        val current = shown.value ?: return@ActionSheet
        val chat = chats.firstOrNull { it.chat.id == current.chat.id }?.chat ?: current.chat
        val muted = chat.mutedUntil < 0 || chat.mutedUntil > nowSeconds()
        SheetItem(if (chat.pinned) "Unpin chat" else "Pin chat", Icons.Rounded.PushPin) {
            onClose()
            if (!chat.pinned && chats.count { it.chat.pinned } >= 3) {
                android.widget.Toast.makeText(context, "You can pin up to 3 chats", android.widget.Toast.LENGTH_SHORT).show()
            } else {
                engine.setChatPinned(chat.id, !chat.pinned)
            }
        }
        SheetItem(if (muted) "Unmute" else "Mute", if (muted) Icons.Rounded.Notifications else Icons.Rounded.NotificationsOff) {
            onClose()
            if (muted) engine.setChatMuted(chat.id, 0) else muting = chat.id
        }
        SheetItem(if (chat.archived) "Unarchive" else "Archive", if (chat.archived) Icons.Rounded.Unarchive else Icons.Rounded.Archive) {
            onClose()
            engine.setChatArchived(chat.id, !chat.archived)
        }
        val unread = chat.unread > 0 || chat.markedUnread
        SheetItem(
            if (unread) "Mark as read" else "Mark as unread",
            if (unread) Icons.Rounded.MarkChatRead else Icons.Rounded.MarkChatUnread,
        ) {
            onClose()
            engine.setChatUnread(chat.id, !unread)
        }
        SheetItem("Delete chat", Icons.Rounded.Delete, danger = true) {
            onClose()
            deleting = current
        }
    }
    muting?.let { id -> MuteDialog(onDismiss = { muting = null }) { engine.setChatMuted(id, it) } }
    deleting?.let { target ->
        ChoiceDialog(
            title = "Delete chat with ${target.title}?",
            message = "Its messages go from Zeus, your phone and your other linked devices.",
            choices = listOf(Choice("Delete chat", danger = true) { engine.deleteChat(target.chat.id) }),
            onDismiss = { deleting = null },
        )
    }
}

@Composable
private fun TabBar(tab: Tab, onTab: (Tab) -> Unit, modifier: Modifier) {
    Row(modifier.padding(6.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        TabItem("Chats", Icons.Rounded.ChatBubble, Icons.Rounded.ChatBubbleOutline, tab == Tab.Chats) { onTab(Tab.Chats) }
        TabItem("Settings", Icons.Rounded.Settings, Icons.Outlined.Settings, tab == Tab.Settings) { onTab(Tab.Settings) }
    }
}

@Composable
private fun TabItem(
    label: String,
    on: androidx.compose.ui.graphics.vector.ImageVector,
    off: androidx.compose.ui.graphics.vector.ImageVector,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = Zeus.colors
    val fill by animateColorAsState(
        if (selected) colors.tintSelected else androidx.compose.ui.graphics.Color.Transparent,
        Motion.quick(),
        label = "tab",
    )
    Column(
        Modifier
            .clip(RoundedCornerShape(24.dp))
            .background(fill)
            .pressable(onClick)
            .padding(horizontal = 22.dp, vertical = 7.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(if (selected) on else off, label, tint = if (selected) colors.text else colors.secondary, modifier = Modifier.size(22.dp))
        Text(label, fontSize = 11.sp, color = if (selected) colors.text else colors.secondary, fontWeight = FontWeight.Medium)
    }
}

@Composable
private fun ChatList(app: ZeusApp, selected: String?, onOpenChat: (String) -> Unit, onLongPress: (ChatRow) -> Unit) {
    val colors = Zeus.colors
    val engine = app.engine
    val chats by app.db.chats().chats().collectAsStateWithLifecycle(emptyList())
    val link by engine.link.collectAsStateWithLifecycle()
    val sync by engine.sync.collectAsStateWithLifecycle()
    val typing by engine.typing.collectAsStateWithLifecycle()
    var filter by rememberSaveable { mutableStateOf(Filter.All) }
    var query by rememberSaveable { mutableStateOf("") }
    val shown = remember(chats, filter, query) {
        chats.filter { row ->
            val c = row.chat
            val inFilter = when (filter) {
                Filter.All -> !c.archived
                Filter.Unread -> !c.archived && (c.unread > 0 || c.markedUnread)
                Filter.Groups -> !c.archived && c.isGroup
                Filter.Archived -> c.archived
            }
            inFilter && (query.isBlank() || row.title.contains(query, ignoreCase = true) ||
                c.preview?.contains(query, ignoreCase = true) == true)
        }
    }
    val listState = rememberLazyListState()
    val bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 96.dp
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = top, bottom = bottom),
    ) {
        item(key = "title") {
            Column(Modifier.padding(horizontal = 20.dp).padding(top = 12.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Chats", style = MaterialTheme.typography.headlineMedium, color = colors.text, modifier = Modifier.weight(1f))
                    ConnectionDot(link)
                }
                AnimatedVisibility(
                    visible = sync != null,
                    enter = fadeIn(Motion.panel()) + expandVertically(Motion.panel()),
                    exit = fadeOut(Motion.closing(Motion.PANEL)) + shrinkVertically(Motion.closing(Motion.PANEL)),
                ) {
                    Column(Modifier.padding(top = 8.dp)) {
                        Text("Loading your chats from the phone… ${sync ?: 0}%", color = colors.secondary, fontSize = 13.sp)
                        Spacer(Modifier.height(6.dp))
                        LinearProgressIndicator(
                            progress = { (sync ?: 0) / 100f },
                            modifier = Modifier.fillMaxWidth().clip(Radius.pill),
                            color = colors.text,
                            trackColor = colors.surface,
                        )
                    }
                }
                Spacer(Modifier.height(12.dp))
                SearchField(query) { query = it }
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Filter.entries.forEach { option ->
                        Chip(option.label, filter == option) { filter = option }
                    }
                }
                Spacer(Modifier.height(6.dp))
            }
        }
        if (shown.isEmpty()) {
            item(key = "empty") {
                Box(Modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) {
                    Text(
                        when {
                            chats.isEmpty() && link == LinkState.Connected -> "Your chats will appear here as the phone sends them."
                            chats.isEmpty() -> "Connecting to WhatsApp…"
                            query.isNotBlank() -> "No chats match “$query”."
                            else -> "Nothing here."
                        },
                        color = colors.secondary,
                    )
                }
            }
        }
        items(shown, key = { it.chat.id }) { row ->
            ChatRowItem(
                row = row,
                typing = typing.containsKey(row.chat.id),
                selected = row.chat.id == selected,
                modifier = Modifier.animateItem(
                    fadeInSpec = Motion.panel(),
                    placementSpec = Motion.panel(),
                    fadeOutSpec = Motion.closing(Motion.PANEL),
                ),
                onLongPress = { onLongPress(row) },
            ) { onOpenChat(row.chat.id) }
        }
    }
}

@Composable
private fun ConnectionDot(link: LinkState) {
    val colors = Zeus.colors
    val (label, color) = when (link) {
        LinkState.Connected -> null to colors.text
        LinkState.Connecting, LinkState.Starting -> "Connecting" to colors.warning
        else -> "Offline" to colors.danger
    }
    AnimatedVisibility(visible = label != null, enter = fadeIn(Motion.quick()), exit = fadeOut(Motion.quick())) {
        Row(
            Modifier.clip(Radius.pill).background(colors.surface).padding(horizontal = 10.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(7.dp).clip(Radius.pill).background(color))
            Spacer(Modifier.width(6.dp))
            Text(label ?: "", fontSize = 12.sp, color = colors.secondary)
        }
    }
}

@Composable
private fun SearchField(value: String, onChange: (String) -> Unit) {
    val colors = Zeus.colors
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Radius.control))
            .background(colors.surface)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Rounded.Search, null, tint = colors.dim, modifier = Modifier.size(20.dp))
        Spacer(Modifier.width(8.dp))
        BasicTextField(
            value = value,
            onValueChange = onChange,
            singleLine = true,
            textStyle = TextStyle(color = colors.text, fontSize = 16.sp),
            cursorBrush = SolidColor(colors.text),
            modifier = Modifier.weight(1f),
            decorationBox = { inner ->
                if (value.isEmpty()) Text("Search", color = colors.dim, fontSize = 16.sp)
                inner()
            },
        )
    }
}

@Composable
private fun Chip(label: String, selected: Boolean, onClick: () -> Unit) {
    val colors = Zeus.colors
    val fill by animateColorAsState(if (selected) colors.accent else colors.surface, Motion.quick(), label = "chip")
    val text by animateColorAsState(if (selected) colors.onAccent else colors.secondary, Motion.quick(), label = "chipText")
    Text(
        label,
        color = text,
        fontSize = 14.sp,
        fontWeight = FontWeight.Medium,
        modifier = Modifier
            .clip(Radius.pill)
            .background(fill)
            .pressable(onClick)
            .padding(horizontal = 14.dp, vertical = 7.dp),
    )
}

@Composable
@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
private fun ChatRowItem(
    row: ChatRow,
    typing: Boolean,
    selected: Boolean,
    modifier: Modifier,
    onLongPress: () -> Unit,
    onClick: () -> Unit,
) {
    val haptics = androidx.compose.ui.platform.LocalHapticFeedback.current
    val colors = Zeus.colors
    val chat = row.chat
    val muted = chat.mutedUntil > System.currentTimeMillis() / 1000 || chat.mutedUntil < 0
    // The open chat stays lit beside it on a tablet.
    val lit by animateColorAsState(
        if (selected) colors.tintSelected else androidx.compose.ui.graphics.Color.Transparent,
        Motion.quick(),
        label = "row",
    )
    Row(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp)
            .clip(RoundedCornerShape(Radius.medium))
            .background(lit)
            .combinedClickable(
                onClick = onClick,
                onLongClick = {
                    haptics.performHapticFeedback(androidx.compose.ui.hapticfeedback.HapticFeedbackType.LongPress)
                    onLongPress()
                },
            )
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(row.title, chat.id, 52.dp, group = chat.isGroup && row.contactName == null && chat.name == null)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    row.title,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 16.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    listTime(chat.timestamp),
                    fontSize = 12.sp,
                    color = if (chat.unread > 0) colors.text else colors.dim,
                    fontWeight = if (chat.unread > 0) FontWeight.SemiBold else FontWeight.Normal,
                )
            }
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (typing) {
                    Text("typing…", color = colors.text, fontSize = 14.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
                } else {
                    if (chat.previewFromMe) {
                        StatusTick(chat.previewStatus, colors.dim)
                        Spacer(Modifier.width(3.dp))
                    }
                    val draft = chat.draft
                    val prefix = if (chat.isGroup && !chat.previewFromMe && row.senderName != null) "${row.senderName}: " else ""
                    Text(
                        if (draft != null) "Draft: $draft" else prefix + (chat.preview ?: ""),
                        color = colors.secondary,
                        fontSize = 14.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                }
                if (chat.pinned) {
                    Icon(Icons.Rounded.PushPin, "Pinned", tint = colors.dim, modifier = Modifier.padding(start = 6.dp).size(15.dp))
                }
                if (muted) {
                    Icon(Icons.Rounded.NotificationsOff, "Muted", tint = colors.dim, modifier = Modifier.padding(start = 6.dp).size(15.dp))
                }
                if (chat.archived) {
                    Icon(Icons.Rounded.Archive, "Archived", tint = colors.dim, modifier = Modifier.padding(start = 6.dp).size(15.dp))
                }
                AnimatedVisibility(
                    visible = chat.unread == 0 && chat.markedUnread,
                    enter = fadeIn(Motion.quick()),
                    exit = fadeOut(Motion.closing(Motion.QUICK)),
                ) {
                    Box(Modifier.padding(start = 8.dp).size(12.dp).clip(Radius.pill).background(colors.accent))
                }
                AnimatedVisibility(
                    visible = chat.unread > 0,
                    enter = fadeIn(Motion.quick()) + androidx.compose.animation.scaleIn(Motion.quick(), initialScale = Motion.POPUP_SCALE),
                    exit = fadeOut(Motion.closing(Motion.QUICK)),
                ) {
                    Box(
                        Modifier
                            .padding(start = 8.dp)
                            .height(20.dp)
                            .clip(Radius.pill)
                            .background(if (muted) colors.surfaceActive else colors.accent)
                            .padding(horizontal = 7.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            if (chat.unread > 99) "99+" else chat.unread.toString(),
                            color = if (muted) colors.text else colors.onAccent,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Bold,
                        )
                    }
                }
            }
        }
    }
}
