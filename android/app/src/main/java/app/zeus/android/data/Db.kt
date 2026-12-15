package app.zeus.android.data

import android.content.Context
import androidx.room.ColumnInfo
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Embedded
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Room
import androidx.room.RoomDatabase
import androidx.room.Transaction
import androidx.room.Upsert
import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase
import kotlinx.coroutines.flow.Flow

/** Delivery ranks, in the order the engine's `Delivery` enum lists them. */
object Status {
    const val NONE = 0
    const val PENDING = 1
    const val SENT = 2
    const val DELIVERED = 3
    const val READ = 4
    const val PLAYED = 5
    const val FAILED = 6
}

@Entity(tableName = "chats")
data class ChatEntity(
    @PrimaryKey val id: String,
    val name: String? = null,
    val timestamp: Long = 0,
    val unread: Int = 0,
    val archived: Boolean = false,
    val pinned: Boolean = false,
    val mutedUntil: Long = 0,
    val isGroup: Boolean = false,
    val preview: String? = null,
    val previewKind: Int = 0,
    val previewFromMe: Boolean = false,
    val previewStatus: Int = 0,
    val previewSender: String? = null,
    val draft: String? = null,
    /** Marked unread by hand: the dot with no count, as on the phone. */
    @ColumnInfo(defaultValue = "0") val markedUnread: Boolean = false,
    /** A group's description, from its info. */
    val description: String? = null,
)

@Entity(
    tableName = "messages",
    primaryKeys = ["chat", "id"],
    indices = [Index(value = ["chat", "timestamp"])],
)
data class MessageEntity(
    val chat: String,
    val id: String,
    val sender: String,
    val senderName: String?,
    val fromMe: Boolean,
    val timestamp: Long,
    val kind: Int,
    val text: String?,
    val mime: String?,
    val fileName: String?,
    val seconds: Int,
    val width: Int,
    val height: Int,
    val thumbnail: ByteArray?,
    val media: ByteArray?,
    val quotedId: String?,
    val status: Int,
    val edited: Boolean = false,
    /** A downloaded or sent file, inside the app's files folder. */
    val localPath: String? = null,
    /** Arrived live while the chat was not being read: a receipt is owed. */
    val unreadLive: Boolean = false,
    @ColumnInfo(defaultValue = "0") val starred: Boolean = false,
    /** Pinned in the chat until (Unix seconds), 0 when not pinned. */
    @ColumnInfo(defaultValue = "0") val pinnedUntil: Long = 0,
    /** `user=id` lines, one per `@` mention. */
    val mentions: String? = null,
    @ColumnInfo(defaultValue = "0") val mentionsAll: Boolean = false,
    val linkUrl: String? = null,
    val linkTitle: String? = null,
    val linkDescription: String? = null,
    @ColumnInfo(defaultValue = "0") val forwarded: Boolean = false,
) {
    /** The mentions as (digits in the text, whose id). */
    fun mentionList(): List<Pair<String, String>> =
        mentions.orEmpty().lineSequence().mapNotNull { line ->
            val user = line.substringBefore('=', "")
            val id = line.substringAfter('=', "")
            if (user.isEmpty() || id.isEmpty()) null else user to id
        }.toList()
}

/** A group member, from the group's info. */
@Entity(tableName = "members", primaryKeys = ["chat", "id"])
data class MemberEntity(
    val chat: String,
    val id: String,
    /** The id WhatsApp lists them under, used to mention them. */
    val wireId: String,
    val admin: Boolean,
)

@Entity(tableName = "contacts")
data class ContactEntity(@PrimaryKey val id: String, val name: String)

@Entity(tableName = "reactions", primaryKeys = ["chat", "target", "sender"])
data class ReactionEntity(
    val chat: String,
    val target: String,
    val sender: String,
    val emoji: String,
)

data class MemberRow(
    @Embedded val member: MemberEntity,
    val name: String?,
)

data class ChatRow(
    @Embedded val chat: ChatEntity,
    val contactName: String?,
    val senderName: String?,
) {
    val title: String
        get() = contactName ?: chat.name ?: formatId(chat.id)
}

