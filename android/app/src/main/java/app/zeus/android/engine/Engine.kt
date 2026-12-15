package app.zeus.android.engine

import android.content.Context
import android.os.Build
import app.zeus.android.data.ChatEntity
import app.zeus.android.data.ContactEntity
import app.zeus.android.data.MessageEntity
import app.zeus.android.data.ReactionEntity
import app.zeus.android.data.Status
import app.zeus.android.data.ZeusDatabase
import app.zeus.android.diag.Logs
import app.zeus.android.notify.Notifier
import app.zeus.android.data.MemberEntity
import app.zeus.core.ChatChange
import app.zeus.core.ChatRecord
import app.zeus.core.GroupInfo
import app.zeus.core.Mention
import app.zeus.core.OutgoingPreview
import app.zeus.core.PinFor
import app.zeus.core.ContactName
import app.zeus.core.CoreException
import app.zeus.core.CoreListener
import app.zeus.core.Delivery
import app.zeus.core.LinkState
import app.zeus.core.MessageKind
import app.zeus.core.MessageRecord
import app.zeus.core.OutgoingFile
import app.zeus.core.ZeusCore
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** A request for older messages from the phone. */
sealed interface Older {
    data object Loading : Older
    /** `more` is false once the phone says it has nothing older. */
    data class Done(val more: Boolean) : Older
}

/** Someone typing in a chat, and until when we believe it. */
data class Typing(val sender: String, val until: Long)

/**
 * The app's side of the engine: keeps the Rust core, files what it reports
 * into the database, and runs what the person asks for off the main thread.
 */
