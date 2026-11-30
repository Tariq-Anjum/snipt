package app.snipt.telephony

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.widget.Toast
import androidx.core.app.RemoteInput
import org.json.JSONArray
import org.json.JSONObject

/**
 * Notification actions (not exported). Works with the UI closed.
 *
 * Every action first asks the core to validate its source (`actionTarget`):
 * the message must still exist and come from the address the notification
 * was posted for. Ids are never reused, so after the message is deleted the
 * action is inert (its notification is dropped). The provider id comes from
 * the core, not from the intent.
 *
 * Mark read / Delete verify provider writes when Snipt holds the SMS role.
 * In companion mode they change Snipt’s copy. A failed action is retryable.
 * Mark read covers the whole conversation up to the notified message (the notification shows only the newest
 * one) and clears the notifications of exactly the messages it marked (newer unread messages keep theirs, and
 * the group summary follows); Delete removes just its own message.
 */
class NotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        BackgroundWork.begin()
        val ctx = context.applicationContext
        // RemoteInput results must be read from the delivered intent.
        val reply = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(Notifier.KEY_REPLY)?.toString()
        Thread {
            try {
                handle(ctx, intent, reply)
            } catch (t: Throwable) {
                Log.w(TAG, "action failed: ${t.javaClass.simpleName}")
            } finally {
                BackgroundWork.end()
                pending.finish()
            }
        }.start()
    }

    private fun toast(ctx: Context, res: Int) {
        Handler(Looper.getMainLooper()).post { Toast.makeText(ctx, res, Toast.LENGTH_SHORT).show() }
    }

    private fun handle(ctx: Context, intent: Intent, reply: String?) {
        if (!NativeCore.ensure(ctx)) return
        val msgId = intent.getLongExtra(Notifier.EXTRA_MSG_ID, -1)
        val address = intent.getStringExtra(Notifier.EXTRA_ADDRESS) ?: ""
        val threadId = intent.getLongExtra(Notifier.EXTRA_THREAD_ID, -1)
        val notifId = intent.getIntExtra(Notifier.EXTRA_NOTIF_ID, 0)
        val tag = intent.getStringExtra(Notifier.EXTRA_NOTIF_TAG)
        val slot = intent.getIntExtra(Notifier.EXTRA_SIM_SLOT, 0)
        val result = NativeCore.actionTarget(msgId, address)
        if (result == null) {
            toast(ctx, R.string.snipt_action_failed)
            return
        }
        val target = if (result == "null") null else JSONObject(result)
        if (target == null || target.optLong("threadId", -2) != threadId) {
            Log.i(TAG, "stale notification action ignored")
            Notifier.cancel(ctx, notifId, tag)
            toast(ctx, R.string.snipt_action_stale)
            return
        }
        val providerId = if (target.isNull("providerId")) -1L else target.optLong("providerId", -1L)
        // S15: an MMS lives in content://mms (separate id namespace).
        val mmsId = if (target.isNull("mmsId")) -1L else target.optLong("mmsId", -1L)
        val row = if (mmsId >= 0) Row(mmsId, true) else Row(providerId, false)
        when (intent.action) {
            Notifier.ACTION_MARK_READ -> {
                val read = markThreadRead(ctx, msgId)
                if (read != null) {
                    Notifier.cancelMessages(ctx, threadId, read + msgId)
                } else {
                    toast(ctx, R.string.snipt_action_failed)
                }
            }
            Notifier.ACTION_DELETE -> {
                val ok = row.id < 0 || ProviderSync.delete(ctx, listOf(row.id), row.mms, localWhenNotDefault = true).all { it.second }
                if (ok && NativeCore.deleteMessage(msgId)) {
                    Notifier.cancel(ctx, notifId, tag)
                } else {
                    toast(ctx, R.string.snipt_action_failed)
                }
            }
            Notifier.ACTION_COPY_OTP -> {
                val code = NativeCore.otpCode(msgId) ?: return
                SecureClipboard.copy(ctx, code, SecureClipboard.DEFAULT_CLEAR_MS) { ok ->
                    toast(ctx, if (ok) R.string.snipt_code_copied else R.string.snipt_copy_failed)
                }
            }
            Notifier.ACTION_REPLY -> {
                val text = reply?.trim().orEmpty()
                val title = intent.getStringExtra(Notifier.EXTRA_TITLE) ?: ""
                if (text.isEmpty()) return
                val conversation = intent.getStringExtra(Notifier.EXTRA_CONVERSATION_KEY).orEmpty()
                if (conversation.isNotEmpty() || address.startsWith("companion:")) {
                    val sent = SniptNotificationListenerService.reply(ctx, conversation, address, text).optBoolean("sent")
                    Notifier.replied(ctx, notifId, tag, title, text, if (sent) Notifier.ReplyState.SENT else Notifier.ReplyState.FAILED)
                    return
                }
                val q = NativeCore.queueOutgoing(
                    JSONObject()
                        .put("threadId", threadId)
                        .put("address", address)
                        .put("replyTo", msgId)
                        .put("body", text)
                        .put("simSlot", slot)
                        .toString()
                )
                if (q == null) {
                    Log.w(TAG, "reply rejected")
                    Notifier.replied(ctx, notifId, tag, title, text, Notifier.ReplyState.FAILED)
                    return
                }
                val o = JSONObject(q)
                // "Sending..." now; the sent callback reports the outcome.
                Notifier.replied(ctx, notifId, tag, title, text, Notifier.ReplyState.SENDING)
                val handedOff = SmsSender.send(
                    ctx, o.getLong("id"), o.getString("address"), text, slot,
                    SmsSender.Reply(notifId, tag, title, text)
                )
                if (!handedOff) Notifier.replied(ctx, notifId, tag, title, text, Notifier.ReplyState.FAILED)
                // Replying reads the conversation (best-effort; failure keeps it unread).
                markThreadRead(ctx, msgId)
            }
        }
    }

    /**
     * Marks every unread incoming message of the conversation up to [msgId]: the provider rows first (verified
     * when Snipt holds the role), then the core. The local write must succeed too (false = the message is gone
     * or the core failed): the action stays retryable instead of "done". Returns the ids of the messages that were
     * marked (null on failure), so only their notifications are cancelled.
     */
    private fun markThreadRead(ctx: Context, msgId: Long): Set<Long>? {
        val targets = JSONArray(NativeCore.readTargets(msgId) ?: return null)
        val sms = ArrayList<Long>()
        val mms = ArrayList<Long>()
        val ids = HashSet<Long>()
        for (i in 0 until targets.length()) {
            val t = targets.getJSONObject(i)
            ids.add(t.getLong("msgId"))
            val mmsId = if (t.isNull("mmsId")) -1L else t.optLong("mmsId", -1L)
            val providerId = if (t.isNull("providerId")) -1L else t.optLong("providerId", -1L)
            if (mmsId >= 0) mms.add(mmsId) else if (providerId >= 0) sms.add(providerId)
        }
        val ok = ProviderSync.markRead(ctx, sms, false, localWhenNotDefault = true).all { it.second } &&
            ProviderSync.markRead(ctx, mms, true, localWhenNotDefault = true).all { it.second }
        return if (ok && NativeCore.markRead(msgId)) ids else null
    }

    /** A provider row: id in content://sms (mms=false) or content://mms. */
    private data class Row(val id: Long, val mms: Boolean)

    companion object {
        private const val TAG = "SniptAction"
    }
}