/** A phone number for a bare id, else the id's user part. */
fun formatId(id: String): String {
    val user = id.substringBefore('@').substringBefore(':')
    return if (id.endsWith("@s.whatsapp.net") && user.all { it.isDigit() }) "+$user" else user
}

@Dao
interface ChatDao {
    @Query(
        """
        SELECT chats.*, contacts.name AS contactName, sender.name AS senderName
        FROM chats
        LEFT JOIN contacts ON contacts.id = chats.id
        LEFT JOIN contacts AS sender ON sender.id = chats.previewSender
        WHERE chats.timestamp > 0 OR chats.preview IS NOT NULL
        ORDER BY chats.pinned DESC, chats.timestamp DESC
        """,
    )
    fun chats(): Flow<List<ChatRow>>

    @Query(
        """
        SELECT chats.*, contacts.name AS contactName, NULL AS senderName
        FROM chats LEFT JOIN contacts ON contacts.id = chats.id WHERE chats.id = :id
        """,
    )
    fun chat(id: String): Flow<ChatRow?>

    @Query("SELECT * FROM chats WHERE id = :id")
    suspend fun get(id: String): ChatEntity?

    @Query("SELECT COUNT(*) FROM chats")
    suspend fun count(): Int

    @Upsert
    suspend fun upsert(chats: List<ChatEntity>)

    @Query("UPDATE chats SET unread = 0, markedUnread = 0 WHERE id = :id")
    suspend fun clearUnread(id: String)

    @Query("UPDATE chats SET pinned = :pinned WHERE id = :id")
    suspend fun setPinned(id: String, pinned: Boolean)

    @Query("UPDATE chats SET mutedUntil = :until WHERE id = :id")
    suspend fun setMuted(id: String, until: Long)

    @Query("UPDATE chats SET archived = :archived WHERE id = :id")
    suspend fun setArchived(id: String, archived: Boolean)

    @Query("UPDATE chats SET markedUnread = :marked WHERE id = :id")
    suspend fun setMarkedUnread(id: String, marked: Boolean)

    @Query("UPDATE chats SET description = :description, name = COALESCE(:subject, name) WHERE id = :id")
    suspend fun setGroupInfo(id: String, subject: String?, description: String?)

    @Query("DELETE FROM chats WHERE id = :id")
    suspend fun delete(id: String)

    @Query(
        """
        UPDATE chats SET preview = NULL, previewKind = 0, previewFromMe = 0, previewStatus = 0,
            previewSender = NULL, unread = 0, markedUnread = 0
        WHERE id = :id
        """,
    )
    suspend fun clearPreview(id: String)

    @Query(
        """
        SELECT members.*, contacts.name AS name FROM members
        LEFT JOIN contacts ON contacts.id = members.id
        WHERE members.chat = :chat
        ORDER BY members.admin DESC, contacts.name IS NULL, contacts.name COLLATE NOCASE
        """,
    )
    fun members(chat: String): Flow<List<MemberRow>>

    @Query("DELETE FROM members WHERE chat = :chat")
    suspend fun clearMembers(chat: String)

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertMembers(members: List<MemberEntity>)

    @Transaction
    suspend fun replaceMembers(chat: String, members: List<MemberEntity>) {
        clearMembers(chat)
        insertMembers(members)
    }

    @Query("UPDATE chats SET draft = :draft WHERE id = :id")
    suspend fun setDraft(id: String, draft: String?)

    @Query("UPDATE chats SET previewStatus = :status WHERE id = :id AND previewFromMe = 1 AND previewStatus < :status")
    suspend fun raisePreviewStatus(id: String, status: Int)

    @Query("SELECT name FROM contacts WHERE id = :id")
    suspend fun contactName(id: String): String?

    @Upsert
    suspend fun upsertContacts(contacts: List<ContactEntity>)

    @Query("SELECT * FROM contacts")
    fun contacts(): Flow<List<ContactEntity>>
}

@Dao
interface MessageDao {
    @Query("SELECT * FROM messages WHERE chat = :chat ORDER BY timestamp DESC, rowid DESC LIMIT :limit")
    fun page(chat: String, limit: Int): Flow<List<MessageEntity>>

