package app.snipt.telephony

import android.Manifest
import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.telephony.PhoneNumberUtils
import android.telephony.TelephonyManager
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import java.util.Locale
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
        synchronized(replies) { replies.remove(sbn.key) }
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        if (!connected || !accepts(this, sbn.packageName)) return
        if (sbn.notification.flags and Notification.FLAG_GROUP_SUMMARY != 0) return
        val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(sbn.notification) ?: return
        val incoming = style.messages.mapNotNull { message ->
            val person = message.person ?: return@mapNotNull null
            val address = address(person)
            val body = message.text?.toString()?.trim().orEmpty()
            if (person == style.user || address.isEmpty() || body.isEmpty() ||
                (person.key != null && person.key == style.user.key)) return@mapNotNull null
            if (message.timestamp !in (sbn.postTime - WINDOW_MS)..(sbn.postTime + WINDOW_MS)) return@mapNotNull null
            Received(address, body, message.timestamp)
        }
        val reply = replyAction(sbn, incoming.lastOrNull()?.address, style.isGroupConversation)
        synchronized(replies) {
            if (reply == null) replies.remove(sbn.key) else replies[sbn.key] = reply
        }
        if (incoming.isEmpty()) return
        // Give the default app time to finish its provider write.
        worker.schedule({
            if (connected && accepts(this, sbn.packageName) && NativeCore.ensure(this)) {
                for (message in incoming) ingest(sbn, message)
            }
        }, 2, TimeUnit.SECONDS)
    }

    private fun ingest(sbn: StatusBarNotification, incoming: Received) {
        val provider = findSms(this, incoming)
        val protocol = if (provider == null && sbn.packageName in rcsApps &&
            checkSelfPermission(Manifest.permission.READ_SMS) == PackageManager.PERMISSION_GRANTED) "RCS" else "SMS"
        val address = provider?.address ?: incoming.address
        val slot = Subs.slotForSubId(this, provider?.subscription ?: -1)
        val payload = JSONObject().put("source", "companion").put("conversationKey", sbn.key)
            .put("read", provider?.read == true)
            .put("message", JSONObject().apply {
                put("sender", address)
                put("body", incoming.body)
                put("timestampMs", provider?.timestamp ?: incoming.timestamp)
                put("simSlot", slot)
                put("protocol", protocol)
                PhoneContacts.addName(this@SniptNotificationListenerService, address, this)
            })
        if (provider != null) payload.put("providerId", provider.id)
        NativeCore.ingest(payload.toString())?.let { Notifier.incoming(this, JSONObject(it), slot) }
    }

    private data class Received(val address: String, val body: String, val timestamp: Long)
    private data class SmsRow(val id: Long, val address: String, val subscription: Int, val read: Boolean, val timestamp: Long)
    private data class Reply(val address: String, val group: Boolean, val action: PendingIntent, val input: RemoteInput)

    companion object {
        private const val WINDOW_MS = 120_000L
        private val rcsApps = setOf("com.google.android.apps.messaging", "com.samsung.android.messaging")
        private val replies = mutableMapOf<String, Reply>()

        private fun accepts(ctx: Context, pkg: String): Boolean =
            pkg != ctx.packageName && (pkg in rcsApps || pkg == Telephony.Sms.getDefaultSmsPackage(ctx)) &&
                !ProviderSync.roleHeld(ctx) && NotificationPrefs.enabled(ctx, NotificationPrefs.COMPANION)

        private fun address(person: Person): String {
            val uri = person.uri?.let(Uri::parse)
            if (uri?.scheme == "tel") return uri.schemeSpecificPart.trim()
            val key = person.key.orEmpty().trim()
            if (key.count(Char::isDigit) >= 7 && PhoneNumberUtils.isGlobalPhoneNumber(key)) return key
            return person.name?.toString()?.trim().orEmpty()
        }

        private fun sameAddress(ctx: Context, a: String, b: String): Boolean {
            if (a.equals(b, ignoreCase = true)) return true
            val numberA = PhoneContacts.dialable(a) ?: return false
            val numberB = PhoneContacts.dialable(b) ?: return false
            if (numberA == numberB) return true
            val country = ctx.getSystemService(TelephonyManager::class.java)?.networkCountryIso
                ?.takeIf { it.isNotBlank() } ?: Locale.getDefault().country
            val canonical = PhoneNumberUtils.formatNumberToE164(numberA, country.uppercase(Locale.ROOT))
            return canonical != null && canonical == PhoneNumberUtils.formatNumberToE164(numberB, country.uppercase(Locale.ROOT))
        }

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
                else replies.values.filter { !it.group && sameAddress(ctx, it.address, address) }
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
            val fields = arrayOf(Telephony.Sms._ID, Telephony.Sms.ADDRESS, Telephony.Sms.DATE,
                Telephony.Sms.SUBSCRIPTION_ID, Telephony.Sms.READ, Telephony.Sms.BODY)
            val selection = "date BETWEEN ? AND ?"
            val args = arrayOf((message.timestamp - WINDOW_MS).toString(),
                (message.timestamp + WINDOW_MS).toString())
            return try {
                ctx.contentResolver.query(Telephony.Sms.Inbox.CONTENT_URI, fields, selection, args, "date DESC")?.use { rows ->
                    var closest: SmsRow? = null
                    while (rows.moveToNext()) {
                        if (rows.getString(5)?.trim() != message.body) continue
                        val address = rows.getString(1) ?: continue
                        if (!sameAddress(ctx, address, message.address)) continue
                        val timestamp = rows.getLong(2)
                        if (closest != null && kotlin.math.abs(closest.timestamp - message.timestamp) <=
                            kotlin.math.abs(timestamp - message.timestamp)) continue
                        closest = SmsRow(rows.getLong(0), address, if (rows.isNull(3)) -1 else rows.getInt(3),
                            rows.getInt(4) != 0, timestamp)
                    }
                    closest
                }
            } catch (_: SecurityException) {
                null
            }
        }
    }
}
