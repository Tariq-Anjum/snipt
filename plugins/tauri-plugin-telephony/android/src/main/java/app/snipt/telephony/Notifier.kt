package app.snipt.telephony

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.RemoteInput
import org.json.JSONObject

/**
 * Incoming-message notifications with Mark read / Reply (RemoteInput) /
 * Delete / Copy code actions, handled by [NotificationActionReceiver] with the
 * UI closed. The body shown is the core's redacted body (OTP as bullets); the
 * lock screen gets a generic public version. PendingIntents are explicit and
 * FLAG_IMMUTABLE, except the Reply one, which must be FLAG_MUTABLE so the
 * system can attach the RemoteInput text.
 *
 * Action identity (R4 #3): each action PendingIntent carries
 * `snipt-action://<action>/<msgId>/<threadId>` as its data URI.
 * `Intent.filterEquals` compares the data, so two notifications can never
 * share (and, through FLAG_UPDATE_CURRENT, overwrite) each other's action:
 * a request code derived from the thread id can collide, the full identity
 * cannot. Message ids are never reused, so an old action stays bound to its
 * own message.
 */
object Notifier {
    const val CHANNEL_MESSAGES = "snipt_messages"
    const val CHANNEL_CODES = "snipt_codes"
    const val KEY_REPLY = "snipt_reply"

    const val ACTION_MARK_READ = "app.snipt.telephony.MARK_READ"
    const val ACTION_DELETE = "app.snipt.telephony.DELETE"
    const val ACTION_COPY_OTP = "app.snipt.telephony.COPY_OTP"
    const val ACTION_REPLY = "app.snipt.telephony.REPLY"

    const val EXTRA_MSG_ID = "msgId"
    const val EXTRA_ADDRESS = "address"
    const val EXTRA_THREAD_ID = "threadId"
    const val EXTRA_NOTIF_ID = "notifId"
    const val EXTRA_NOTIF_TAG = "notifTag"
    const val EXTRA_SIM_SLOT = "simSlot"
    const val EXTRA_TITLE = "title"
    const val EXTRA_CONVERSATION_KEY = "conversationKey"

