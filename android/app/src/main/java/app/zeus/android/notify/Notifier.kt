package app.zeus.android.notify

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import androidx.core.graphics.drawable.IconCompat
import app.zeus.android.MainActivity
import app.zeus.android.R
import app.zeus.android.data.formatId
import app.zeus.android.engine.Engine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** Native Android notifications, one conversation per chat, with Reply. */
class Notifier(private val context: Context, private val engine: Engine) {
    private val manager = NotificationManagerCompat.from(context)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    init {
        val system = context.getSystemService(NotificationManager::class.java)
        system.createNotificationChannel(
            NotificationChannel(CHANNEL_MESSAGES, "Messages", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "New messages from your chats"
                enableVibration(true)
            },
        )
        system.createNotificationChannel(
            NotificationChannel(CHANNEL_CONNECTION, "Connection", NotificationManager.IMPORTANCE_MIN).apply {
                description = "Keeps Zeus connected so messages arrive"
                setShowBadge(false)
            },
        )
    }

    fun show(chat: String) {
        // The chat on screen needs no notification.
        if (engine.foreground && engine.openChat == chat) return
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        scope.launch {
            val db = engine.db
            val row = db.chats().get(chat) ?: return@launch
            val title = db.chats().contactName(chat) ?: row.name ?: formatId(chat)
            val messages = db.messages().unreadForNotification(chat).reversed()
            if (messages.isEmpty()) return@launch
            val me = Person.Builder().setName("You").build()
            val style = NotificationCompat.MessagingStyle(me)
                .setConversationTitle(if (row.isGroup) title else null)
                .setGroupConversation(row.isGroup)
            for (message in messages) {
                val name = if (row.isGroup) {
                    db.chats().contactName(message.sender) ?: message.senderName ?: formatId(message.sender)
                } else {
                    title
                }
                val person = Person.Builder()
                    .setName(name)
                    .setKey(message.sender)
                    .setIcon(IconCompat.createWithBitmap(avatar(if (row.isGroup) message.sender else chat, name)))
                    .build()
                style.addMessage(Engine.previewText(message), message.timestamp * 1000, person)
            }
            val id = chat.hashCode()
            val open = PendingIntent.getActivity(
                context,
                id,
                Intent(context, MainActivity::class.java)
                    .setAction(Intent.ACTION_VIEW)
                    .putExtra(MainActivity.EXTRA_CHAT, chat)
                    .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
            val reply = NotificationCompat.Action.Builder(
                R.drawable.ic_notification,
                "Reply",
                PendingIntent.getBroadcast(
                    context,
                    id,
                    Intent(context, ReplyReceiver::class.java)
                        .setAction(ReplyReceiver.ACTION_REPLY)
                        .putExtra(ReplyReceiver.EXTRA_CHAT, chat),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                ),
            )
                .addRemoteInput(RemoteInput.Builder(ReplyReceiver.KEY_TEXT).setLabel("Message").build())
                .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
                .setShowsUserInterface(false)
                .build()
            val read = NotificationCompat.Action.Builder(
                R.drawable.ic_notification,
                "Mark as read",
                PendingIntent.getBroadcast(
                    context,
                    id + 1,
                    Intent(context, ReplyReceiver::class.java)
                        .setAction(ReplyReceiver.ACTION_READ)
                        .putExtra(ReplyReceiver.EXTRA_CHAT, chat),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                ),
            )
                .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ)
                .setShowsUserInterface(false)
                .build()
            val notification = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
                .setSmallIcon(R.drawable.ic_notification)
                .setStyle(style)
                .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                .setPriority(NotificationCompat.PRIORITY_HIGH)
                .setContentIntent(open)
                .setAutoCancel(true)
                .setOnlyAlertOnce(false)
                .addAction(reply)
                .addAction(read)
                .setGroup(GROUP)
                .build()
            try {
                manager.notify(id, notification)
            } catch (_: SecurityException) {
            }
        }
    }

    fun cancel(chat: String) = manager.cancel(chat.hashCode())

    fun cancelAll() = manager.cancelAll()

    /** Their profile picture cut round, else their initials on their colour. */
    private fun avatar(id: String, name: String): Bitmap {
        val size = 96
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        engine.avatars.bitmap(id, size)?.let { picture ->
            val paint = Paint(Paint.ANTI_ALIAS_FLAG)
            canvas.drawCircle(size / 2f, size / 2f, size / 2f, paint)
            paint.xfermode = android.graphics.PorterDuffXfermode(android.graphics.PorterDuff.Mode.SRC_IN)
            val side = minOf(picture.width, picture.height)
            val src = android.graphics.Rect((picture.width - side) / 2, (picture.height - side) / 2, (picture.width + side) / 2, (picture.height + side) / 2)
            canvas.drawBitmap(picture, src, android.graphics.Rect(0, 0, size, size), paint)
            return bitmap
        }
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = avatarColor(id) }
        canvas.drawCircle(size / 2f, size / 2f, size / 2f, paint)
        paint.color = 0xFFFFFFFF.toInt()
        paint.textSize = size * 0.42f
        paint.typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
        paint.textAlign = Paint.Align.CENTER
        val letter = initials(name)
        val y = size / 2f - (paint.descent() + paint.ascent()) / 2
        canvas.drawText(letter, size / 2f, y, paint)
        return bitmap
    }

    companion object {
        const val CHANNEL_MESSAGES = "messages"
        const val CHANNEL_CONNECTION = "connection"
        private const val GROUP = "app.zeus.android.MESSAGES"

        fun initials(name: String): String =
            name.split(' ').filter { it.firstOrNull()?.isLetter() == true }
                .take(2).joinToString("") { it.first().uppercase() }

        /** A calm colour per person, the same everywhere they appear. */
        fun avatarColor(seed: String): Int {
            val palette = intArrayOf(
                0xFF5E81AC.toInt(), 0xFF8F6BB5.toInt(), 0xFFB5687A.toInt(), 0xFFC0845A.toInt(),
                0xFF5E9E7E.toInt(), 0xFF4F94A8.toInt(), 0xFF7A7F8C.toInt(), 0xFF9A8A5A.toInt(),
            )
            return palette[Math.floorMod(seed.hashCode(), palette.size)]
        }
    }
}
