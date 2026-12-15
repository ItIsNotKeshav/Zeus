package app.zeus.android.ui.chat

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.animation.core.animateFloat
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.Reply
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Photo
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material.icons.rounded.StarOutline
import androidx.compose.material.icons.automirrored.rounded.Forward
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.engine.Engine
import app.zeus.android.ZeusApp
import app.zeus.android.data.MessageEntity
import app.zeus.android.data.Status
import app.zeus.android.data.formatId
import app.zeus.android.media.Attachments
import app.zeus.android.media.Recorder
import app.zeus.android.data.MemberRow
import app.zeus.android.engine.LinkPreviews
import app.zeus.android.ui.common.Avatar
import app.zeus.android.ui.common.Choice
import app.zeus.android.ui.common.ChoiceDialog
import app.zeus.android.ui.common.nowSeconds
import app.zeus.android.ui.common.GlyphButton
import app.zeus.android.ui.common.dayLabel
import app.zeus.android.ui.common.duration
import app.zeus.android.ui.common.glass
import app.zeus.android.ui.common.pressable
import app.zeus.android.ui.common.sameDay
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Radius
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.LinkState
import app.zeus.core.MessageKind
import app.zeus.core.OutgoingPreview
import app.zeus.core.PinFor
import coil3.compose.AsyncImage
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

private const val PAGE = 80
private const val RUN_GAP = 180L
private val QUICK_REACTIONS = listOf("❤️", "👍", "😂", "😮", "😢", "🙏")

/** WhatsApp lets a text be edited for 15 minutes after it was sent. */
private const val EDIT_WINDOW = 15 * 60L

private fun canEdit(message: MessageEntity): Boolean =
    message.fromMe && !message.id.startsWith("local-") && message.status != Status.FAILED &&
        MessageKind.entries[message.kind] == MessageKind.TEXT && nowSeconds() - message.timestamp < EDIT_WINDOW

