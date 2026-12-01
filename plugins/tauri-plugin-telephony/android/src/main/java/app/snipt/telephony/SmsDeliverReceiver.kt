package app.snipt.telephony

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony
import android.telephony.SubscriptionManager
import android.util.Log
import org.json.JSONObject

/**
 * Ingests the system SMS broadcast with no Activity. The default SMS app
 * receives SMS_DELIVER and writes the provider row. With RECEIVE_SMS,
 * companion mode receives SMS_RECEIVED while the other app owns the row.
 */
class SmsDeliverReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val held = ProviderSync.roleHeld(context)
        val expected = if (held) Telephony.Sms.Intents.SMS_DELIVER_ACTION else Telephony.Sms.Intents.SMS_RECEIVED_ACTION
        if (intent.action != expected) return
        val pending = goAsync()
        BackgroundWork.begin()
        val ctx = context.applicationContext
        Thread {
            try {
                handle(ctx, intent, held)
            } catch (t: Throwable) {
                Log.w(TAG, "deliver failed: ${t.javaClass.simpleName}")
            } finally {
                BackgroundWork.end()
                pending.finish()
            }
        }.start()
    }

    private fun handle(ctx: Context, intent: Intent, held: Boolean) {
        val parts = Telephony.Sms.Intents.getMessagesFromIntent(intent)
        if (parts.isNullOrEmpty()) return
        val first = parts[0] ?: return
        val address = first.displayOriginatingAddress ?: first.originatingAddress ?: return
        val body = parts.joinToString("") { it?.displayMessageBody ?: "" }
        val received = System.currentTimeMillis()
        val subId = intent.getIntExtra(
            SubscriptionManager.EXTRA_SUBSCRIPTION_INDEX,
            intent.getIntExtra("subscription", -1)
        )
        val slot = Subs.slotForSubId(ctx, subId)
        val providerId = if (held) ProviderSync.writeInbox(ctx, address, body, received, first.timestampMillis, subId) else -1L
        if (!NativeCore.ensure(ctx)) return
        val json = JSONObject().apply {
            if (providerId >= 0) put("providerId", providerId)
            if (!held) {
                put("source", "companionSms")
                put("smsFingerprint", ProviderSync.smsFingerprint(ctx, address, body, first.timestampMillis, subId))
            }
            put("message", JSONObject().apply {
                put("sender", address)
                put("body", body)
                PhoneContacts.addName(ctx, address, this)
                put("simSlot", slot)
                put("timestampMs", received)
            })
        }
        val out = NativeCore.ingest(json.toString()) ?: run {
            Log.w(TAG, "ingest rejected")
            return
        }
        val o = JSONObject(out)
        Notifier.incoming(ctx, o, slot)
        // Widgets: only messages that would notify (spam and blocked stay out).
        // A vaulted thread never reaches a widget (its message text would sit in plain preferences).
        if (o.optBoolean("notify") && !o.optBoolean("vaulted")) {
            try {
                val widgetTitle = PhoneContacts.resolve(ctx, address)
                    ?: SniptWidgets.resolveSavedContact(ctx, address)
                    ?: o.optString("title", "").ifBlank { address }
                SniptWidgets.noteIncoming(
                    ctx,
                    widgetTitle,
                    o.optString("body", ""),
                    o.optBoolean("hasOtp"),
                    received,
                    o.optLong("threadId", 0L),
                    o.optLong("msgId", 0L),
                    address,
                    o.optString("inboxTab", ""),
                    o.optJSONObject("tabUnread"),
                    if (o.has("unreadTotal")) o.optInt("unreadTotal", -1) else -1
                )
            } catch (t: Throwable) {
                Log.w(TAG, "widget update failed: ${t.javaClass.simpleName}")
            }
        }
    }

    companion object {
        private const val TAG = "SniptDeliver"
    }
}
