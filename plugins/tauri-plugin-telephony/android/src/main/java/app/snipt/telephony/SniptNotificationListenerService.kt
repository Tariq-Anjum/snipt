package app.snipt.telephony

import android.Manifest
import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.json.JSONObject

class SniptNotificationListenerService : NotificationListenerService() {
    private val worker = Executors.newSingleThreadScheduledExecutor()
    @Volatile private var connected = false

    override fun onListenerConnected() {
        connected = true
        activeNotifications?.forEach(::onNotificationPosted)
    }

    override fun onListenerDisconnected() {
        connected = false
        synchronized(replies) { replies.clear() }
    }

    override fun onDestroy() {
        onListenerDisconnected()
        worker.shutdownNow()
        super.onDestroy()
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        synchronized(replies) { replies.remove(conversationKey(sbn)) }
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        if (!connected || !accepts(this, sbn.packageName)) return
        if (sbn.notification.flags and Notification.FLAG_GROUP_SUMMARY != 0) return
        // Provider and contact queries must stay off the listener's main thread.
        worker.schedule({
            if (connected && accepts(this, sbn.packageName) && NativeCore.ensure(this)) capture(sbn)
        }, 2, TimeUnit.SECONDS)
    }

    private fun capture(sbn: StatusBarNotification) {
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(sbn.notification) ?: return
        val key = conversationKey(sbn)
        val title = style.conversationTitle?.toString()?.trim()?.takeIf(String::isNotEmpty)
        val shortcutName = if (Build.VERSION.SDK_INT >= 31) {
            val ranking = Ranking()
            if (currentRanking?.getRanking(sbn.key, ranking) == true) {
                ranking.conversationShortcutInfo?.shortLabel?.toString()
            } else null
        } else null
        val occurrences = mutableMapOf<String, Int>()
        val incoming = style.messages.mapNotNull { message ->
            val person = message.person ?: return@mapNotNull null
            val body = message.text?.toString()?.trim().orEmpty()
            val identity = person.key?.takeIf(String::isNotBlank)
                ?: person.uri?.takeIf(String::isNotBlank)
                ?: person.name?.toString()?.takeIf(String::isNotBlank)
                ?: return@mapNotNull null // Android's OTP placeholder has an empty Person.
            if (isOwnPerson(person, style.user) || body.isBlank() || isRedacted(body)) return@mapNotNull null
            val timestamp = message.timestamp.takeIf { it > 0 } ?: sbn.postTime
            if (timestamp !in (sbn.postTime - WINDOW_MS)..(sbn.postTime + WINDOW_MS)) return@mapNotNull null
            val tuple = ProviderSync.receiptIdentity("notification", key, timestamp, identity, body)
                ?: return@mapNotNull null
            val occurrence = occurrences.getOrDefault(tuple, 0)
            occurrences[tuple] = occurrence + 1
            val address = if (style.isGroupConversation) null
                else PhoneContacts.notificationNumber(this, person, shortcutName ?: title)
            val display = (if (style.isGroupConversation) title else person.name?.toString() ?: title)?.take(128)
            Received(address, display, body, timestamp, "$tuple:$occurrence", sbn.packageName in rcsApps)
        }
        val last = incoming.lastOrNull() ?: return
        val fallback = "companion:$key"
        val reply = replyAction(sbn, last.address ?: fallback, style.isGroupConversation)
        synchronized(replies) {
            if (reply == null) replies.remove(key) else replies[key] = reply
        }
        for (message in incoming) ingest(key, fallback, message)
    }

    private fun isRedacted(body: String): Boolean {
        if (Build.VERSION.SDK_INT < 35) return false
        @Suppress("DiscouragedApi")
        val resource = resources.getIdentifier("redacted_notification_message", "string", "android")
        return resource != 0 && body == resources.getString(resource)
    }

    private fun ingest(key: String, fallback: String, incoming: Received) {
        val provider = findSms(this, incoming)
        // Protocol stays unknown (not SMS) unless the provider links the row, or an
        // RCS-capable app posted it and SMS access shows no SMS from that sender near it.
        val rcs = provider == null && incoming.rcsApp && noSmsNear(this, incoming)
        val address = provider?.address ?: incoming.address ?: fallback
        val slot = Subs.slotForSubId(this, provider?.subscription ?: -1)
        val payload = JSONObject().put("source", "companion").put("conversationKey", key)
            .put("notificationId", incoming.id).put("read", provider?.read == true)
            .put("message", JSONObject().apply {
                put("sender", address)
                put("body", incoming.body)
                put("timestampMs", incoming.timestamp)
                put("simSlot", slot)
                if (provider != null) put("protocol", "SMS")
                if (rcs) put("protocol", "RCS")
                PhoneContacts.addName(this@SniptNotificationListenerService, address, this)
                if (address == fallback) put("contactName", incoming.display)
            })
        if (provider != null) {
            payload.put("providerId", provider.id)
            val fingerprint = ProviderSync.smsFingerprint(this, address, incoming.body, provider.sent, provider.subscription)
            if (fingerprint != null && fingerprint in ProviderSync.uniqueSmsFingerprints(this, setOf(provider.sent))) {
                payload.put("smsFingerprint", fingerprint)
            }
        }
        NativeCore.ingest(payload.toString())?.let {
            val result = JSONObject(it)
            if (provider == null) result.put(Notifier.EXTRA_CONVERSATION_KEY, key)
            Notifier.incoming(this, result, slot)
        }
    }