@Composable
fun ChatScreen(app: ZeusApp, chatId: String, onBack: () -> Unit, showBack: Boolean = true) {
    val colors = Zeus.colors
    val engine = app.engine
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haze = rememberHazeState()

    var limit by remember { mutableIntStateOf(PAGE) }
    val row by app.db.chats().chat(chatId).collectAsStateWithLifecycle(null)
    val messages by remember(chatId, limit) { app.db.messages().page(chatId, limit) }
        .collectAsStateWithLifecycle(emptyList())
    val reactions by remember(chatId) { app.db.messages().reactions(chatId) }
        .collectAsStateWithLifecycle(emptyList())
    val contacts by remember { app.db.chats().contacts() }.collectAsStateWithLifecycle(emptyList())
    val typing by engine.typing.collectAsStateWithLifecycle()
    val link by engine.link.collectAsStateWithLifecycle()

    val names = remember(contacts) { contacts.associate { it.id to it.name } }
    val byId = remember(messages) { messages.associateBy { it.id } }
    val reactionsByTarget = remember(reactions) { reactions.groupBy { it.target } }
    val title = row?.title ?: formatId(chatId)
    val group = chatId.endsWith("@g.us")
    val me = engine.me.value?.first

    fun nameOf(sender: String, fallback: String?): String =
        if (sender == me) "You" else names[sender] ?: fallback ?: formatId(sender)

    var replyTo by remember { mutableStateOf<MessageEntity?>(null) }
    var editing by remember { mutableStateOf<MessageEntity?>(null) }
    var menuFor by remember { mutableStateOf<MessageEntity?>(null) }
    var viewing by remember { mutableStateOf<String?>(null) }
    var forwarding by remember { mutableStateOf<MessageEntity?>(null) }
    var deleting by remember { mutableStateOf<MessageEntity?>(null) }
    var pinning by remember { mutableStateOf<MessageEntity?>(null) }
    var infoFor by remember { mutableStateOf<MessageEntity?>(null) }
    var showInfo by remember(chatId) { mutableStateOf(false) }
    var searching by remember(chatId) { mutableStateOf(false) }
    var query by remember(chatId) { mutableStateOf("") }
    var results by remember(chatId) { mutableStateOf<List<MessageEntity>>(emptyList()) }
    var resultAt by remember(chatId) { mutableIntStateOf(0) }
    var highlight by remember { mutableStateOf<String?>(null) }
    var autoOlder by remember(chatId) { mutableStateOf(false) }

    val pinnedRows by remember(chatId) { app.db.messages().pinned(chatId) }.collectAsStateWithLifecycle(emptyList())
    val pinned = pinnedRows.filter { it.pinnedUntil > nowSeconds() }
    var pinIndex by remember(chatId) { mutableIntStateOf(0) }
    val members by remember(chatId) { app.db.chats().members(chatId) }.collectAsStateWithLifecycle(emptyList())
    val olderMap by engine.older.collectAsStateWithLifecycle()
    val older = olderMap[chatId]
    LaunchedEffect(chatId) {
        // Mentions need the member list; the phone keeps it fresh.
        if (group) engine.loadGroupInfo(chatId)
    }

    val listState = rememberLazyListState()
    val atBottom by remember { derivedStateOf { listState.firstVisibleItemIndex <= 1 } }

    // Load more as the top comes near; past the last one here, ask the phone once.
    LaunchedEffect(listState, messages.size) {
        snapshotFlowSafe { listState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0 }
            .collect { last ->
                if (last >= messages.size - 10 && messages.size >= limit) limit += PAGE
                if (last >= messages.size && messages.size < limit && !autoOlder && older == null && messages.isNotEmpty()) {
                    autoOlder = true
                    engine.fetchOlder(chatId)
                }
            }
    }

    /** Scrolls to a message, loading as far back as it lies, and lights it up. */
    fun jumpTo(target: MessageEntity) {
        scope.launch {
            val index = app.db.messages().newerThan(chatId, target.timestamp, target.id)
            if (index >= limit) limit = index + PAGE
            kotlinx.coroutines.withTimeoutOrNull(3_000) { snapshotFlowSafe { messages.size }.first { it > index } }
            listState.animateScrollToItem(index.coerceAtMost((messages.size - 1).coerceAtLeast(0)))
            highlight = target.id
            delay(1_600)
            if (highlight == target.id) highlight = null
        }
    }

    // Find in chat, newest match first.
    LaunchedEffect(query, searching) {
        if (!searching || query.isBlank()) {
            results = emptyList()
            return@LaunchedEffect
        }
        delay(250)
        results = app.db.messages().search(chatId, likeEscape(query.trim()))
        resultAt = 0
        results.firstOrNull()?.let { jumpTo(it) }
    }
    // Follow new messages while at the bottom.
    val newest = messages.firstOrNull()?.id
    LaunchedEffect(newest) {
        if (newest != null && (atBottom || messages.firstOrNull()?.fromMe == true)) listState.animateScrollToItem(0)
    }

    val showPin = pinned.isNotEmpty() && !searching
    val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 72.dp + if (showPin) 58.dp else 0.dp
    val barExtra = if (replyTo != null || editing != null) 56.dp else 0.dp
    val bottom = WindowInsets.navigationBars.union(WindowInsets.ime).asPaddingValues().calculateBottomPadding() + 80.dp

    androidx.compose.foundation.layout.BoxWithConstraints(Modifier.fillMaxSize().background(colors.chat)) {
      val bubbleMax = (maxWidth * 0.78f).coerceIn(260.dp, 520.dp)
      androidx.compose.runtime.CompositionLocalProvider(
          LocalBubbleMax provides bubbleMax,
          LocalNames provides names,
          LocalHighlight provides highlight,
      ) {
        LazyColumn(
            state = listState,
            reverseLayout = true,
            modifier = Modifier.fillMaxSize().hazeSource(haze),
            contentPadding = PaddingValues(top = top, bottom = bottom + barExtra),
        ) {
            itemsIndexed(messages, key = { _, message -> message.id }) { index, message ->
                val older = messages.getOrNull(index + 1)
                val newer = messages.getOrNull(index - 1)
                val first = older == null || older.sender != message.sender || older.fromMe != message.fromMe ||
                    message.timestamp - older.timestamp > RUN_GAP || !sameDay(older.timestamp, message.timestamp)
                val last = newer == null || newer.sender != message.sender || newer.fromMe != message.fromMe ||
                    newer.timestamp - message.timestamp > RUN_GAP || !sameDay(newer.timestamp, message.timestamp)
                Column(
                    Modifier.animateItem(
                        fadeInSpec = Motion.panel(),
                        placementSpec = Motion.panel(),
                        fadeOutSpec = Motion.closing(Motion.PANEL),
                    ),
                ) {
                    if (older == null || !sameDay(older.timestamp, message.timestamp)) {
                        DateChip(dayLabel(message.timestamp))
                    }
                    val quoted = message.quotedId?.let { byId[it] }
                    Bubble(
                        message = message,
                        place = RunPlace(first, last),
                        group = group,
                        senderName = if (group) nameOf(message.sender, message.senderName) else null,
                        quoted = quoted,
                        quotedName = quoted?.let { nameOf(it.sender, it.senderName) },
                        reactions = reactionsByTarget[message.id].orEmpty(),
                        engine = engine,
                        onLongPress = { menuFor = message },
                        onReply = {
                            editing = null
                            replyTo = message
                        },
                        onOpenImage = { viewing = it },
                    )
                    if (index == 0 && message.fromMe && message.status == Status.FAILED) {
                        Text(
                            "Not sent. Tap to try again.",
                            color = colors.danger,
                            fontSize = 12.sp,
                            modifier = Modifier
                                .align(Alignment.End)
                                .padding(end = 14.dp, top = 2.dp)
                                .pressable { engine.retry(message) },
                        )
                    }
                }
            }
            if (messages.isNotEmpty() && messages.size < limit) {
                item(key = "older") {
                    OlderRow(older) { engine.fetchOlder(chatId) }
                }
            }
        }

        // Header: floating liquid glass over the transcript.
        if (searching) {
            SearchBar(
                query = query,
                onQuery = { query = it },
                found = results.size,
                at = resultAt,
                onOlder = {
                    if (resultAt + 1 < results.size) {
                        resultAt += 1
                        jumpTo(results[resultAt])
                    }
                },
                onNewer = {
                    if (resultAt > 0) {
                        resultAt -= 1
                        jumpTo(results[resultAt])
                    }
                },
                onClose = {
                    searching = false
                    query = ""
                },
                haze = haze,
                modifier = Modifier,
            )
        } else Row(
            Modifier
                .statusBarsPadding()
                .padding(horizontal = 10.dp, vertical = 6.dp)
                .fillMaxWidth()
                .glass(haze, Radius.panel)
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (showBack) {
                GlyphButton(Icons.AutoMirrored.Rounded.ArrowBack, "Back", onClick = onBack)
            } else {
                Spacer(Modifier.width(6.dp))
            }
            Row(
                Modifier.weight(1f).clip(RoundedCornerShape(Radius.control)).pressable { showInfo = true },
                verticalAlignment = Alignment.CenterVertically,
            ) {
            Avatar(title, chatId, 38.dp, group = group && row?.contactName == null && row?.chat?.name == null)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(title, color = colors.text, fontWeight = FontWeight.SemiBold, fontSize = 17.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val who = typing[chatId]
                val subtitle = when {
                    who != null && group -> "${nameOf(who.sender, null)} is typing…"
                    who != null -> "typing…"
                    link != LinkState.Connected -> "Connecting…"
                    group -> "Group"
                    else -> null
                }
                AnimatedContent(
                    targetState = subtitle,
                    transitionSpec = { fadeIn(Motion.quick()).togetherWith(fadeOut(Motion.quick())) },
                    label = "subtitle",
                ) { text ->
                    if (text != null) Text(text, color = colors.secondary, fontSize = 13.sp, maxLines = 1)
                }
            }
            }
            GlyphButton(Icons.Rounded.Search, "Search this chat", tint = colors.secondary) { searching = true }
        }

        // The pinned message, under the header.
        AnimatedVisibility(
            visible = showPin,
            enter = fadeIn(Motion.quick()) + expandVertically(Motion.panel()),
            exit = fadeOut(Motion.closing(Motion.QUICK)) + shrinkVertically(Motion.closing(Motion.PANEL)),
            modifier = Modifier.statusBarsPadding().padding(top = 70.dp),
        ) {
            val shown = pinned.getOrNull(pinIndex % pinned.size.coerceAtLeast(1)) ?: pinned.firstOrNull()
            if (shown != null) {
                PinnedBanner(shown, pinned.size, haze, Modifier) {
                    jumpTo(shown)
                    if (pinned.size > 1) pinIndex = (pinIndex + 1) % pinned.size
                }
            }
        }

        // Back to the newest message.
        AnimatedVisibility(
            visible = !atBottom,
            enter = fadeIn(Motion.quick()) + scaleIn(Motion.quick(), initialScale = Motion.POPUP_SCALE),
            exit = fadeOut(Motion.closing(Motion.QUICK)) + scaleOut(Motion.closing(Motion.QUICK), targetScale = Motion.CLOSE_SCALE),
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .padding(bottom = bottom + 8.dp + barExtra, end = 14.dp),
        ) {
            Box(
                Modifier.size(44.dp).glass(haze, 22.dp).pressable { scope.launch { listState.animateScrollToItem(0) } },
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.KeyboardArrowDown, "Newest", tint = colors.text)
            }
        }

        Composer(
            app = app,
            chatId = chatId,
            draft = row?.chat?.draft,
            replyTo = replyTo,
            replyName = replyTo?.let { nameOf(it.sender, it.senderName) },
            onClearReply = { replyTo = null },
            editing = editing,
            onClearEdit = { editing = null },
            group = group,
            members = members,
            me = me,
            names = names,
            haze = haze,
            modifier = Modifier.align(Alignment.BottomCenter),
        )

        // Long-press menu: reactions and actions, popping from the message.
        AnimatedVisibility(
            visible = menuFor != null,
            enter = fadeIn(Motion.quick()),
            exit = fadeOut(Motion.closing(Motion.QUICK)),
        ) {
            val target = remember { mutableStateOf<MessageEntity?>(null) }
            menuFor?.let { target.value = it }
            val message = target.value
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = if (colors.dark) 0.45f else 0.2f))
                    .pointerInput(Unit) { detectTapGestures { menuFor = null } },
                contentAlignment = Alignment.Center,
            ) {
                if (message != null) {
                    val clipboard = LocalClipboardManager.current
                    Column(
                        Modifier
                            .padding(24.dp)
                            .animateEnterExit(
                                enter = scaleIn(Motion.quick(), initialScale = Motion.POPUP_SCALE),
                                exit = scaleOut(Motion.closing(Motion.QUICK), targetScale = Motion.CLOSE_SCALE),
                            ),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Row(
                            Modifier
                                .clip(Radius.pill)
                                .background(colors.panel)
                                .padding(horizontal = 8.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            QUICK_REACTIONS.forEach { emoji ->
                                Text(
                                    emoji,
                                    fontSize = 26.sp,
                                    modifier = Modifier
                                        .clip(Radius.pill)
                                        .pressable {
                                            engine.react(message, emoji)
                                            menuFor = null
                                        }
                                        .padding(6.dp),
                                )
                            }
                        }
                        Spacer(Modifier.size(10.dp))
                        Column(
                            Modifier
                                .width(220.dp)
                                .clip(RoundedCornerShape(Radius.menu))
                                .background(colors.panel)
                                .padding(vertical = 6.dp),
                        ) {
                            val real = !message.id.startsWith("local-") && message.status != Status.FAILED
                            MenuItem("Reply", Icons.AutoMirrored.Rounded.Reply) {
                                editing = null
                                replyTo = message
                                menuFor = null
                            }
                            if (!message.text.isNullOrEmpty()) {
                                MenuItem("Copy", Icons.Rounded.ContentCopy) {
                                    clipboard.setText(AnnotatedString(message.text))
                                    menuFor = null
                                }
                            }
                            if (canEdit(message)) {
                                MenuItem("Edit", Icons.Rounded.Edit) {
                                    replyTo = null
                                    editing = message
                                    menuFor = null
                                }
                            }
                            if (real && MessageKind.entries[message.kind] != MessageKind.DELETED) {
                                MenuItem("Forward", Icons.AutoMirrored.Rounded.Forward) {
                                    forwarding = message
                                    menuFor = null
                                }
                                MenuItem(if (message.starred) "Unstar" else "Star", if (message.starred) Icons.Rounded.StarOutline else Icons.Rounded.Star) {
                                    engine.setStarred(message, !message.starred)
                                    menuFor = null
                                }
                                val isPinned = message.pinnedUntil > nowSeconds()
                                MenuItem(if (isPinned) "Unpin" else "Pin", Icons.Rounded.PushPin) {
                                    if (isPinned) engine.pinMessage(message, null) else pinning = message
                                    menuFor = null
                                }
                            }
                            MenuItem("Info", Icons.Rounded.Info) {
                                infoFor = message
                                menuFor = null
                            }
                            MenuItem("Delete", Icons.Rounded.Delete, danger = true) {
                                deleting = message
                                menuFor = null
                            }
                            if (message.status == Status.FAILED) {
                                MenuItem("Send again", Icons.Rounded.Refresh) {
                                    engine.retry(message)
                                    menuFor = null
                                }
                            }
                        }
                    }
                }
            }
        }

        // Photo viewer: pinch to zoom, tap to close.
        AnimatedVisibility(
            visible = viewing != null,
            enter = fadeIn(Motion.panel()) + scaleIn(Motion.panel(), initialScale = Motion.POPUP_SCALE),
            exit = fadeOut(Motion.closing(Motion.PANEL)) + scaleOut(Motion.closing(Motion.PANEL), targetScale = Motion.CLOSE_SCALE),
        ) {
            val shown = remember { mutableStateOf<String?>(null) }
            viewing?.let { shown.value = it }
            var scale by remember { mutableFloatStateOf(1f) }
            var offset by remember { mutableStateOf(androidx.compose.ui.geometry.Offset.Zero) }
            val transform = rememberTransformableState { zoom, pan, _ ->
                scale = (scale * zoom).coerceIn(1f, 5f)
                offset = if (scale == 1f) androidx.compose.ui.geometry.Offset.Zero else offset + pan
            }
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black)
                    .pointerInput(Unit) {
                        detectTapGestures(
                            onTap = {
                                viewing = null
                                scale = 1f
                                offset = androidx.compose.ui.geometry.Offset.Zero
                            },
                            onDoubleTap = {
                                scale = if (scale > 1f) 1f else 2.5f
                                offset = androidx.compose.ui.geometry.Offset.Zero
                            },
                        )
                    }
                    .transformable(transform),
                contentAlignment = Alignment.Center,
            ) {
                shown.value?.let { path ->
                    AsyncImage(
                        model = File(path),
                        contentDescription = null,
                        modifier = Modifier
                            .fillMaxSize()
                            .graphicsLayer {
                                scaleX = scale
                                scaleY = scale
                                translationX = offset.x
                                translationY = offset.y
                            },
                    )
                }
            }
        }

        ChatInfo(
            app = app,
            chatId = chatId,
            visible = showInfo,
            onClose = { showInfo = false },
            onSearch = {
                showInfo = false
                searching = true
            },
            onOpenImage = { viewing = it },
            onDeleted = {
                showInfo = false
                onBack()
            },
        )
        ForwardPicker(
            app = app,
            visible = forwarding != null,
            onDismiss = { forwarding = null },
            onSend = { chats ->
                forwarding?.let { engine.forward(it, chats) }
                forwarding = null
            },
        )
      }
    }

    deleting?.let { message ->
        val everyone = message.fromMe && !message.id.startsWith("local-") && message.status != Status.FAILED &&
            MessageKind.entries[message.kind] != MessageKind.DELETED
        ChoiceDialog(
            title = "Delete message?",
            message = null,
            choices = buildList {
                if (everyone) add(Choice("Delete for everyone", danger = true) { engine.deleteForEveryone(message) })
                add(Choice("Delete for me", danger = true) { engine.deleteForMe(message) })
            },
            onDismiss = { deleting = null },
        )
    }
    pinning?.let { message ->
        ChoiceDialog(
            title = "Pin for everyone in the chat for…",
            message = null,
            choices = listOf(
                Choice("24 hours") { engine.pinMessage(message, PinFor.DAY) },
                Choice("7 days") { engine.pinMessage(message, PinFor.WEEK) },
                Choice("30 days") { engine.pinMessage(message, PinFor.MONTH) },
            ),
            onDismiss = { pinning = null },
        )
    }
    infoFor?.let { message -> MessageInfoDialog(message) { infoFor = null } }

    androidx.activity.compose.BackHandler(enabled = menuFor != null || viewing != null) {
        menuFor = null
        viewing = null
    }
}

