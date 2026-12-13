package app.zeus.android.data

import android.content.Context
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

    @Query("UPDATE chats SET unread = 0 WHERE id = :id")
    suspend fun clearUnread(id: String)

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
}

@Database(
    entities = [ChatEntity::class, MessageEntity::class, ContactEntity::class, ReactionEntity::class],
    version = 1,
    exportSchema = true,
)
abstract class ZeusDatabase : RoomDatabase() {
    abstract fun chats(): ChatDao
    abstract fun messages(): MessageDao

    companion object {
        fun open(context: Context): ZeusDatabase =
            Room.databaseBuilder(context, ZeusDatabase::class.java, "zeus.db")
                .fallbackToDestructiveMigration(dropAllTables = true)
                .build()
    }
}