class Engine(private val context: Context, val db: ZeusDatabase) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val writes = Mutex()
    private var core: ZeusCore? = null

    /** Profile pictures, fetched as avatars come on screen. */
    val avatars = Avatars(context, scope) { core?.takeIf { _link.value == LinkState.Connected } }
    private val notifier = Notifier(context, this)

    private val _link = MutableStateFlow<LinkState>(LinkState.Starting)
    val link: StateFlow<LinkState> = _link.asStateFlow()

    private val _qr = MutableStateFlow<String?>(null)
    val qr: StateFlow<String?> = _qr.asStateFlow()

    private val _pairCode = MutableStateFlow<String?>(null)
    val pairCode: StateFlow<String?> = _pairCode.asStateFlow()

    private val _me = MutableStateFlow<Pair<String, String?>?>(null)
    val me: StateFlow<Pair<String, String?>?> = _me.asStateFlow()

    private val _sync = MutableStateFlow<Int?>(null)
    /** History sync progress while the phone is sending it, else null. */
    val sync: StateFlow<Int?> = _sync.asStateFlow()

    private val _typing = MutableStateFlow<Map<String, Typing>>(emptyMap())
    val typing: StateFlow<Map<String, Typing>> = _typing.asStateFlow()

    private val _older = MutableStateFlow<Map<String, Older>>(emptyMap())
    /** Where each chat's request for older messages stands. */
    val older: StateFlow<Map<String, Older>> = _older.asStateFlow()
    private val olderTimeouts = mutableMapOf<String, Job>()

    /** Errors worth a toast. */
    val errors = Channel<String>(Channel.BUFFERED)

    /** The chat on screen, and whether the app is in front. */
    @Volatile var openChat: String? = null
        private set
    @Volatile var foreground = false
        private set

    private val prefs = context.getSharedPreferences("zeus", Context.MODE_PRIVATE)
    val linkedBefore: Boolean get() = prefs.getBoolean("linked", false)

    private val listener = object : CoreListener {
        override fun onLinkState(state: LinkState) {
            if (_link.value != state) Logs.i(TAG, "link: ${state.describe()}")
            _link.value = state
            avatars.setConnected(state == LinkState.Connected)
            when (state) {
                LinkState.Connected -> {
                    prefs.edit().putBoolean("linked", true).apply()
                    _qr.value = null
                    _pairCode.value = null
                    if (foreground) core?.setOnline(true)
                }
                LinkState.LoggedOut -> scope.launch { forgetAccount() }
                else -> {}
            }
        }

        override fun onQrCode(code: String) {
            _qr.value = code
        }

        override fun onPairCode(code: String) {
            _pairCode.value = code
        }

        override fun onMe(id: String, name: String?) {
            _me.value = id to name
            prefs.edit().putString("me", id).putString("me_name", name).apply()
        }

        override fun onChats(chats: List<ChatRecord>) {
            Logs.d(TAG, "${chats.size} chats from the phone")
            scope.launch { fileChats(chats) }
        }

        override fun onMessages(messages: List<MessageRecord>, live: Boolean) {
            Logs.d(TAG, "${messages.size} messages, live=$live")
            scope.launch { fileMessages(messages, live) }
        }

        override fun onReceipt(chat: String, ids: List<String>, status: Delivery) {
            scope.launch {
                val rank = status.rank()
                db.messages().raiseStatus(chat, ids, rank)
                db.chats().raisePreviewStatus(chat, rank)
            }
        }

        override fun onReaction(chat: String, target: String, sender: String, emoji: String) {
            scope.launch {
                if (emoji.isEmpty()) {
                    db.messages().removeReaction(chat, target, sender)
                } else {
                    db.messages().upsertReaction(ReactionEntity(chat, target, sender, emoji))
                }
            }
        }

        override fun onRevoked(chat: String, id: String) {
            scope.launch { db.messages().revoke(chat, id) }
        }

        override fun onEdited(chat: String, id: String, text: String) {
            scope.launch { db.messages().edit(chat, id, text) }
        }

        override fun onNames(names: List<ContactName>) {
            scope.launch {
                db.chats().upsertContacts(names.map { ContactEntity(it.id, it.name) })
            }
        }

        override fun onTyping(chat: String, sender: String, typing: Boolean) {
            _typing.update { now ->
                if (typing) {
                    now + (chat to Typing(sender, System.currentTimeMillis() + 6_000))
                } else {
                    now - chat
                }
            }
        }

        override fun onSyncProgress(percent: UInt, syncing: Boolean) {
            val next = if (syncing) percent.toInt() else null
            if (next == null && _sync.value != null) Logs.i(TAG, "history sync finished")
            if (next != null && _sync.value == null) Logs.i(TAG, "history sync started")
            _sync.value = next
        }

        override fun onPictureChanged(id: String, removed: Boolean) {
            avatars.changed(id, removed)
        }

        override fun onChatChanged(chat: String, change: ChatChange) {
            Logs.d(TAG, "chat change: ${change::class.simpleName}")
            scope.launch { applyChatChange(chat, change) }
        }

        override fun onStarred(chat: String, id: String, starred: Boolean) {
            scope.launch { db.messages().setStarred(chat, id, starred) }
        }

        override fun onDeletedForMe(chat: String, id: String) {
            scope.launch { removeLocally(chat, id) }
        }

        override fun onMessagePinned(chat: String, id: String, until: Long) {
            scope.launch { db.messages().setPinnedUntil(chat, id, until) }
        }

        override fun onOlderDone(chat: String, received: UInt, more: Boolean?) {
            Logs.i(TAG, "older messages: $received, more=$more")
            synchronized(olderTimeouts) { olderTimeouts.remove(chat)?.cancel() }
            _older.update { it + (chat to Older.Done(more ?: (received > 0u))) }
        }
    }

    init {
        val me = prefs.getString("me", null)
        if (me != null) _me.value = me to prefs.getString("me_name", null)
        // Typing that never got its "paused" fades on its own.
        scope.launch {
            while (true) {
                delay(2_000)
                val now = System.currentTimeMillis()
                _typing.update { map -> map.filterValues { it.until > now } }
            }
        }
    }

    /** Starts the engine once; safe to call again. */
    fun start() {
        if (core != null) return
        try {
            System.loadLibrary("zeus_core")
            val name = "Zeus (${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL})"
            app.zeus.core.setVerboseLogging(prefs.getBoolean("verbose_logs", false))
            core = ZeusCore(
                File(context.filesDir, "engine").path,
                Logs.dir(context).path,
                name,
                listener,
            ).also { it.start() }
            Logs.i(TAG, "engine started")
        } catch (error: Throwable) {
            Logs.e(TAG, "engine failed to start", error)
            _link.value = LinkState.Failed("The WhatsApp engine could not start: ${error.message}")
        }
    }

    /** A one-line state summary for an exported log; no names or numbers. */
    suspend fun summary(): String = withContext(Dispatchers.IO) {
        val chats = db.chats().count()
        val messages = db.messages().count()
        val pictures = avatars.files.value.size
        "Link: ${_link.value.describe()}\nLinked before: $linkedBefore\nChats: $chats, messages: $messages, pictures: $pictures\n" +
            "History sync: ${_sync.value?.let { "$it%" } ?: "idle"}\nIn front: $foreground"
    }

    fun setForeground(value: Boolean) {
        Logs.d(TAG, "foreground=$value")
        foreground = value
        core?.setOnline(value)
        if (value) openChat?.let { markRead(it) }
    }

    fun setOpenChat(chat: String?) {
        openChat = chat
        if (chat != null) {
            notifier.cancel(chat)
            markRead(chat)
        }
    }

    suspend fun linkWithPhone(phone: String): Result<String> = withContext(Dispatchers.IO) {
        val core = core ?: return@withContext Result.failure(IllegalStateException("Not started"))
        try {
            Result.success(core.linkWithPhoneNumber(phone).also { _pairCode.value = it })
        } catch (error: CoreException) {
            Result.failure(Exception(error.reason()))
        }
    }

    /**
     * Sends text, shown at once and confirmed when WhatsApp takes it.
     * `mentions` are members' wire ids (and [MENTION_ALL]); `preview` is the
     * link card read for a link in the text.
     */
    fun sendText(
        chat: String,
        text: String,
        replyTo: MessageEntity?,
        mentions: List<String> = emptyList(),
        preview: OutgoingPreview? = null,
    ) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        scope.launch {
            val local = pending(chat, MessageKind.TEXT, trimmed, replyTo?.id).copy(
                linkUrl = preview?.url,
                linkTitle = preview?.title,
                linkDescription = preview?.description,
                thumbnail = preview?.thumbnail,
                mentions = mentions.filter { it != MENTION_ALL }.joinToString("\n") { wire ->
                    "${wire.substringBefore('@')}=$wire"
                }.ifEmpty { null },
                mentionsAll = MENTION_ALL in mentions,
            )
            fileOutgoing(local)
            try {
                val sent = requireCore().sendRichText(chat, trimmed, replyTo?.toRecord(), mentions, preview)
                replaceOutgoing(local, sent, null)
            } catch (error: Exception) {
                failed(local, error)
            }
        }
    }

    /** Sends a prepared attachment (see `media/Attachments.kt`). */
    fun sendFile(chat: String, file: OutgoingFile, kind: MessageKind, replyTo: MessageEntity?) {
        scope.launch {
            val local = pending(chat, kind, file.caption, replyTo?.id).copy(
                mime = file.mime,
                fileName = file.fileName,
                width = file.width.toInt(),
                height = file.height.toInt(),
                seconds = file.seconds.toInt(),
                thumbnail = file.thumbnail,
                localPath = file.path,
            )
            fileOutgoing(local)
            try {
                val sent = requireCore().sendMedia(chat, file, replyTo?.toRecord())
                replaceOutgoing(local, sent, file.path)
            } catch (error: Exception) {
                failed(local, error)
            }
        }
    }

    /** Reacts to a message; the same emoji again takes it back. */
    fun react(message: MessageEntity, emoji: String) {
        scope.launch {
            val me = _me.value?.first.orEmpty()
            val current = db.messages().reactionOf(message.chat, message.id, me)
            val next = if (current == emoji) "" else emoji
            if (next.isEmpty()) {
                db.messages().removeReaction(message.chat, message.id, me)
            } else {
                db.messages().upsertReaction(ReactionEntity(message.chat, message.id, me, next))
            }
            try {
                requireCore().sendReaction(message.toRecord(), next)
            } catch (error: Exception) {
                errors.trySend("Reaction not sent: ${error.reasonText()}")
            }
        }
    }

    private val downloads = mutableMapOf<String, Job>()

    /** Fetches a message's attachment into the app's media folder. */
    fun download(message: MessageEntity) {
        val media = message.media ?: return
        val key = "${message.chat}/${message.id}"
        synchronized(downloads) {
            if (downloads[key]?.isActive == true) return
            downloads[key] = scope.launch {
                try {
                    val dir = File(context.filesDir, "media/${safe(message.chat)}").apply { mkdirs() }
                    val file = File(dir, "${safe(message.id)}.${extension(message)}")
                    if (!file.exists()) requireCore().downloadMedia(media, file.path)
                    db.messages().setLocalPath(message.chat, message.id, file.path)
                } catch (error: Exception) {
                    Logs.w(TAG, "download failed: ${error.reasonText()}")
                    errors.trySend("Could not download: ${error.reasonText()}")
                } finally {
                    synchronized(downloads) { downloads.remove(key) }
                }
            }
        }
    }

    fun isDownloading(message: MessageEntity): Boolean =
        synchronized(downloads) { downloads["${message.chat}/${message.id}"]?.isActive == true }

    fun sendTyping(chat: String, typing: Boolean) {
        core?.sendTyping(chat, typing)
    }

    fun saveDraft(chat: String, draft: String) {
        scope.launch { db.chats().setDraft(chat, draft.ifBlank { null }) }
    }

    /** Sends the receipts a chat owes, then clears its unread count. */
    fun markRead(chat: String) {
        if (!foreground) return
        scope.launch {
            val owed = db.messages().owedReceipts(chat).ifEmpty {
                val unread = db.chats().get(chat)?.unread ?: 0
                if (unread > 0) db.messages().newestIncoming(chat, unread) else emptyList()
            }
            val marked = db.chats().get(chat)?.markedUnread == true
            db.chats().clearUnread(chat)
            db.messages().clearOwed(chat)
            notifier.cancel(chat)
            // Opening a chat marked unread clears the mark on the phone too.
            if (marked) core?.let { core ->
                runCatching { core.setChatRead(chat, true, db.messages().newest(chat)?.toRecord()) }
                    .onFailure { Logs.w(TAG, "read mark not synced: ${it.message}") }
            }
            if (owed.isEmpty()) return@launch
            val group = chat.endsWith("@g.us")
            val core = core ?: return@launch
            owed.groupBy { if (group) it.sender else null }.forEach { (sender, messages) ->
                runCatching { core.markRead(chat, sender, messages.map { it.id }) }
                    .onFailure { Logs.w(TAG, "receipts not sent: ${it.message}") }
            }
        }
    }

    /** Called from a notification's Reply action. */
    fun replyFromNotification(chat: String, text: String) {
        sendText(chat, text, null)
        scope.launch {
            db.messages().clearOwed(chat)
            db.chats().clearUnread(chat)
        }
    }

    fun markReadFromNotification(chat: String) {
        val wasForeground = foreground
        foreground = true
        markRead(chat)
        foreground = wasForeground
    }

    suspend fun logout() = withContext(Dispatchers.IO) {
        // The engine reports LoggedOut, which forgets the account.
        val unlinked = runCatching { core?.logout() }.isSuccess && core != null
        if (!unlinked) forgetAccount()
    }

    private val forgetting = Mutex()

    private suspend fun forgetAccount() = forgetting.withLock {
        if (!prefs.contains("linked") && _me.value == null && core == null) return@withLock
        prefs.edit().remove("linked").remove("me").remove("me_name").apply()
        _me.value = null
        db.clearAllTables()
        File(context.filesDir, "media").deleteRecursively()
        avatars.clear()
        Logs.i(TAG, "account forgotten")
        notifier.cancelAll()
        // A fresh engine shows a new QR code.
        core?.stop()
        core = null
        start()
    }

    // Message and chat actions -------------------------------------------

    /** Runs one action on the engine, with a toast when it fails. */
    private fun act(what: String, block: suspend (ZeusCore) -> Unit) {
        scope.launch {
            try {
                block(requireCore())
            } catch (error: Exception) {
                Logs.w(TAG, "$what failed: ${error.reasonText()}")
                errors.trySend("Could not ${what}: ${error.reasonText()}")
            }
        }
    }

    /** Edits one of our texts; WhatsApp allows it for 15 minutes. */
    fun edit(message: MessageEntity, text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty() || trimmed == message.text) return
        act("edit the message") { core ->
            core.editText(message.toRecord(), trimmed)
            db.messages().edit(message.chat, message.id, trimmed)
            refreshPreview(message.chat)
        }
    }

    fun deleteForEveryone(message: MessageEntity) {
        act("delete the message") { core ->
            core.deleteForEveryone(message.toRecord())
            db.messages().revoke(message.chat, message.id)
            message.localPath?.let { File(it).takeIf { file -> file.startsWith(context.filesDir) }?.delete() }
            refreshPreview(message.chat)
        }
    }

    fun deleteForMe(message: MessageEntity) {
        scope.launch {
            if (message.id.startsWith("local-") || message.status == Status.FAILED) {
                removeLocally(message.chat, message.id)
                return@launch
            }
            try {
                requireCore().deleteForMe(message.toRecord())
                removeLocally(message.chat, message.id)
            } catch (error: Exception) {
                Logs.w(TAG, "delete for me failed: ${error.reasonText()}")
                errors.trySend("Could not delete the message: ${error.reasonText()}")
            }
        }
    }

    /** Sends a copy of a message to each chat, marked as forwarded. */
    fun forward(message: MessageEntity, chats: List<String>) {
        scope.launch {
            for (chat in chats) {
                try {
                    val sent = requireCore().forward(message.toRecord(), message.media, chat)
                    val entity = sent.toEntity(unreadLive = false).copy(thumbnail = sent.thumbnail ?: message.thumbnail)
                    fileOutgoing(entity)
                } catch (error: Exception) {
                    Logs.w(TAG, "forward failed: ${error.reasonText()}")
                    errors.trySend("Not forwarded: ${error.reasonText()}")
                }
            }
        }
    }

    fun setStarred(message: MessageEntity, starred: Boolean) {
        scope.launch { db.messages().setStarred(message.chat, message.id, starred) }
        act(if (starred) "star the message" else "unstar the message") { core ->
            core.setStarred(message.toRecord(), starred)
        }
    }

    /** Pins a message for everyone in the chat, or unpins it with null. */
    fun pinMessage(message: MessageEntity, duration: PinFor?) {
        act(if (duration != null) "pin the message" else "unpin the message") { core ->
            core.setMessagePinned(message.toRecord(), duration != null, duration ?: PinFor.WEEK)
            val seconds = when (duration) {
                PinFor.DAY -> 86_400L
                PinFor.WEEK -> 7 * 86_400L
                PinFor.MONTH -> 30 * 86_400L
                null -> 0L
            }
            db.messages().setPinnedUntil(message.chat, message.id, if (seconds == 0L) 0 else now() + seconds)
        }
    }

    fun setChatPinned(chat: String, pinned: Boolean) {
        act(if (pinned) "pin the chat" else "unpin the chat") { core ->
            core.setChatPinned(chat, pinned)
            db.chats().setPinned(chat, pinned)
        }
    }

    /** Mutes until `until` (Unix seconds), always with -1, or unmutes with 0. */
    fun setChatMuted(chat: String, until: Long) {
        act(if (until == 0L) "unmute the chat" else "mute the chat") { core ->
            core.setChatMuted(chat, until)
            db.chats().setMuted(chat, until)
        }
    }

    fun setChatArchived(chat: String, archived: Boolean) {
        act(if (archived) "archive the chat" else "unarchive the chat") { core ->
            core.setChatArchived(chat, archived, db.messages().newest(chat)?.toRecord())
            db.chats().setArchived(chat, archived)
        }
    }

    /** Marks a chat unread (the dot), or read with receipts. */
    fun setChatUnread(chat: String, unread: Boolean) {
        if (!unread) {
            val wasForeground = foreground
            foreground = true
            markRead(chat)
            foreground = wasForeground
        }
        act(if (unread) "mark the chat unread" else "mark the chat read") { core ->
            core.setChatRead(chat, !unread, db.messages().newest(chat)?.toRecord())
            if (unread) db.chats().setMarkedUnread(chat, true) else db.chats().clearUnread(chat)
        }
    }

    /** Deletes a chat here, on the phone and on other linked devices. */
    fun deleteChat(chat: String) {
        act("delete the chat") { core ->
            core.deleteChat(chat, db.messages().newest(chat)?.toRecord())
            removeChatLocally(chat, Long.MAX_VALUE, deleteRow = true)
        }
    }

    /** Asks the phone for older messages than the oldest one here. */
    fun fetchOlder(chat: String) {
        if (_older.value[chat] == Older.Loading) return
        scope.launch {
            val oldest = db.messages().oldest(chat)
            if (oldest == null) {
                _older.update { it + (chat to Older.Done(false)) }
                return@launch
            }
            _older.update { it + (chat to Older.Loading) }
            try {
                requireCore().fetchOlder(oldest.toRecord(), OLDER_BATCH.toUInt())
                // The phone may never answer, for instance when it is offline.
                val timeout = scope.launch {
                    delay(30_000)
                    if (_older.value[chat] == Older.Loading) {
                        Logs.i(TAG, "older messages: no answer from the phone")
                        _older.update { it + (chat to Older.Done(true)) }
                        errors.trySend("Your phone didn't send older messages. Keep it online and try again.")
                    }
                }
                synchronized(olderTimeouts) { olderTimeouts.put(chat, timeout)?.cancel() }
            } catch (error: Exception) {
                Logs.w(TAG, "older messages failed: ${error.reasonText()}")
                _older.update { it + (chat to Older.Done(true)) }
                errors.trySend("Could not ask for older messages: ${error.reasonText()}")
            }
        }
    }

    /** Fetches a group's details and members into the database. */
    suspend fun loadGroupInfo(chat: String): Result<GroupInfo> = withContext(Dispatchers.IO) {
        try {
            val info = requireCore().groupInfo(chat)
            db.chats().setGroupInfo(chat, info.subject, info.description)
            db.chats().replaceMembers(chat, info.members.map { MemberEntity(chat, it.id, it.wireId, it.admin) })
            Result.success(info)
        } catch (error: Exception) {
            Logs.w(TAG, "group info failed: ${error.reasonText()}")
            Result.failure(Exception(error.reasonText()))
        }
    }

    /** A contact's About text, when they share it. */
    suspend fun about(id: String): String? = withContext(Dispatchers.IO) {
        runCatching { requireCore().about(id) }.getOrNull()
    }

    private suspend fun applyChatChange(chat: String, change: ChatChange) {
        val chats = db.chats()
        if (chats.get(chat) == null && change !is ChatChange.Deleted && change !is ChatChange.Cleared) {
            chats.upsert(listOf(ChatEntity(chat, isGroup = chat.endsWith("@g.us"))))
        }
        when (change) {
            is ChatChange.Pinned -> chats.setPinned(chat, change.pinned)
            is ChatChange.Muted -> chats.setMuted(chat, change.until)
            is ChatChange.Archived -> chats.setArchived(chat, change.archived)
            is ChatChange.Read -> if (change.read) {
                chats.clearUnread(chat)
                db.messages().clearOwed(chat)
                notifier.cancel(chat)
            } else {
                chats.setMarkedUnread(chat, true)
            }
            is ChatChange.Deleted -> removeChatLocally(chat, change.through, deleteRow = true)
            is ChatChange.Cleared -> removeChatLocally(chat, change.through, deleteRow = false)
        }
    }

    private suspend fun removeLocally(chat: String, id: String) = writes.withLock {
        val message = db.messages().get(chat, id) ?: return@withLock
        db.messages().delete(chat, id)
        db.messages().removeReactionsOf(chat, id)
        message.localPath?.let { path ->
            File(path).takeIf { it.startsWith(File(context.filesDir, "media")) }?.delete()
        }
        refreshPreviewLocked(chat)
    }

    private suspend fun removeChatLocally(chat: String, through: Long, deleteRow: Boolean) = writes.withLock {
        db.messages().deleteThrough(chat, through)
        val left = db.messages().countIn(chat)
        if (left == 0) {
            db.messages().deleteReactions(chat)
            File(context.filesDir, "media/${safe(chat)}").deleteRecursively()
        }
        if (deleteRow && left == 0) {
            db.chats().delete(chat)
            db.chats().clearMembers(chat)
        } else {
            refreshPreviewLocked(chat)
        }
        notifier.cancel(chat)
    }

    private suspend fun refreshPreview(chat: String) = writes.withLock { refreshPreviewLocked(chat) }

    /** Points the chat list's line at the newest message left. */
    private suspend fun refreshPreviewLocked(chat: String) {
        val old = db.chats().get(chat) ?: return
        val newest = db.messages().page(chat, 1).first().firstOrNull()
        if (newest == null) {
            db.chats().clearPreview(chat)
            return
        }
        db.chats().upsert(
            listOf(
                old.copy(
                    preview = previewText(newest),
                    previewKind = newest.kind,
                    previewFromMe = newest.fromMe,
                    previewStatus = newest.status,
                    previewSender = if (old.isGroup && !newest.fromMe) newest.sender else null,
                ),
            ),
        )
    }

    // Filing ---------------------------------------------------------------

    private suspend fun fileChats(chats: List<ChatRecord>) = writes.withLock {
        val dao = db.chats()
        val rows = chats.map { record ->
            val old = dao.get(record.id)
            (old ?: ChatEntity(record.id)).copy(
                name = record.name ?: old?.name,
                timestamp = maxOf(record.timestamp, old?.timestamp ?: 0),
                unread = record.unread.toInt(),
                archived = record.archived,
                pinned = record.pinned,
                mutedUntil = record.mutedUntil,
                isGroup = record.isGroup,
            )
        }
        dao.upsert(rows)
    }

    private suspend fun fileMessages(records: List<MessageRecord>, live: Boolean) {
        val toNotify = mutableSetOf<String>()
        writes.withLock {
            val byChat = records.groupBy { it.chat }
            for ((chat, messages) in byChat) {
                val reading = live && foreground && openChat == chat
                val entities = messages.map { record ->
                    record.toEntity(unreadLive = live && !record.fromMe && !reading)
                }
                val inserted = db.messages().insertNew(entities)
                val fresh = entities.filterIndexed { index, _ -> inserted.getOrNull(index) != -1L }
                if (fresh.isEmpty()) continue
                val newest = fresh.maxBy { it.timestamp }
                val old = db.chats().get(chat)
                val unreadAdd = if (live) fresh.count { !it.fromMe && !reading } else 0
                val showsNewest = old == null || newest.timestamp >= old.timestamp
                val row = (old ?: ChatEntity(chat, isGroup = chat.endsWith("@g.us"))).let { base ->
                    val withPreview = if (showsNewest) {
                        base.copy(
                            timestamp = newest.timestamp,
                            preview = previewText(newest),
                            previewKind = newest.kind,
                            previewFromMe = newest.fromMe,
                            previewStatus = newest.status,
                            previewSender = if (base.isGroup && !newest.fromMe) newest.sender else null,
                        )
                    } else {
                        base
                    }
                    withPreview.copy(
                        unread = withPreview.unread + unreadAdd,
                        // A new message brings an archived chat back, as on the phone.
                        archived = if (live && !newest.fromMe) false else withPreview.archived,
                    )
                }
                db.chats().upsert(listOf(row))
                for (message in fresh) {
                    message.senderName?.let { name ->
                        if (!message.fromMe && !message.sender.endsWith("@g.us")) {
                            if (db.chats().contactName(message.sender) == null && chat.endsWith("@g.us")) {
                                db.chats().upsertContacts(listOf(ContactEntity(message.sender, name)))
                            }
                        }
                    }
                }
                if (live && unreadAdd > 0 && row.mutedUntil < System.currentTimeMillis() / 1000) {
                    toNotify += chat
                }
                if (reading) markRead(chat)
                // Clear "typing" once their message lands.
                _typing.update { it - chat }
                // Photos and stickers fetch on their own, as WhatsApp does on Wi-Fi.
                if (live) {
                    fresh.filter { it.kind == KIND_IMAGE || it.kind == KIND_STICKER }
                        .forEach { download(it) }
                } else {
                    fresh.filter { it.kind == KIND_STICKER }.take(20).forEach { download(it) }
                }
            }
        }
        toNotify.forEach { notifier.show(it) }
    }

    private suspend fun fileOutgoing(message: MessageEntity) = writes.withLock {
        db.messages().upsert(message)
        val old = db.chats().get(message.chat) ?: ChatEntity(message.chat, isGroup = message.chat.endsWith("@g.us"))
        db.chats().upsert(
            listOf(
                old.copy(
                    timestamp = message.timestamp,
                    preview = previewText(message),
                    previewKind = message.kind,
                    previewFromMe = true,
                    previewStatus = message.status,
                    previewSender = null,
                    archived = false,
                    draft = null,
                ),
            ),
        )
    }

    private suspend fun replaceOutgoing(local: MessageEntity, sent: MessageRecord, path: String?) = writes.withLock {
        db.messages().delete(local.chat, local.id)
        val entity = sent.toEntity(unreadLive = false).copy(
            localPath = path ?: local.localPath,
            timestamp = local.timestamp,
            thumbnail = sent.thumbnail ?: local.thumbnail,
        )
        db.messages().upsert(entity)
        db.chats().raisePreviewStatus(local.chat, Status.SENT)
    }

    private suspend fun failed(local: MessageEntity, error: Exception) {
        Logs.w(TAG, "send failed: ${error.reasonText()}")
        db.messages().setStatus(local.chat, local.id, Status.FAILED)
        errors.trySend("Not sent: ${error.reasonText()}")
    }

    /** Sends a failed message again. */
    fun retry(message: MessageEntity) {
        scope.launch {
            db.messages().delete(message.chat, message.id)
            if (message.kind == KIND_TEXT) {
                val reply = message.quotedId?.let { db.messages().get(message.chat, it) }
                sendText(message.chat, message.text.orEmpty(), reply)
            } else {
                errors.trySend("Attach the file again to resend it")
            }
        }
    }

    private fun pending(chat: String, kind: MessageKind, text: String?, quoted: String?) = MessageEntity(
        chat = chat,
        id = "local-${UUID.randomUUID()}",
        sender = _me.value?.first.orEmpty(),
        senderName = null,
        fromMe = true,
        timestamp = System.currentTimeMillis() / 1000,
        kind = kind.ordinal,
        text = text,
        mime = null,
        fileName = null,
        seconds = 0,
        width = 0,
        height = 0,
        thumbnail = null,
        media = null,
        quotedId = quoted,
        status = Status.PENDING,
    )

    private fun requireCore(): ZeusCore = core ?: throw IllegalStateException("Not connected")

    companion object {
        private const val TAG = "ZeusEngine"
        /** How many older messages to ask the phone for at a time. */
        private const val OLDER_BATCH = 50
        /** The mention id for `@all`, as the engine reads it. */
        const val MENTION_ALL = "mention-all"

        fun now() = System.currentTimeMillis() / 1000
        val KIND_TEXT = MessageKind.TEXT.ordinal
        val KIND_IMAGE = MessageKind.IMAGE.ordinal
        val KIND_STICKER = MessageKind.STICKER.ordinal

        fun safe(name: String) = name.replace(Regex("[^A-Za-z0-9._-]"), "_")

        fun extension(message: MessageEntity): String {
            message.fileName?.substringAfterLast('.', "")?.takeIf { it.isNotEmpty() && it.length <= 5 }
                ?.let { return it }
            val mime = message.mime.orEmpty()
            return when {
                mime.contains("jpeg") -> "jpg"
                mime.contains("png") -> "png"
                mime.contains("webp") -> "webp"
                mime.contains("gif") -> "gif"
                mime.contains("mp4") -> "mp4"
                mime.contains("ogg") -> "ogg"
                mime.contains("mpeg") -> "mp3"
                mime.contains("pdf") -> "pdf"
                message.kind == MessageKind.IMAGE.ordinal -> "jpg"
                message.kind == MessageKind.STICKER.ordinal -> "webp"
                message.kind == MessageKind.VOICE.ordinal -> "ogg"
                message.kind == MessageKind.VIDEO.ordinal || message.kind == MessageKind.GIF.ordinal -> "mp4"
                else -> "bin"
            }
        }

        fun previewText(message: MessageEntity): String = when (MessageKind.entries[message.kind]) {
            MessageKind.TEXT -> message.text.orEmpty()
            MessageKind.IMAGE -> message.text ?: "Photo"
            MessageKind.VIDEO -> message.text ?: "Video"
            MessageKind.GIF -> "GIF"
            MessageKind.AUDIO -> "Audio"
            MessageKind.VOICE -> "Voice message"
            MessageKind.DOCUMENT -> message.fileName ?: "Document"
            MessageKind.STICKER -> "Sticker"
            MessageKind.LOCATION -> "Location"
            MessageKind.CONTACT -> "Contact: ${message.text.orEmpty()}"
            MessageKind.POLL -> "Poll: ${message.text?.lineSequence()?.firstOrNull().orEmpty()}"
            MessageKind.DELETED -> "This message was deleted"
            MessageKind.UNSUPPORTED -> "Message"
        }
    }
}