    fun canPost(ctx: Context): Boolean =
        Build.VERSION.SDK_INT < 33 ||
            ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun channels(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java) ?: return
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_MESSAGES, ctx.getString(R.string.snipt_channel_messages), NotificationManager.IMPORTANCE_HIGH)
                .apply { lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE }
        )
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_CODES, ctx.getString(R.string.snipt_channel_codes), NotificationManager.IMPORTANCE_HIGH)
                .apply { lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE }
        )
    }

    enum class ReplyState { SENDING, SENT, FAILED }

    /**
     * [out] is the JNI ingest result (redacted body, ids, sender, notify
     * flag). Actions carry the message id and its sender; the receiver asks
     * the core to re-validate both before acting (ids are never reused, so a
     * deleted message's actions are inert) and takes the provider id from
     * the core, not from the intent.
     */
    fun incoming(ctx: Context, out: JSONObject, simSlot: Int) {
        if (!out.optBoolean("notify") || !canPost(ctx)) return
        if (out.optBoolean("vaulted")) {
            // A message in the vault: one generic notice, no sender, text, actions or finance/budget alert.
            if (NotificationPrefs.enabled(ctx, NotificationPrefs.MESSAGING)) postVaultNotice(ctx)
            return
        }
        val posted = NotificationPrefs.enabled(ctx, NotificationPrefs.MESSAGING) && postMessage(ctx, out, simSlot)
        notices(ctx, out, posted)
    }

    private fun postVaultNotice(ctx: Context) {
        channels(ctx)
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        if (!manager.areNotificationsEnabled() ||
            manager.getNotificationChannel(CHANNEL_MESSAGES)?.importance == NotificationManager.IMPORTANCE_NONE) return
        val title = ctx.getString(R.string.snipt_vault_message)
        val publicVersion = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(title)
            .build()
        val b = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(title)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(publicVersion)
            .setAutoCancel(true)
        launchIntent(ctx)?.let { b.setContentIntent(it) }
        try {
            manager.notify("vault", 0, b.build())
        } catch (_: SecurityException) {
            // permission revoked while building
        }
    }

    private fun postMessage(ctx: Context, out: JSONObject, simSlot: Int): Boolean {
        channels(ctx)
        val msgId = out.getLong("msgId")
        val tag = msgId.toString()
        val threadId = out.getLong("threadId")
        val hasOtp = out.optBoolean("hasOtp")
        val notifId = (threadId and 0x7FFFFFFF).toInt()
        val title = out.optString("title", "")
        val body = out.optString("body", "")
        val address = out.optString("address", "")
        val conversationKey = out.optString(EXTRA_CONVERSATION_KEY)
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return false
        val channel = if (hasOtp) CHANNEL_CODES else CHANNEL_MESSAGES
        if (!manager.areNotificationsEnabled() ||
            manager.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE) return false

        fun action(action: String, req: Int, mutable: Boolean = false): PendingIntent {
            val i = Intent(ctx, NotificationActionReceiver::class.java)
                .setAction(action)
                .putExtra(EXTRA_MSG_ID, msgId)
                .putExtra(EXTRA_ADDRESS, address)
                .putExtra(EXTRA_THREAD_ID, threadId)
                .putExtra(EXTRA_NOTIF_ID, notifId)
                .putExtra(EXTRA_NOTIF_TAG, tag)
                .putExtra(EXTRA_SIM_SLOT, simSlot)
                .putExtra(EXTRA_TITLE, title)
                .putExtra(EXTRA_CONVERSATION_KEY, conversationKey)
                .setData(actionUri(action, msgId, threadId))
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                if (mutable) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
            return PendingIntent.getBroadcast(ctx, req, i, flags)
        }

        val publicVersion = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(ctx.getString(if (hasOtp) R.string.snipt_public_code else R.string.snipt_public_message))
            .build()

        val b = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(publicVersion)
            .setGroup(group(threadId))
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setAutoCancel(true)
            .setOnlyAlertOnce(false)

        launchIntent(ctx)?.let { b.setContentIntent(it) }

        if (hasOtp) {
            b.addAction(0, ctx.getString(R.string.snipt_action_copy_otp), action(ACTION_COPY_OTP, 0))
        }
        val remote = RemoteInput.Builder(KEY_REPLY).setLabel(ctx.getString(R.string.snipt_action_reply)).build()
        b.addAction(
            NotificationCompat.Action.Builder(0, ctx.getString(R.string.snipt_action_reply), action(ACTION_REPLY, 1, mutable = true))
                .addRemoteInput(remote)
                .setAllowGeneratedReplies(false)
                .build()
        )
        b.addAction(0, ctx.getString(R.string.snipt_action_mark_read), action(ACTION_MARK_READ, 2))
        b.addAction(0, ctx.getString(R.string.snipt_action_delete), action(ACTION_DELETE, 3))
        return try {
            synchronized(this) {
                manager.notify(tag, notifId, b.build())
                updateSummary(ctx, manager, group(threadId), notifId)
            }
            true
        } catch (e: SecurityException) {
            false
        }
    }

    private fun group(threadId: Long) = "snipt-thread-$threadId"

    private fun updateSummary(ctx: Context, manager: NotificationManager, group: String, id: Int) {
        val children = manager.activeNotifications.count { it.notification.group == group && it.tag != group }
        if (children < 2) {
            manager.cancel(group, id)
            return
        }
        val summary = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(ctx.getString(R.string.snipt_public_message))
            .setGroup(group)
            .setGroupSummary(true)
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setSilent(true)
        launchIntent(ctx)?.let(summary::setContentIntent)
        manager.notify(group, id, summary.build())
    }

    /**
     * After an inline reply. Android 15+ keeps a replied notification alive
     * through a plain cancel (FLAG_LIFETIME_EXTENDED_BY_DIRECT_REPLY), so the
     * app posts a silent update: "Sending..." when the radio accepted the
     * request, then "Reply sent" / "Reply not sent" from the sent callback
     * (never "sent" before it), which times out.
     */
    fun replied(ctx: Context, notifId: Int, tag: String?, title: String, reply: String, state: ReplyState) {
        if (!canPost(ctx) || !NotificationPrefs.enabled(ctx, NotificationPrefs.MESSAGING)) return
        channels(ctx)
        val text = when (state) {
            ReplyState.SENDING -> R.string.snipt_reply_sending
            ReplyState.SENT -> R.string.snipt_reply_sent
            ReplyState.FAILED -> R.string.snipt_reply_failed
        }
        val b = NotificationCompat.Builder(ctx, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(title)
            .setContentText(ctx.getString(text))
            .setRemoteInputHistory(arrayOf<CharSequence>(reply))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setSilent(true)
            .setOnlyAlertOnce(true)
        if (state == ReplyState.SENDING) {
            b.setOngoing(false).setTimeoutAfter(120_000)
        } else {
            b.setAutoCancel(true).setTimeoutAfter(4_000)
        }
        try {
            NotificationManagerCompat.from(ctx).notify(tag, notifId, b.build())
        } catch (e: SecurityException) {
            // permission revoked
        }
    }

    private fun notices(ctx: Context, out: JSONObject, messagePosted: Boolean) {
        if (!messagePosted && out.optBoolean("finance") && NotificationPrefs.enabled(ctx, NotificationPrefs.FINANCE)) {
            notice(ctx, "finance", R.string.snipt_channel_finance, R.string.snipt_finance_alert, "finance")
        }
        if (out.optBoolean("payment") && NotificationPrefs.enabled(ctx, NotificationPrefs.PAYMENT)) {
            notice(ctx, "payment", R.string.snipt_channel_payment, R.string.snipt_payment_alert, "inbox")
        }
        if (out.optBoolean("debit") && NotificationPrefs.enabled(ctx, NotificationPrefs.BUDGET)) {
            val title = when (NativeCore.budgetAlert()?.trim('"')) {
                "Near limit" -> R.string.snipt_budget_near
                "Over budget" -> R.string.snipt_budget_over
                else -> return
            }
            notice(ctx, "budget", R.string.snipt_channel_budget, title, "finance")
        }
    }

    private fun notice(ctx: Context, key: String, channelTitle: Int, title: Int, tab: String) {
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        val channel = "snipt_$key"
        manager.createNotificationChannel(NotificationChannel(channel, ctx.getString(channelTitle), NotificationManager.IMPORTANCE_DEFAULT))
        val notification = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(ctx.getString(title))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
        launchIntent(ctx, tab)?.let(notification::setContentIntent)
        try {
            manager.notify(channel, 0, notification.build())
        } catch (_: SecurityException) {
            // Permission can change while the notification is being built.
        }
    }

    /** After a self-update Android does not let Snipt reopen by itself: a tap on this opens it. */
    fun updated(ctx: Context) {
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        val channel = "snipt_update"
        manager.createNotificationChannel(NotificationChannel(channel, "App updates", NotificationManager.IMPORTANCE_HIGH))
        val version = try { ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName } catch (_: Exception) { null }
        val notification = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_snipt_stat)
            .setContentTitle(if (version == null) "Snipt is updated" else "Snipt $version is installed")
            .setContentText("Tap to open Snipt.")
            .setAutoCancel(true)
            .setTimeoutAfter(10 * 60_000L)
        launchIntent(ctx)?.let(notification::setContentIntent)
        try {
            manager.notify(channel, 0, notification.build())
        } catch (_: SecurityException) {
            // Notifications are off: the user opens Snipt from the home screen.
        }
    }

    /** Unique identity of one notification action (see class docs). */
    fun actionUri(action: String, msgId: Long, threadId: Long): android.net.Uri =
        android.net.Uri.Builder()
            .scheme("snipt-action")
            .authority(action.substringAfterLast('.').lowercase())
            .appendPath(msgId.toString())
            .appendPath(threadId.toString())
            .build()

    @Synchronized
    fun cancel(ctx: Context, notifId: Int, tag: String?) {
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        val group = manager.activeNotifications.firstOrNull { it.id == notifId && it.tag == tag }?.notification?.group
        manager.cancel(tag, notifId)
        if (group != null) updateSummary(ctx, manager, group, notifId)
    }

    /**
     * Removes every notification of these conversations: the messages, the group summary and any reply state.
     * False when the notification service is missing or refused, so the caller can report it.
     */
    @Synchronized
    fun cancelThreads(ctx: Context, threadIds: List<Long>): Boolean {
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return false
        val ids = threadIds.map { (it and 0x7FFFFFFF).toInt() }.toSet()
        val groups = threadIds.map(::group).toSet()
        return try {
            for (n in manager.activeNotifications) {
                // Message notifications are tagged with the message id; the summary carries the group name.
                if (n.notification.group in groups || (n.id in ids && n.tag?.toLongOrNull() != null)) manager.cancel(n.tag, n.id)
            }
            true
        } catch (e: RuntimeException) {
            false
        }
    }

    /**
     * Removes the notifications of these messages of one conversation (tags are message ids) and any reply state
     * on them; notifications of newer messages stay. The group summary is refreshed, or dropped when fewer than
     * two messages remain.
     */
    @Synchronized
    fun cancelMessages(ctx: Context, threadId: Long, msgIds: Set<Long>) {
        val manager = ctx.getSystemService(NotificationManager::class.java) ?: return
        val group = group(threadId)
        val id = (threadId and 0x7FFFFFFF).toInt()
        for (n in manager.activeNotifications) {
            val msg = n.tag?.toLongOrNull()
            if (msg != null && msg in msgIds && n.id == id && n.notification.group == group) manager.cancel(n.tag, n.id)
        }
        updateSummary(ctx, manager, group, id)
    }

    private fun launchIntent(ctx: Context, tab: String? = null): PendingIntent? {
        val i = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName) ?: return null
        i.flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
        if (tab != null) {
            i.putExtra(SniptWidgets.EXTRA_TAB, tab)
            i.putExtra(SniptWidgets.EXTRA_TOKEN, SniptWidgets.launchToken(ctx))
            i.data = android.net.Uri.parse("snipt-notification://open/$tab")
        }
        return PendingIntent.getActivity(ctx, 0, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
}