    @Query("SELECT * FROM messages WHERE chat = :chat AND id = :id")
    suspend fun get(chat: String, id: String): MessageEntity?

    @Query("SELECT COUNT(*) FROM messages")
    suspend fun count(): Int

    @Insert(onConflict = OnConflictStrategy.IGNORE)
    suspend fun insertNew(messages: List<MessageEntity>): List<Long>

    @Upsert
    suspend fun upsert(message: MessageEntity)

    @Query("DELETE FROM messages WHERE chat = :chat AND id = :id")
    suspend fun delete(chat: String, id: String)

    @Query("UPDATE messages SET status = :status WHERE chat = :chat AND id IN (:ids) AND status < :status AND status != 6")
    suspend fun raiseStatus(chat: String, ids: List<String>, status: Int)

    @Query("UPDATE messages SET status = :status WHERE chat = :chat AND id = :id")
    suspend fun setStatus(chat: String, id: String, status: Int)

    @Query("UPDATE messages SET kind = 11, text = NULL, media = NULL, thumbnail = NULL WHERE chat = :chat AND id = :id")
    suspend fun revoke(chat: String, id: String)

    @Query("UPDATE messages SET text = :text, edited = 1 WHERE chat = :chat AND id = :id")
    suspend fun edit(chat: String, id: String, text: String)

    @Query("UPDATE messages SET localPath = :path WHERE chat = :chat AND id = :id")
    suspend fun setLocalPath(chat: String, id: String, path: String)

    @Query("SELECT * FROM messages WHERE chat = :chat AND unreadLive = 1")
    suspend fun owedReceipts(chat: String): List<MessageEntity>

    @Query("SELECT * FROM messages WHERE chat = :chat AND fromMe = 0 ORDER BY timestamp DESC LIMIT :count")
    suspend fun newestIncoming(chat: String, count: Int): List<MessageEntity>

    @Query("UPDATE messages SET unreadLive = 0 WHERE chat = :chat")
    suspend fun clearOwed(chat: String)

    @Query("SELECT * FROM messages WHERE chat = :chat AND fromMe = 0 AND unreadLive = 1 ORDER BY timestamp DESC LIMIT 6")
    suspend fun unreadForNotification(chat: String): List<MessageEntity>

    @Query("SELECT * FROM reactions WHERE chat = :chat")
    fun reactions(chat: String): Flow<List<ReactionEntity>>

    @Query("SELECT emoji FROM reactions WHERE chat = :chat AND target = :target AND sender = :sender")
    suspend fun reactionOf(chat: String, target: String, sender: String): String?

    @Upsert
    suspend fun upsertReaction(reaction: ReactionEntity)

    @Query("DELETE FROM reactions WHERE chat = :chat AND target = :target AND sender = :sender")
    suspend fun removeReaction(chat: String, target: String, sender: String)

    @Query("SELECT * FROM messages WHERE chat = :chat AND kind IN (1, 2, 3) AND localPath IS NOT NULL ORDER BY timestamp DESC")
    fun mediaWithFiles(chat: String): Flow<List<MessageEntity>>

    /** Photos, videos and GIFs in a chat, newest first, for its info page. */
    @Query("SELECT * FROM messages WHERE chat = :chat AND kind IN (1, 2, 3) ORDER BY timestamp DESC LIMIT 90")
    fun media(chat: String): Flow<List<MessageEntity>>

    @Query("SELECT COUNT(*) FROM messages WHERE chat = :chat AND kind IN (1, 2, 3)")
    fun mediaCount(chat: String): Flow<Int>

    @Query("UPDATE messages SET starred = :starred WHERE chat = :chat AND id = :id")
    suspend fun setStarred(chat: String, id: String, starred: Boolean)

    @Query("UPDATE messages SET pinnedUntil = :until WHERE chat = :chat AND id = :id")
    suspend fun setPinnedUntil(chat: String, id: String, until: Long)

    @Query("SELECT * FROM messages WHERE chat = :chat AND pinnedUntil > 0 ORDER BY pinnedUntil DESC")
    fun pinned(chat: String): Flow<List<MessageEntity>>

    @Query("SELECT * FROM messages WHERE starred = 1 ORDER BY timestamp DESC")
    fun starred(): Flow<List<MessageEntity>>