fun LinkState.describe(): String = when (this) {
    is LinkState.Banned -> "banned (${message})"
    is LinkState.Failed -> "failed (${message})"
    else -> this::class.simpleName ?: toString()
}

fun Delivery.rank(): Int = when (this) {
    Delivery.NONE -> Status.NONE
    Delivery.PENDING -> Status.PENDING
    Delivery.SENT -> Status.SENT
    Delivery.DELIVERED -> Status.DELIVERED
    Delivery.READ -> Status.READ
    Delivery.PLAYED -> Status.PLAYED
    Delivery.FAILED -> Status.FAILED
}

private fun Exception.reasonText(): String = when (this) {
    is CoreException -> reason()
    else -> message ?: toString()
}

fun CoreException.reason(): String = when (this) {
    is CoreException.Failed -> reason
    is CoreException.NotConnected -> "Not connected to WhatsApp"
}

fun MessageRecord.toEntity(unreadLive: Boolean) = MessageEntity(
    chat = chat,
    id = id,
    sender = sender,
    senderName = senderName,
    fromMe = fromMe,
    timestamp = timestamp,
    kind = kind.ordinal,
    text = text,
    mime = mime,
    fileName = fileName,
    seconds = seconds.toInt(),
    width = width.toInt(),
    height = height.toInt(),
    thumbnail = thumbnail,
    media = media,
    quotedId = quotedId,
    status = status.rank(),
    edited = edited,
    unreadLive = unreadLive,
    starred = starred,
    mentions = mentions.joinToString("\n") { "${it.user}=${it.id}" }.ifEmpty { null },
    mentionsAll = mentionsAll,
    linkUrl = linkUrl,
    linkTitle = linkTitle,
    linkDescription = linkDescription,
    forwarded = forwarded,
)

fun MessageEntity.toRecord() = MessageRecord(
    id = id,
    chat = chat,
    sender = sender,
    senderName = senderName,
    fromMe = fromMe,
    timestamp = timestamp,
    kind = MessageKind.entries[kind],
    text = text,
    mime = mime,
    fileName = fileName,
    seconds = seconds.toUInt(),
    width = width.toUInt(),
    height = height.toUInt(),
    thumbnail = null,
    media = null,
    quotedId = quotedId,
    status = Delivery.entries[status],
    edited = edited,
    mentions = mentionList().map { (user, id) -> Mention(user, id) },
    mentionsAll = mentionsAll,
    linkUrl = linkUrl,
    linkTitle = linkTitle,
    linkDescription = linkDescription,
    forwarded = forwarded,
    starred = starred,
)