    private data class Received(
        val address: String?, val display: String?, val body: String, val timestamp: Long, val id: String, val rcsApp: Boolean
    )
    private data class SmsRow(val id: Long, val address: String, val subscription: Int, val read: Boolean, val sent: Long)
    private data class Reply(val address: String, val group: Boolean, val action: PendingIntent, val input: RemoteInput)

    companion object {
        private const val WINDOW_MS = 120_000L
        private val rcsApps = setOf("com.google.android.apps.messaging", "com.samsung.android.messaging")
        private val replies = mutableMapOf<String, Reply>()

        private fun accepts(ctx: Context, pkg: String): Boolean =
            pkg != ctx.packageName && (pkg in rcsApps || pkg == Telephony.Sms.getDefaultSmsPackage(ctx)) &&
                !ProviderSync.roleHeld(ctx) && NotificationPrefs.enabled(ctx, NotificationPrefs.COMPANION)

        private fun conversationKey(sbn: StatusBarNotification): String =
            ProviderSync.identity(sbn.packageName, sbn.user.hashCode(), sbn.notification.shortcutId ?: sbn.key)

        private fun isOwnPerson(person: Person, user: Person): Boolean =
            person == user ||
                (!person.key.isNullOrBlank() && person.key == user.key) ||
                (!person.uri.isNullOrBlank() && person.uri == user.uri)

        private fun sameAddress(ctx: Context, a: String, b: String): Boolean =
            PhoneContacts.canonicalAddress(ctx, a) == PhoneContacts.canonicalAddress(ctx, b)

        private fun replyAction(sbn: StatusBarNotification, address: String?, group: Boolean): Reply? {
            if (address.isNullOrBlank()) return null
            for (action in sbn.notification.actions.orEmpty()) {
                if (action.semanticAction != Notification.Action.SEMANTIC_ACTION_NONE &&
                    action.semanticAction != Notification.Action.SEMANTIC_ACTION_REPLY) continue
                val target = action.actionIntent ?: continue
                if (target.creatorPackage != sbn.packageName) continue
                if (Build.VERSION.SDK_INT >= 31 && target.isImmutable) continue
                val input = action.remoteInputs?.firstOrNull { it.allowFreeFormInput } ?: continue
                return Reply(address, group, target, input)
            }
            return null
        }

        fun reply(ctx: Context, key: String, address: String, body: String): JSONObject {
            val candidates = synchronized(replies) {
                if (key.isNotBlank()) listOfNotNull(replies[key])
                else replies.values.filter { (!it.group || address.startsWith("companion:")) && sameAddress(ctx, it.address, address) }
            }
            val target = candidates.singleOrNull()?.takeIf { sameAddress(ctx, it.address, address) }
            if (target == null || !accepts(ctx, target.action.creatorPackage.orEmpty())) {
                return JSONObject().put("sent", false).put("reason", "No active reply action for this conversation")
            }
            if (body.isBlank() || body.length > 20_000) {
                return JSONObject().put("sent", false).put("reason", "Invalid reply text")
            }
            return try {
                val intent = Intent()
                RemoteInput.addResultsToIntent(arrayOf(target.input), intent, Bundle().apply {
                    putCharSequence(target.input.resultKey, body)
                })
                RemoteInput.setResultsSource(intent, RemoteInput.SOURCE_FREE_FORM_INPUT)
                target.action.send(ctx, 0, intent)
                JSONObject().put("sent", true)
            } catch (_: PendingIntent.CanceledException) {
                JSONObject().put("sent", false).put("reason", "The system reply action has expired")
            }
        }

        private fun findSms(ctx: Context, message: Received): SmsRow? {
            if (ctx.checkSelfPermission(Manifest.permission.READ_SMS) != PackageManager.PERMISSION_GRANTED) return null
            val fields = arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.DATE_SENT,
                Telephony.Sms.SUBSCRIPTION_ID, Telephony.Sms.READ, Telephony.Sms.BODY)
            // MessagingStyle has no provider ID. Only an exact, unique received timestamp
            // with the same body (and the same sender when the notification names one)
            // is strong enough to associate this notification with a provider row.
            return try {
                ctx.contentResolver.query(Telephony.Sms.Inbox.CONTENT_URI, fields, "date = ?",
                    arrayOf(message.timestamp.toString()), null)?.use { rows ->
                    var match: SmsRow? = null
                    while (rows.moveToNext()) {
                        val address = rows.getString(1) ?: continue
                        if (rows.getString(5)?.trim() != message.body) continue
                        if (message.address != null && !sameAddress(ctx, address, message.address)) continue
                        if (match != null) return null
                        match = SmsRow(rows.getLong(0), address, if (rows.isNull(3)) -1 else rows.getInt(3),
                            rows.getInt(4) != 0, rows.getLong(2))
                    }
                    match
                }
            } catch (_: SecurityException) {
                null
            }
        }

        /** True only when SMS access works and the provider holds no inbox row from this sender near the message. */
        private fun noSmsNear(ctx: Context, message: Received): Boolean {
            val sender = message.address ?: return false
            if (ctx.checkSelfPermission(Manifest.permission.READ_SMS) != PackageManager.PERMISSION_GRANTED) return false
            return try {
                ctx.contentResolver.query(Telephony.Sms.Inbox.CONTENT_URI, arrayOf(Telephony.Sms.ADDRESS), "date BETWEEN ? AND ?",
                    arrayOf((message.timestamp - WINDOW_MS).toString(), (message.timestamp + WINDOW_MS).toString()), null)?.use { rows ->
                    while (rows.moveToNext()) {
                        if (rows.getString(0)?.let { sameAddress(ctx, it, sender) } == true) return false
                    }
                    true
                } ?: false
            } catch (_: SecurityException) {
                false
            }
        }
    }
}