    @Query("DELETE FROM messages WHERE chat = :chat AND timestamp <= :through")
    suspend fun deleteThrough(chat: String, through: Long)

    @Query("DELETE FROM reactions WHERE chat = :chat")
    suspend fun deleteReactions(chat: String)

    @Query("DELETE FROM reactions WHERE chat = :chat AND target = :target")
    suspend fun removeReactionsOf(chat: String, target: String)

    @Query("SELECT * FROM messages WHERE chat = :chat AND id NOT LIKE 'local-%' ORDER BY timestamp ASC, rowid ASC LIMIT 1")
    suspend fun oldest(chat: String): MessageEntity?

    @Query("SELECT * FROM messages WHERE chat = :chat AND id NOT LIKE 'local-%' ORDER BY timestamp DESC, rowid DESC LIMIT 1")
    suspend fun newest(chat: String): MessageEntity?

    @Query("SELECT COUNT(*) FROM messages WHERE chat = :chat")
    suspend fun countIn(chat: String): Int

    /** Text that holds `query`, newest first. `query` has `%` and `_` escaped with `\`. */
    @Query(
        """
        SELECT * FROM messages WHERE chat = :chat AND text LIKE '%' || :query || '%' ESCAPE '\'
        ORDER BY timestamp DESC, rowid DESC LIMIT 300
        """,
    )
    suspend fun search(chat: String, query: String): List<MessageEntity>

    /** How many messages are newer than this one: its place in the chat from the bottom. */
    @Query(
        """
        SELECT COUNT(*) FROM messages WHERE chat = :chat
        AND (timestamp > :timestamp OR (timestamp = :timestamp AND rowid > (SELECT rowid FROM messages WHERE chat = :chat AND id = :id)))
        """,
    )
    suspend fun newerThan(chat: String, timestamp: Long, id: String): Int
}

@Database(
    entities = [ChatEntity::class, MessageEntity::class, ContactEntity::class, ReactionEntity::class, MemberEntity::class],
    version = 2,
    exportSchema = true,
)
abstract class ZeusDatabase : RoomDatabase() {
    abstract fun chats(): ChatDao
    abstract fun messages(): MessageDao

    companion object {
        fun open(context: Context): ZeusDatabase =
            Room.databaseBuilder(context, ZeusDatabase::class.java, "zeus.db")
                .addMigrations(MIGRATION_1_2)
                .fallbackToDestructiveMigration(dropAllTables = true)
                .build()
    }
}

/** Batch 2: stars, pins, mentions, link previews, forwards, members. Keeps every message. */
val MIGRATION_1_2 = object : Migration(1, 2) {
    override fun migrate(db: SupportSQLiteDatabase) {
        db.execSQL("ALTER TABLE chats ADD COLUMN markedUnread INTEGER NOT NULL DEFAULT 0")
        db.execSQL("ALTER TABLE chats ADD COLUMN description TEXT")
        db.execSQL("ALTER TABLE messages ADD COLUMN starred INTEGER NOT NULL DEFAULT 0")
        db.execSQL("ALTER TABLE messages ADD COLUMN pinnedUntil INTEGER NOT NULL DEFAULT 0")
        db.execSQL("ALTER TABLE messages ADD COLUMN mentions TEXT")
        db.execSQL("ALTER TABLE messages ADD COLUMN mentionsAll INTEGER NOT NULL DEFAULT 0")
        db.execSQL("ALTER TABLE messages ADD COLUMN linkUrl TEXT")
        db.execSQL("ALTER TABLE messages ADD COLUMN linkTitle TEXT")
        db.execSQL("ALTER TABLE messages ADD COLUMN linkDescription TEXT")
        db.execSQL("ALTER TABLE messages ADD COLUMN forwarded INTEGER NOT NULL DEFAULT 0")
        db.execSQL(
            "CREATE TABLE IF NOT EXISTS `members` (`chat` TEXT NOT NULL, `id` TEXT NOT NULL, " +
                "`wireId` TEXT NOT NULL, `admin` INTEGER NOT NULL, PRIMARY KEY(`chat`, `id`))",
        )
    }
}