@Composable
private fun MenuItem(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = Zeus.colors
    Row(
        Modifier
            .fillMaxWidth()
            .pressable(onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, color = if (danger) colors.danger else colors.text, fontSize = 16.sp, modifier = Modifier.weight(1f))
        Icon(icon, null, tint = if (danger) colors.danger else colors.secondary, modifier = Modifier.size(20.dp))
    }
}

@Composable
private fun DateChip(label: String) {
    val colors = Zeus.colors
    Box(Modifier.fillMaxWidth().padding(vertical = 10.dp), contentAlignment = Alignment.Center) {
        Text(
            label,
            color = colors.secondary,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier
                .clip(Radius.pill)
                .background(colors.surface)
                .padding(horizontal = 12.dp, vertical = 5.dp),
        )
    }
}

@Composable
private fun Composer(
    app: ZeusApp,
    chatId: String,
    draft: String?,
    replyTo: MessageEntity?,
    replyName: String?,
    onClearReply: () -> Unit,
    editing: MessageEntity?,
    onClearEdit: () -> Unit,
    group: Boolean,
    members: List<MemberRow>,
    me: String?,
    names: Map<String, String>,
    haze: dev.chrisbanes.haze.HazeState,
    modifier: Modifier,
) {
    val colors = Zeus.colors
    val engine = app.engine
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var text by remember(chatId) { mutableStateOf(draft.orEmpty()) }
    // What was typed before an edit began, put back when it ends.
    var stash by remember(chatId) { mutableStateOf<String?>(null) }
    val editingNow by rememberUpdatedState(editing)
    LaunchedEffect(editing?.id) {
        val target = editing
        if (target != null) {
            if (stash == null) stash = text
            text = target.text.orEmpty()
        } else {
            stash?.let { text = it }
            stash = null
        }
    }

    // Mentions: "@" then letters at the end of the text lists the group's members.
    val picked = remember(chatId) { mutableStateMapOf<String, String>() }
    val mentionQuery = if (group && editing == null) {
        Regex("""(^|\s)@([^\s@]*)$""").find(text)?.groupValues?.get(2)
    } else {
        null
    }

    // Link previews, fetched by this phone as WhatsApp does, unless turned off.
    val previewsOn by app.settings.linkPreviews.collectAsStateWithLifecycle()
    var preview by remember(chatId) { mutableStateOf<OutgoingPreview?>(null) }
    var dismissed by remember(chatId) { mutableStateOf<String?>(null) }
    val firstLink = remember(text) { LinkPreviews.firstLink(text) }
    LaunchedEffect(firstLink, previewsOn, editing?.id) {
        if (!previewsOn || firstLink == null || editing != null || firstLink == dismissed) {
            preview = null
            return@LaunchedEffect
        }
        if (preview?.url == firstLink) return@LaunchedEffect
        preview = null
        delay(800)
        preview = LinkPreviews.fetch(firstLink)
    }

    fun sendTyped() {
        val target = editingNow
        if (target != null) {
            engine.edit(target, text)
            stash = ""
            onClearEdit()
            return
        }
        var out = text
        val ids = mutableListOf<String>()
        for ((name, wire) in picked.entries.sortedByDescending { it.key.length }) {
            val tag = "@$name"
            if (!out.contains(tag)) continue
            val replacement = if (wire == Engine.MENTION_ALL) "@all" else "@" + wire.substringBefore('@').substringBefore(':')
            out = out.replace(tag, replacement)
            ids += wire
        }
        val link = preview?.takeIf { out.contains(it.url) }
        engine.sendText(chatId, out, replyTo, ids, link)
        text = ""
        picked.clear()
        preview = null
        dismissed = null
        onClearReply()
        engine.sendTyping(chatId, false)
    }
    var attachOpen by remember { mutableStateOf(false) }
    var recording by remember { mutableStateOf(false) }
    var recordSeconds by remember { mutableIntStateOf(0) }
    val recorder = remember { Recorder(context) }

    // Drafts survive leaving the chat, and "typing…" reaches the other side.
    LaunchedEffect(text) {
        if (text.isNotBlank() && editing == null) {
            engine.sendTyping(chatId, true)
            delay(4_000)
            engine.sendTyping(chatId, false)
        }
    }
    DisposableEffect(chatId) {
        onDispose {
            engine.saveDraft(chatId, if (editingNow != null) stash.orEmpty() else text)
            engine.sendTyping(chatId, false)
            recorder.cancel()
        }
    }
    LaunchedEffect(recording) {
        while (recording) {
            recordSeconds = recorder.elapsedSeconds()
            delay(200)
        }
    }

    val pickMedia = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch {
                val caption = text.takeIf { it.isNotBlank() }
                Attachments.prepare(context, uri, caption)?.let {
                    engine.sendFile(chatId, it.file, it.kind, replyTo)
                    text = ""
                    onClearReply()
                }
            }
        }
    }
    val pickDocument = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch {
                Attachments.prepare(context, uri, null, asDocument = true)?.let {
                    engine.sendFile(chatId, it.file, it.kind, replyTo)
                    onClearReply()
                }
            }
        }
    }
    val askMic = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) recording = recorder.start()
    }

    Column(
        modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .imePadding()
            .padding(horizontal = 10.dp, vertical = 8.dp),
    ) {
        AnimatedVisibility(
            visible = attachOpen,
            enter = fadeIn(Motion.quick()) + expandVertically(Motion.panel(), expandFrom = Alignment.Bottom),
            exit = fadeOut(Motion.closing(Motion.QUICK)) + shrinkVertically(Motion.closing(Motion.PANEL), shrinkTowards = Alignment.Bottom),
        ) {
            Row(
                Modifier
                    .padding(bottom = 8.dp)
                    .glass(haze, Radius.menu)
                    .padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                AttachChoice("Photos & videos", Icons.Rounded.Photo) {
                    attachOpen = false
                    pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
                }
                AttachChoice("Document", Icons.Rounded.Description) {
                    attachOpen = false
                    pickDocument.launch(arrayOf("*/*"))
                }
            }
        }
        AnimatedVisibility(
            visible = mentionQuery != null && members.isNotEmpty(),
            enter = fadeIn(Motion.quick()) + expandVertically(Motion.panel(), expandFrom = Alignment.Bottom),
            exit = fadeOut(Motion.closing(Motion.QUICK)) + shrinkVertically(Motion.closing(Motion.PANEL), shrinkTowards = Alignment.Bottom),
        ) {
            MentionSuggestions(members, mentionQuery.orEmpty(), me, names, haze) { name, wire ->
                val q = mentionQuery ?: return@MentionSuggestions
                text = text.dropLast(q.length + 1) + "@$name "
                picked[name] = wire
            }
        }
        AnimatedVisibility(
            visible = preview != null,
            enter = fadeIn(Motion.quick()) + expandVertically(Motion.panel(), expandFrom = Alignment.Bottom),
            exit = fadeOut(Motion.closing(Motion.QUICK)) + shrinkVertically(Motion.closing(Motion.PANEL), shrinkTowards = Alignment.Bottom),
        ) {
            val shown = remember { mutableStateOf<OutgoingPreview?>(null) }
            preview?.let { shown.value = it }
            shown.value?.let { card ->
                ComposerLinkCard(card, haze) {
                    dismissed = card.url
                    preview = null
                }
            }
        }
        AnimatedVisibility(
            visible = editing != null,
            enter = fadeIn(Motion.quick()) + slideInVertically(Motion.panel()) { it / 2 },
            exit = fadeOut(Motion.closing(Motion.QUICK)) + slideOutVertically(Motion.closing(Motion.PANEL)) { it / 2 },
        ) {
            val shown = remember { mutableStateOf<MessageEntity?>(null) }
            editing?.let { shown.value = it }
            shown.value?.let { message ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(bottom = 6.dp)
                        .glass(haze, Radius.menu)
                        .padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Edit, null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Editing message", color = colors.text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                        Text(
                            message.text.orEmpty(),
                            color = colors.secondary,
                            fontSize = 13.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    GlyphButton(Icons.Rounded.Close, "Cancel edit", tint = colors.secondary, onClick = onClearEdit)
                }
            }
        }
        AnimatedVisibility(
            visible = replyTo != null,
            enter = fadeIn(Motion.quick()) + slideInVertically(Motion.panel()) { it / 2 },
            exit = fadeOut(Motion.closing(Motion.QUICK)) + slideOutVertically(Motion.closing(Motion.PANEL)) { it / 2 },
        ) {
            val shown = remember { mutableStateOf<Pair<MessageEntity, String?>?>(null) }
            replyTo?.let { shown.value = it to replyName }
            shown.value?.let { (message, name) ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(bottom = 6.dp)
                        .glass(haze, Radius.menu)
                        .padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.width(3.dp).heightIn(min = 34.dp).background(colors.accent, Radius.pill))
                    Spacer(Modifier.width(10.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Replying to ${name ?: ""}", color = colors.text, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 1)
                        Text(
                            Engine.previewText(message),
                            color = colors.secondary,
                            fontSize = 13.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    GlyphButton(Icons.Rounded.Close, "Cancel reply", tint = colors.secondary, onClick = onClearReply)
                }
            }
        }
        Row(verticalAlignment = Alignment.Bottom) {
            Row(
                Modifier
                    .weight(1f)
                    .heightIn(min = 50.dp)
                    .glass(haze, 25.dp)
                    .padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AnimatedContent(
                    targetState = recording,
                    transitionSpec = { fadeIn(Motion.quick()).togetherWith(fadeOut(Motion.closing(Motion.QUICK))) },
                    modifier = Modifier.weight(1f),
                    label = "composer",
                ) { isRecording ->
                    if (isRecording) {
                        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(vertical = 3.dp)) {
                            GlyphButton(Icons.Rounded.Delete, "Discard", tint = colors.danger) {
                                recorder.cancel()
                                recording = false
                            }
                            RecordingDot()
                            Spacer(Modifier.width(8.dp))
                            Text(duration(recordSeconds), color = colors.text, fontSize = 16.sp)
                            Spacer(Modifier.width(8.dp))
                            Text("Recording", color = colors.secondary, fontSize = 14.sp)
                        }
                    } else {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            val turn by androidx.compose.animation.core.animateFloatAsState(
                                if (attachOpen) 45f else 0f,
                                Motion.quick(),
                                label = "plus",
                            )
                            Box(Modifier.graphicsLayer { rotationZ = turn }) {
                                GlyphButton(Icons.Rounded.Add, "Attach", tint = colors.secondary) { attachOpen = !attachOpen }
                            }
                            BasicTextField(
                                value = text,
                                onValueChange = { text = it },
                                textStyle = TextStyle(color = colors.text, fontSize = 16.sp, lineHeight = 21.sp),
                                cursorBrush = SolidColor(colors.text),
                                maxLines = 6,
                                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                                modifier = Modifier.weight(1f).padding(vertical = 13.dp, horizontal = 2.dp),
                                decorationBox = { inner ->
                                    if (text.isEmpty()) Text("Message", color = colors.dim, fontSize = 16.sp)
                                    inner()
                                },
                            )
                        }
                    }
                }
            }
            Spacer(Modifier.width(8.dp))
            val sendMode = text.isNotBlank() || recording || editing != null
            Box(
                Modifier
                    .size(50.dp)
                    .clip(Radius.pill)
                    .background(colors.accent)
                    .pressable {
                        when {
                            recording -> {
                                recording = false
                                recorder.finish()?.let { (path, seconds) ->
                                    val voice = Attachments.voice(path, seconds)
                                    engine.sendFile(chatId, voice.file, voice.kind, replyTo)
                                    onClearReply()
                                }
                            }
                            editing != null -> if (text.isNotBlank()) sendTyped()
                            text.isNotBlank() -> sendTyped()
                            else -> {
                                attachOpen = false
                                val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
                                    PackageManager.PERMISSION_GRANTED
                                if (granted) recording = recorder.start() else askMic.launch(Manifest.permission.RECORD_AUDIO)
                            }
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                AnimatedContent(
                    targetState = sendMode,
                    transitionSpec = {
                        (fadeIn(Motion.quick()) + scaleIn(Motion.quick(), initialScale = 0.6f))
                            .togetherWith(fadeOut(Motion.closing(Motion.QUICK)) + scaleOut(Motion.closing(Motion.QUICK), targetScale = 0.6f))
                    },
                    label = "send",
                ) { send ->
                    Icon(
                        when {
                            editing != null -> Icons.Rounded.Check
                            send -> Icons.AutoMirrored.Rounded.Send
                            else -> Icons.Rounded.Mic
                        },
                        when {
                            editing != null -> "Save edit"
                            send -> "Send"
                            else -> "Record a voice message"
                        },
                        tint = colors.onAccent,
                        modifier = Modifier.size(24.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun RecordingDot() {
    val colors = Zeus.colors
    val pulse = androidx.compose.animation.core.rememberInfiniteTransition(label = "rec")
    val alpha by pulse.animateFloat(
        1f,
        0.3f,
        androidx.compose.animation.core.infiniteRepeatable(
            androidx.compose.animation.core.tween(600, easing = Motion.InOut),
            androidx.compose.animation.core.RepeatMode.Reverse,
        ),
        label = "dot",
    )
    Box(Modifier.size(10.dp).graphicsLayer { this.alpha = alpha }.clip(Radius.pill).background(colors.danger))
}

@Composable
private fun AttachChoice(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, onClick: () -> Unit) {
    val colors = Zeus.colors
    Column(
        Modifier
            .width(110.dp)
            .clip(RoundedCornerShape(Radius.medium))
            .pressable(onClick)
            .padding(vertical = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(46.dp).clip(Radius.pill).background(colors.tintSelected), contentAlignment = Alignment.Center) {
            Icon(icon, null, tint = colors.text)
        }
        Spacer(Modifier.size(6.dp))
        Text(label, color = colors.text, fontSize = 12.sp)
    }
}

/** `snapshotFlow`, named so the import stays obvious. */
private fun <T> snapshotFlowSafe(block: () -> T) = androidx.compose.runtime.snapshotFlow(block)
