package app.snipt.telephony

import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.res.ColorStateList
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.format.DateUtils
import android.util.SizeF
import android.view.View
import android.widget.RemoteViews
import org.json.JSONArray
import org.json.JSONObject
import java.security.MessageDigest
import java.security.SecureRandom
import java.text.NumberFormat
import java.util.Base64
import java.util.Locale
import kotlin.math.roundToLong

/**
 * Home-screen widgets ("Liquid Glass" look: translucent rounded card, 1 dp
 * highlight stroke; RemoteViews cannot blur, so the glass is a gradient).
 *
 * Data: a small JSON snapshot in app-private SharedPreferences, written by
 * the web UI (`updateWidgets`, built from masked, OTP-free data) and bumped
 * natively when an SMS arrives while the UI is closed. One-time codes are
 * never written: an OTP message shows as "Verification code".
 */
object SniptWidgets {
    const val EXTRA_TAB = "app.snipt.widget.TAB"
    const val EXTRA_THREAD = "app.snipt.widget.THREAD"
    const val EXTRA_TOKEN = "app.snipt.widget.TOKEN"
    const val ACTION_SELECT_TAB = "app.snipt.widget.SELECT_TAB"
    const val EXTRA_SELECT_TAB = "app.snipt.widget.SELECT_TAB_NAME"
    const val ACTION_OTP_EXPIRED = "app.snipt.widget.OTP_EXPIRED"

    private const val PREFS = "snipt_widgets"
    private const val KEY = "snapshot"
    private const val KEY_EPOCH = "widgetEpoch"
    private const val KEY_VAULTED = "vaulted_threads"
    private const val KEY_TOKEN = "launch_token"
    private const val KEY_SAVED_CONTACTS = "saved_contacts"
    private const val REQ_OTP_EXPIRED = 9001
    private const val MAX_LATEST = 4
    private const val MAX_TEXT = 120
    private const val OTP_WINDOW_MS = 15 * 60_000L
    private val DLT_PREFIX = Regex("^[A-Za-z]{2}-[A-Za-z0-9]+")

    private val TAB_ORDER = arrayOf("All", "Personal", "OTP", "Banking", "Transactions")
    val ALLOWED_TABS: Set<String> = TAB_ORDER.toSet()

    private val AVATARS = intArrayOf(
        R.drawable.snipt_widget_avatar_0,
        R.drawable.snipt_widget_avatar_1,
        R.drawable.snipt_widget_avatar_2,
        R.drawable.snipt_widget_avatar_3,
        R.drawable.snipt_widget_avatar_4,
        R.drawable.snipt_widget_avatar_5,
    )

    private val CHIP_IDS = intArrayOf(
        R.id.snipt_w_chip0,
        R.id.snipt_w_chip1,
        R.id.snipt_w_chip2,
        R.id.snipt_w_chip3,
        R.id.snipt_w_chip4,
    )

    private val ROW_A = intArrayOf(R.id.snipt_w_a_row0, R.id.snipt_w_a_row1, R.id.snipt_w_a_row2, R.id.snipt_w_a_row3)
    private val AVATAR_A = intArrayOf(R.id.snipt_w_a_avatar0, R.id.snipt_w_a_avatar1, R.id.snipt_w_a_avatar2, R.id.snipt_w_a_avatar3)
    private val TITLE_A = intArrayOf(R.id.snipt_w_a_title0, R.id.snipt_w_a_title1, R.id.snipt_w_a_title2, R.id.snipt_w_a_title3)
    private val DOT_A = intArrayOf(R.id.snipt_w_a_dot0, R.id.snipt_w_a_dot1, R.id.snipt_w_a_dot2, R.id.snipt_w_a_dot3)
    private val TIME_A = intArrayOf(R.id.snipt_w_a_time0, R.id.snipt_w_a_time1, R.id.snipt_w_a_time2, R.id.snipt_w_a_time3)
    private val BODY_A = intArrayOf(R.id.snipt_w_a_body0, R.id.snipt_w_a_body1, R.id.snipt_w_a_body2, R.id.snipt_w_a_body3)
    private val COPY_A = intArrayOf(R.id.snipt_w_a_copy0, R.id.snipt_w_a_copy1, R.id.snipt_w_a_copy2, R.id.snipt_w_a_copy3)

    private val ROW_B = intArrayOf(R.id.snipt_w_b_row0, R.id.snipt_w_b_row1, R.id.snipt_w_b_row2, R.id.snipt_w_b_row3)
    private val AVATAR_B = intArrayOf(R.id.snipt_w_b_avatar0, R.id.snipt_w_b_avatar1, R.id.snipt_w_b_avatar2, R.id.snipt_w_b_avatar3)
    private val TITLE_B = intArrayOf(R.id.snipt_w_b_title0, R.id.snipt_w_b_title1, R.id.snipt_w_b_title2, R.id.snipt_w_b_title3)
    private val DOT_B = intArrayOf(R.id.snipt_w_b_dot0, R.id.snipt_w_b_dot1, R.id.snipt_w_b_dot2, R.id.snipt_w_b_dot3)
    private val TIME_B = intArrayOf(R.id.snipt_w_b_time0, R.id.snipt_w_b_time1, R.id.snipt_w_b_time2, R.id.snipt_w_b_time3)
    private val BODY_B = intArrayOf(R.id.snipt_w_b_body0, R.id.snipt_w_b_body1, R.id.snipt_w_b_body2, R.id.snipt_w_b_body3)
    private val COPY_B = intArrayOf(R.id.snipt_w_b_copy0, R.id.snipt_w_b_copy1, R.id.snipt_w_b_copy2, R.id.snipt_w_b_copy3)

    private val CAT_ROWS = intArrayOf(R.id.snipt_b_cat0, R.id.snipt_b_cat1, R.id.snipt_b_cat2)
    private val CAT_NAMES = intArrayOf(R.id.snipt_b_cat0_name, R.id.snipt_b_cat1_name, R.id.snipt_b_cat2_name)
    private val CAT_AMTS = intArrayOf(R.id.snipt_b_cat0_amt, R.id.snipt_b_cat1_amt, R.id.snipt_b_cat2_amt)
    private val CAT_BARS = intArrayOf(R.id.snipt_b_cat0_bar, R.id.snipt_b_cat1_bar, R.id.snipt_b_cat2_bar)

    fun epoch(ctx: Context): Long = synchronized(this) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getLong(KEY_EPOCH, 0L)
    }

    fun markVaulted(ctx: Context, threadIds: List<Long>, vaulted: Boolean): Boolean {
        if (threadIds.isEmpty()) return true
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val next = HashSet(prefs.getStringSet(KEY_VAULTED, emptySet()) ?: emptySet())
            for (id in threadIds) {
                if (id > 0L) {
                    if (vaulted) next.add(id.toString()) else next.remove(id.toString())
                }
            }
            return prefs.edit().putStringSet(KEY_VAULTED, next).commit()
        }
    }

    /** Replaces the widget vaulted-thread set with the store's current vault membership. */
    fun replaceVaulted(ctx: Context, threadIds: List<Long>): Boolean {
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val next = HashSet<String>()
            for (id in threadIds) {
                if (id > 0L) next.add(id.toString())
            }
            return prefs.edit().putStringSet(KEY_VAULTED, next).commit()
        }
    }

    /** Pushes vault membership (replace on cold start, union on restore) and clears/refreshes all widget previews. */
    fun syncVaulted(ctx: Context, threadIds: List<Long>, replace: Boolean = false): Boolean {
        synchronized(this) {
            val vaultedWritten = if (replace) replaceVaulted(ctx, threadIds) else markVaulted(ctx, threadIds, true)
            val cleared = clearPreviews(ctx)
            return vaultedWritten && cleared
        }
    }

    private fun vaultedSet(prefs: SharedPreferences): Set<Long> =
        prefs.getStringSet(KEY_VAULTED, emptySet())?.mapNotNull { it.toLongOrNull() }?.toSet() ?: emptySet()

    private fun filterItems(items: JSONArray?, vaulted: Set<Long>): JSONArray {
        val out = JSONArray()
        if (items == null) return out
        for (i in 0 until items.length()) {
            val o = items.optJSONObject(i) ?: continue
            val tid = o.optLong("threadId", -1L)
            if (tid <= 0L || tid !in vaulted) out.put(o)
        }
        return out
    }

    private fun filterSnapshot(snap: JSONObject, vaulted: Set<Long>): JSONObject {
        if (vaulted.isEmpty()) return snap
        val out = JSONObject(snap.toString())
        if (out.has("latest")) {
            out.put("latest", filterItems(out.optJSONArray("latest"), vaulted))
        }
        val tabsObj = out.optJSONObject("tabs")
        if (tabsObj != null) {
            val nextTabs = JSONObject()
            val keys = tabsObj.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                val tabObj = tabsObj.optJSONObject(key) ?: continue
                val items = filterItems(tabObj.optJSONArray("items"), vaulted)
                if (items.length() > 0) {
                    nextTabs.put(key, JSONObject(tabObj.toString()).put("items", items))
                }
            }
            out.put("tabs", nextTabs)
        }
        return out
    }

    fun store(ctx: Context, snapshot: String, expectedEpoch: Long? = null): Boolean {
        val raw = try {
            JSONObject(snapshot)
        } catch (_: Exception) {
            return false
        }
        val v = raw.optInt("v")
        if (v != 1 && v != 2) return false
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val curEpoch = prefs.getLong(KEY_EPOCH, 0L)
            if (expectedEpoch != null && expectedEpoch < curEpoch) return false
            val filtered = filterSnapshot(raw, vaultedSet(prefs))
            prefs.edit().putString(KEY, filtered.toString()).apply()
            refreshAll(ctx, filtered)
            return true
        }
    }

    /**
     * Drops the message previews at once (synchronous write) when a conversation moves into the vault; the next
     * snapshot from the UI, which leaves vaulted conversations out, fills them again. False when the write
     * failed: the stored snapshot still has the previews, so the widgets are drawn blank from memory anyway and
     * the caller reports the failure.
     */
    fun clearPreviews(ctx: Context): Boolean {
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val nextEpoch = prefs.getLong(KEY_EPOCH, 0L) + 1L
            val snap = load(ctx)
            if (snap == null) {
                val written = prefs.edit().putLong(KEY_EPOCH, nextEpoch).commit()
                refreshAll(ctx, null)
                return written
            }
            snap.remove("latest")
            snap.remove("tabs")
            val written = prefs.edit().putLong(KEY_EPOCH, nextEpoch).putString(KEY, snap.toString()).commit()
            refreshAll(ctx, snap)
            return written
        }
    }

    private fun prependItem(parent: JSONObject, key: String, item: JSONObject) {
        val old = parent.optJSONArray(key) ?: JSONArray()
        val tid = item.optLong("threadId", 0L)
        val next = JSONArray().put(item)
        for (i in 0 until old.length()) {
            if (next.length() >= MAX_LATEST) break
            val prev = old.optJSONObject(i) ?: continue
            if (tid > 0L && prev.optLong("threadId", 0L) == tid) continue
            next.put(prev)
        }
        parent.put(key, next)
    }

    private fun removeThreadItem(tabObj: JSONObject, threadId: Long): JSONObject? {
        val old = tabObj.optJSONArray("items") ?: return null
        val next = JSONArray()
        var removed: JSONObject? = null
        for (i in 0 until old.length()) {
            val prev = old.optJSONObject(i) ?: continue
            if (removed == null && prev.optLong("threadId", 0L) == threadId) {
                removed = prev
                continue
            }
            next.put(prev)
        }
        if (removed != null) tabObj.put("items", next)
        return removed
    }

    private fun findThreadUnread(items: JSONArray?, threadId: Long): Int {
        if (items == null) return 0
        for (i in 0 until items.length()) {
            val o = items.optJSONObject(i) ?: continue
            if (o.optLong("threadId", 0L) == threadId) {
                return maxOf(0, o.optInt("unreadCount", if (o.optBoolean("unread", false)) 1 else 0))
            }
        }
        return 0
    }

    private fun freshOtpTs(otpTab: JSONObject?, threadId: Long, ts: Long): Long {
        if (threadId <= 0L || otpTab == null) return 0L
        val items = otpTab.optJSONArray("items") ?: return 0L
        for (i in 0 until items.length()) {
            val prev = items.optJSONObject(i) ?: continue
            if (prev.optLong("threadId", 0L) != threadId) continue
            val otpTs = prev.optLong("otpTs", 0L).takeIf { it > 0L }
                ?: if (prev.optBoolean("otp", false)) prev.optLong("ts", 0L) else 0L
            return if (otpTs > 0L && otpTs + OTP_WINDOW_MS > ts) otpTs else 0L
        }
        return 0L
    }

    /** Called by the SMS receiver after a successful ingest (no UI running). */
    fun noteIncoming(
        ctx: Context,
        title: String,
        body: String,
        hasOtp: Boolean,
        ts: Long,
        threadId: Long = 0L,
        msgId: Long = 0L,
        address: String = "",
        inboxTab: String = "",
        tabUnread: JSONObject? = null,
        unreadTotal: Int = -1,
    ) {
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val vaulted = vaultedSet(prefs)
            if (threadId > 0L && threadId in vaulted) return
            val base = load(ctx) ?: JSONObject().put("v", 2).put("previews", true).put("unread", 0)
            val snap = filterSnapshot(base, vaulted)
            snap.put("unread", if (unreadTotal >= 0) unreadTotal else snap.optInt("unread") + 1)
            val shown = if (hasOtp) ctx.getString(R.string.snipt_widget_code) else body
            val item = JSONObject()
                .put("title", clip(title))
                .put("body", clip(shown))
                .put("ts", ts)
                .put("unread", true)
                .put("otp", hasOtp)
            if (threadId > 0L) item.put("threadId", threadId)
            if (msgId > 0L) item.put("msgId", msgId)
            if (address.isNotEmpty()) item.put("address", address)
            prependItem(snap, "latest", item)
            val tabsObj = snap.optJSONObject("tabs") ?: JSONObject().also { snap.put("tabs", it) }
            val activeOtpTs = if (hasOtp) ts else freshOtpTs(tabsObj.optJSONObject("OTP"), threadId, ts)
            if (activeOtpTs > 0L) item.put("otpTs", activeOtpTs)
            if (hasOtp) snap.put("newestOtpMs", ts)
            val targetTab = when {
                hasOtp -> "OTP"
                activeOtpTs > 0L -> "OTP"
                inboxTab in ALLOWED_TABS && inboxTab != "All" -> inboxTab
                else -> ""
            }
            var movedUnread = 0
            if (threadId > 0L) {
                for (tab in TAB_ORDER) {
                    if (tab == "All" || tab == targetTab) continue
                    val oldObj = tabsObj.optJSONObject(tab) ?: continue
                    val removed = removeThreadItem(oldObj, threadId)
                    if (removed != null) {
                        val prevCount = maxOf(
                            0,
                            removed.optInt("unreadCount", if (removed.optBoolean("unread", false)) 1 else 0),
                        )
                        movedUnread += prevCount
                        if (tabUnread == null && prevCount > 0) {
                            oldObj.put("unread", maxOf(0, oldObj.optInt("unread", 0) - prevCount))
                        }
                    }
                }
            }
            if (targetTab.isNotEmpty()) {
                val tabObj = tabsObj.optJSONObject(targetTab)
                    ?: JSONObject().put("unread", 0).put("items", JSONArray()).also { tabsObj.put(targetTab, it) }
                val sameTabPrev = if (threadId > 0L) findThreadUnread(tabObj.optJSONArray("items"), threadId) else 0
                item.put("unreadCount", maxOf(movedUnread, sameTabPrev) + 1)
                if (tabUnread == null) {
                    tabObj.put("unread", tabObj.optInt("unread", 0) + movedUnread + 1)
                }
                prependItem(tabObj, "items", item)
            }
            if (tabUnread != null) {
                for (tab in TAB_ORDER) {
                    if (tab == "All") continue
                    val obj = tabsObj.optJSONObject(tab) ?: continue
                    if (tabUnread.has(tab)) {
                        obj.put("unread", maxOf(0, tabUnread.optInt(tab, 0)))
                    }
                }
            }
            snap.put("updatedAt", ts)
            prefs.edit().putString(KEY, snap.toString()).apply()
            refreshAll(ctx, snap, flipSms = true)
        }
    }

    fun storeSavedContacts(ctx: Context, contacts: Map<String, String>): Boolean {
        val obj = JSONObject()
        for ((rawPhone, rawName) in contacts) {
            val norm = normalizePhone(rawPhone)
            val name = rawName.trim()
            if (norm.length >= 10 && name.isNotEmpty()) obj.put(norm, name)
        }
        synchronized(this) {
            return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putString(KEY_SAVED_CONTACTS, obj.toString())
                .commit()
        }
    }

    fun resolveSavedContact(ctx: Context, sender: String): String? {
        if (!looksLikePhoneNumber(sender)) return null
        val norm = normalizePhone(sender)
        if (norm.length < 10) return null
        val raw = synchronized(this) {
            ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_SAVED_CONTACTS, null)
        } ?: return null
        return try {
            JSONObject(raw).optString(norm, "").takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        }
    }

    internal fun looksLikePhoneNumber(sender: String): Boolean {
        val trimmed = sender.trim()
        if (trimmed.isEmpty()) return false
        if (DLT_PREFIX.containsMatchIn(trimmed)) return false
        val digits = trimmed.filter { it.isDigit() }
        return digits.length in 10..15 && trimmed.all { it.isDigit() || it in "+()-" || it.isWhitespace() }
    }

    internal fun normalizePhone(raw: String): String {
        val digits = raw.filter { it.isDigit() }
        if (digits.length == 12 && digits.startsWith("91")) return digits.substring(2)
        if (digits.length == 11 && digits.startsWith("0")) return digits.substring(1)
        if (digits.length > 10) return digits.takeLast(10)
        return digits
    }

    fun launchToken(ctx: Context): String {
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val existing = prefs.getString(KEY_TOKEN, null)
            if (!existing.isNullOrEmpty()) return existing
            val bytes = ByteArray(32)
            SecureRandom().nextBytes(bytes)
            val token = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
            prefs.edit().putString(KEY_TOKEN, token).commit()
            return token
        }
    }

    fun isValidLaunchToken(ctx: Context, candidate: String?): Boolean {
        if (candidate.isNullOrEmpty()) return false
        val expected = synchronized(this) {
            ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_TOKEN, null)
        } ?: return false
        if (expected.isEmpty()) return false
        return MessageDigest.isEqual(
            expected.toByteArray(Charsets.UTF_8),
            candidate.toByteArray(Charsets.UTF_8),
        )
    }

    internal fun otpExpiryDeadlineMs(snap: JSONObject?, now: Long): Long {
        if (snap == null) return 0L
        val newestOtpMs = snap.optLong("newestOtpMs", 0L)
        if (newestOtpMs <= 0L) return 0L
        val otpItems = snap.optJSONObject("tabs")?.optJSONObject("OTP")?.optJSONArray("items") ?: return 0L
        if (otpItems.length() == 0) return 0L
        val deadline = newestOtpMs + OTP_WINDOW_MS
        return if (now < deadline) deadline else 0L
    }

    internal fun hasExpiredOtpTab(snap: JSONObject?, now: Long): Boolean {
        if (snap == null) return false
        val newestOtpMs = snap.optLong("newestOtpMs", 0L)
        if (newestOtpMs <= 0L) return false
        val otpItems = snap.optJSONObject("tabs")?.optJSONObject("OTP")?.optJSONArray("items") ?: return false
        if (otpItems.length() == 0) return false
        return now >= newestOtpMs + OTP_WINDOW_MS
    }

    internal fun resolveSmsRenderIds(
        requestedIds: IntArray,
        allIds: IntArray,
        snap: JSONObject?,
        now: Long,
    ): IntArray {
        if (allIds.isEmpty()) return requestedIds
        return if (hasExpiredOtpTab(snap, now)) allIds else requestedIds
    }

    private fun otpExpiryPendingIntent(ctx: Context): PendingIntent {
        val i = Intent(ctx, SmsWidgetProvider::class.java).apply {
            action = ACTION_OTP_EXPIRED
        }
        return PendingIntent.getBroadcast(
            ctx,
            REQ_OTP_EXPIRED,
            i,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    fun cancelOtpExpiryAlarm(ctx: Context) {
        synchronized(this) {
            val am = ctx.getSystemService(AlarmManager::class.java) ?: return
            am.cancel(otpExpiryPendingIntent(ctx))
        }
    }

    private fun syncOtpExpiryAlarm(ctx: Context, snap: JSONObject?, now: Long, hasSmsWidgets: Boolean) {
        val am = ctx.getSystemService(AlarmManager::class.java) ?: return
        val pi = otpExpiryPendingIntent(ctx)
        val deadline = if (hasSmsWidgets) otpExpiryDeadlineMs(snap, now) else 0L
        if (deadline > 0L) {
            am.set(AlarmManager.RTC, deadline, pi)
        } else {
            am.cancel(pi)
        }
    }

    fun selectTab(ctx: Context, widgetId: Int, tab: String) {
        if (widgetId == AppWidgetManager.INVALID_APPWIDGET_ID || tab !in ALLOWED_TABS) return
        synchronized(this) {
            ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("tab_$widgetId", tab).apply()
            renderSms(ctx, AppWidgetManager.getInstance(ctx), intArrayOf(widgetId), flip = true)
        }
    }

    fun removeWidgetPrefs(ctx: Context, ids: IntArray) {
        if (ids.isEmpty()) return
        val ed = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
        for (id in ids) {
            ed.remove("tab_$id").remove("page_$id")
        }
        ed.apply()
    }

    private fun clip(s: String) = if (s.length > MAX_TEXT) s.substring(0, MAX_TEXT) else s

    private fun load(ctx: Context): JSONObject? = try {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY, null)?.let { JSONObject(it) }
    } catch (_: Exception) {
        null
    }

    fun refreshAll(ctx: Context, passedSnap: JSONObject? = null, flipSms: Boolean = false) {
        synchronized(this) {
            val snap = passedSnap ?: load(ctx)
            val mgr = AppWidgetManager.getInstance(ctx)
            val sms = mgr.getAppWidgetIds(ComponentName(ctx, SmsWidgetProvider::class.java))
            if (sms.isNotEmpty()) renderSms(ctx, mgr, sms, snap, flipSms)
            else cancelOtpExpiryAlarm(ctx)
            val budget = mgr.getAppWidgetIds(ComponentName(ctx, BudgetWidgetProvider::class.java))
            if (budget.isNotEmpty()) renderBudget(ctx, mgr, budget, snap)
        }
    }

    private fun openApp(ctx: Context, tab: String, req: Int, threadId: Long = -1L): PendingIntent? {
        val i = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName) ?: return null
        i.flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
        i.putExtra(EXTRA_TAB, tab)
        i.putExtra(EXTRA_TOKEN, launchToken(ctx))
        if (threadId > 0L) i.putExtra(EXTRA_THREAD, threadId)
        i.data = Uri.parse("snipt-widget://open/$tab/${if (threadId > 0L) threadId else 0}/$req")
        return PendingIntent.getActivity(ctx, req, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun selectTabIntent(ctx: Context, widgetId: Int, chipIndex: Int, tab: String): PendingIntent {
        val i = Intent(ctx, SmsWidgetProvider::class.java).apply {
            action = ACTION_SELECT_TAB
            putExtra(EXTRA_SELECT_TAB, tab)
            putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widgetId)
            data = Uri.parse("snipt-widget://tab/$widgetId/$tab")
        }
        val req = widgetId * 100 + 20 + chipIndex
        return PendingIntent.getBroadcast(ctx, req, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun copyOtpIntent(ctx: Context, msgId: Long, address: String, threadId: Long, req: Int): PendingIntent {
        val i = Intent(ctx, NotificationActionReceiver::class.java).apply {
            action = Notifier.ACTION_COPY_OTP
            data = Notifier.actionUri(Notifier.ACTION_COPY_OTP, msgId, threadId)
            putExtra(Notifier.EXTRA_MSG_ID, msgId)
            putExtra(Notifier.EXTRA_ADDRESS, address)
            putExtra(Notifier.EXTRA_THREAD_ID, threadId)
            putExtra(Notifier.EXTRA_NOTIF_ID, -1)
        }
        return PendingIntent.getBroadcast(ctx, req, i, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    private fun parseAccent(snap: JSONObject?): Int? {
        if (Build.VERSION.SDK_INT < 31 || snap == null) return null
        val hex = snap.optString("accent", "")
        if (!hex.startsWith("#") || (hex.length != 7 && hex.length != 9)) return null
        return try {
            Color.parseColor(hex)
        } catch (_: Exception) {
            null
        }
    }

    private fun onAccentColor(accent: Int): Int {
        val r = Color.red(accent) / 255.0
        val g = Color.green(accent) / 255.0
        val b = Color.blue(accent) / 255.0
        return if (0.2126 * r + 0.7152 * g + 0.0722 * b > 0.55) 0xFF09090B.toInt() else 0xFFFFFFFF.toInt()
    }

    private fun avatarFor(title: String): Pair<Int, String> {
        var h = 0
        for (ch in title) h = h * 31 + ch.code
        val idx = (h and 0x7FFFFFFF) % AVATARS.size
        val initial = title.firstOrNull { it.isLetterOrDigit() }?.uppercaseChar()?.toString() ?: "#"
        return AVATARS[idx] to initial
    }

    private fun inr(v: Double): String {
        val f = NumberFormat.getNumberInstance(Locale("en", "IN"))
        f.maximumFractionDigits = 0
        return "₹" + f.format(v.roundToLong())
    }

    // ---- SMS widget -------------------------------------------------------

    private data class TabEntry(val key: String, val label: String, val unread: Int, val items: JSONArray)

    private fun tabLabel(ctx: Context, key: String): String = when (key) {
        "Personal" -> ctx.getString(R.string.snipt_widget_tab_personal)
        "OTP" -> ctx.getString(R.string.snipt_widget_tab_otp)
        "Banking" -> ctx.getString(R.string.snipt_widget_tab_banking)
        "Transactions" -> ctx.getString(R.string.snipt_widget_tab_transactions)
        else -> ctx.getString(R.string.snipt_widget_tab_all)
    }

    private fun visibleTabs(ctx: Context, snap: JSONObject?, now: Long): List<TabEntry> {
        if (snap == null) return emptyList()
        val latest = snap.optJSONArray("latest") ?: JSONArray()
        val tabsObj = snap.optJSONObject("tabs")
        val newestOtpMs = snap.optLong("newestOtpMs", 0L)
        val out = ArrayList<TabEntry>()
        for (key in TAB_ORDER) {
            if (key == "All") continue
            if (key == "OTP" && (newestOtpMs <= 0L || now >= newestOtpMs + OTP_WINDOW_MS)) continue
            val obj = tabsObj?.optJSONObject(key) ?: continue
            val items = obj.optJSONArray("items") ?: continue
            if (items.length() == 0) continue
            out.add(TabEntry(key, tabLabel(ctx, key), obj.optInt("unread", 0), items))
        }
        if (latest.length() > 0 || out.isNotEmpty()) {
            out.add(0, TabEntry("All", tabLabel(ctx, "All"), snap.optInt("unread", 0), latest))
        }
        return out
    }

    fun renderSms(
        ctx: Context,
        mgr: AppWidgetManager,
        ids: IntArray,
        passedSnap: JSONObject? = null,
        flip: Boolean = false,
    ) {
        synchronized(this) {
            val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val snap = passedSnap ?: load(ctx)
            val now = System.currentTimeMillis()
            val safeSnap = snap?.let { filterSnapshot(it, vaultedSet(prefs)) }
            val tabs = visibleTabs(ctx, safeSnap, now)
            val unreadTotal = safeSnap?.optInt("unread") ?: 0
            val previews = safeSnap?.optBoolean("previews", true) ?: true
            val contactsGranted = safeSnap?.optBoolean("contactsGranted", true) ?: true
            val accent = parseAccent(safeSnap)

            val allIds = mgr.getAppWidgetIds(ComponentName(ctx, SmsWidgetProvider::class.java))
            val renderIds = resolveSmsRenderIds(ids, allIds, safeSnap, now)
            val hasSmsWidgets = allIds.isNotEmpty() || renderIds.isNotEmpty()

            for (widgetId in renderIds) {
                val flipWidget = flip && widgetId in ids
                val savedTab = prefs.getString("tab_$widgetId", "All") ?: "All"
                val activeTab = tabs.firstOrNull { it.key == savedTab } ?: tabs.firstOrNull()
                val effectiveKey = activeTab?.key ?: "All"
                if (effectiveKey != savedTab) prefs.edit().putString("tab_$widgetId", effectiveKey).apply()

                val curPage = prefs.getInt("page_$widgetId", 0).coerceIn(0, 1)
                val targetPage = if (flipWidget) 1 - curPage else curPage
                if (flipWidget) prefs.edit().putInt("page_$widgetId", targetPage).apply()

                val items = activeTab?.items ?: JSONArray()
                val emptyText = if (safeSnap == null || tabs.isEmpty()) {
                    ctx.getString(R.string.snipt_widget_empty)
                } else {
                    ctx.getString(R.string.snipt_widget_empty_tab, activeTab?.label ?: tabLabel(ctx, "All"))
                }

                val sRv = buildSmsSmallRv(
                    ctx, widgetId, items, emptyText, unreadTotal, previews, contactsGranted, accent, now
                )
                val mRv = buildSmsListRv(
                    ctx, R.layout.snipt_widget_sms, 2, widgetId, safeSnap, tabs, effectiveKey,
                    items, emptyText, unreadTotal, previews, contactsGranted, accent, targetPage, flipWidget, now
                )
                if (Build.VERSION.SDK_INT >= 31) {
                    val lRv = buildSmsListRv(
                        ctx, R.layout.snipt_widget_sms_l, 4, widgetId, safeSnap, tabs, effectiveKey,
                        items, emptyText, unreadTotal, previews, contactsGranted, accent, targetPage, flipWidget, now
                    )
                    mgr.updateAppWidget(
                        widgetId,
                        RemoteViews(
                            mapOf(
                                SizeF(110f, 110f) to sRv,
                                SizeF(180f, 110f) to sRv,
                                SizeF(180f, 200f) to mRv,
                                SizeF(180f, 310f) to lRv,
                            )
                        )
                    )
                } else {
                    val minH = mgr.getAppWidgetOptions(widgetId).getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 0)
                    val chosen = when {
                        minH in 1 until 152 -> sRv
                        minH in 152 until 200 -> buildSmsListRv(
                            ctx, R.layout.snipt_widget_sms, 1, widgetId, safeSnap, tabs, effectiveKey,
                            items, emptyText, unreadTotal, previews, contactsGranted, accent, targetPage, flipWidget, now
                        )
                        else -> mRv
                    }
                    mgr.updateAppWidget(widgetId, chosen)
                }
            }
            syncOtpExpiryAlarm(ctx, safeSnap, now, hasSmsWidgets = hasSmsWidgets)
        }
    }

    private fun applyHeader(
        ctx: Context,
        rv: RemoteViews,
        widgetId: Int,
        unreadTotal: Int,
        contactsGranted: Boolean,
        accent: Int?,
        withCompose: Boolean,
    ) {
        val unreadStr = if (unreadTotal > 99) "99+" else unreadTotal.toString()
        rv.setTextViewText(R.id.snipt_w_unread, unreadStr)
        rv.setViewVisibility(R.id.snipt_w_unread, if (unreadTotal > 0) View.VISIBLE else View.GONE)
        rv.setContentDescription(R.id.snipt_w_unread, ctx.getString(R.string.snipt_widget_unread_desc, unreadStr))
        if (Build.VERSION.SDK_INT >= 31 && accent != null) {
            rv.setColorStateList(R.id.snipt_w_glyph, "setImageTintList", ColorStateList.valueOf(accent))
            rv.setColorStateList(R.id.snipt_w_unread, "setBackgroundTintList", ColorStateList.valueOf(accent))
            rv.setTextColor(R.id.snipt_w_unread, onAccentColor(accent))
        }
        val openInbox = openApp(ctx, "inbox", widgetId * 100 + 1)
        if (openInbox != null) {
            rv.setOnClickPendingIntent(android.R.id.background, openInbox)
            rv.setOnClickPendingIntent(R.id.snipt_w_header, openInbox)
            rv.setOnClickPendingIntent(R.id.snipt_w_unread, openInbox)
        }
        if (withCompose) {
            openApp(ctx, "compose", widgetId * 100 + 2)?.let {
                rv.setOnClickPendingIntent(R.id.snipt_w_compose, it)
            }
        }
        if (contactsGranted) {
            rv.setViewVisibility(R.id.snipt_w_contacts_hint, View.GONE)
        } else {
            rv.setViewVisibility(R.id.snipt_w_contacts_hint, View.VISIBLE)
            openApp(ctx, "settings", widgetId * 100 + 3)?.let {
                rv.setOnClickPendingIntent(R.id.snipt_w_contacts_hint, it)
            }
        }
    }

    private fun buildSmsSmallRv(
        ctx: Context,
        widgetId: Int,
        items: JSONArray,
        emptyText: String,
        unreadTotal: Int,
        previews: Boolean,
        contactsGranted: Boolean,
        accent: Int?,
        now: Long,
    ): RemoteViews {
        val rv = RemoteViews(ctx.packageName, R.layout.snipt_widget_sms_s)
        applyHeader(ctx, rv, widgetId, unreadTotal, contactsGranted, accent, withCompose = false)
        val o = items.optJSONObject(0)
        if (o == null) {
            clearRow(
                rv, R.id.snipt_w_s_row, R.id.snipt_w_s_avatar, R.id.snipt_w_s_title,
                R.id.snipt_w_s_dot, R.id.snipt_w_s_time, R.id.snipt_w_s_body, R.id.snipt_w_s_copy
            )
            rv.setViewVisibility(R.id.snipt_w_empty, View.VISIBLE)
            rv.setTextViewText(R.id.snipt_w_empty, emptyText)
            openApp(ctx, "inbox", widgetId * 100 + 1)?.let { rv.setOnClickPendingIntent(R.id.snipt_w_empty, it) }
        } else {
            rv.setViewVisibility(R.id.snipt_w_empty, View.GONE)
            rv.setViewVisibility(R.id.snipt_w_s_row, View.VISIBLE)
            bindRow(
                ctx, rv, widgetId, o, previews, accent, now,
                R.id.snipt_w_s_row, R.id.snipt_w_s_avatar, R.id.snipt_w_s_title,
                R.id.snipt_w_s_dot, R.id.snipt_w_s_time, R.id.snipt_w_s_body, R.id.snipt_w_s_copy,
                widgetId * 100 + 90, widgetId * 100 + 91
            )
        }
        return rv
    }

    private fun buildSmsListRv(
        ctx: Context,
        layoutId: Int,
        maxRows: Int,
        widgetId: Int,
        snap: JSONObject?,
        tabs: List<TabEntry>,
        effectiveKey: String,
        items: JSONArray,
        emptyText: String,
        unreadTotal: Int,
        previews: Boolean,
        contactsGranted: Boolean,
        accent: Int?,
        targetPage: Int,
        flip: Boolean,
        now: Long,
    ): RemoteViews {
        val rv = RemoteViews(ctx.packageName, layoutId)
        applyHeader(ctx, rv, widgetId, unreadTotal, contactsGranted, accent, withCompose = true)

        if (tabs.isEmpty()) {
            rv.setViewVisibility(R.id.snipt_w_chips, View.GONE)
        } else {
            rv.setViewVisibility(R.id.snipt_w_chips, View.VISIBLE)
            for (i in CHIP_IDS.indices) {
                val chipId = CHIP_IDS[i]
                val tab = tabs.getOrNull(i)
                if (tab == null) {
                    rv.setViewVisibility(chipId, View.GONE)
                    continue
                }
                rv.setViewVisibility(chipId, View.VISIBLE)
                val selected = tab.key == effectiveKey
                val text = if (tab.unread > 0) ctx.getString(R.string.snipt_widget_chip_count, tab.label, tab.unread) else tab.label
                rv.setTextViewText(chipId, text)
                val desc = when {
                    tab.unread > 0 && selected -> ctx.getString(R.string.snipt_widget_chip_desc_unread_selected, tab.label, tab.unread)
                    tab.unread > 0 -> ctx.getString(R.string.snipt_widget_chip_desc_unread, tab.label, tab.unread)
                    selected -> ctx.getString(R.string.snipt_widget_chip_desc_selected, tab.label)
                    else -> ctx.getString(R.string.snipt_widget_chip_desc, tab.label)
                }
                rv.setContentDescription(chipId, desc)
                if (selected) {
                    rv.setInt(chipId, "setBackgroundResource", R.drawable.snipt_widget_chip_selected)
                    if (Build.VERSION.SDK_INT >= 31 && accent != null) {
                        rv.setColorStateList(chipId, "setBackgroundTintList", ColorStateList.valueOf(accent))
                        rv.setTextColor(chipId, onAccentColor(accent))
                    } else {
                        rv.setTextColor(chipId, 0xFFFFFFFF.toInt())
                    }
                } else {
                    rv.setInt(chipId, "setBackgroundResource", R.drawable.snipt_widget_chip_glass)
                    if (Build.VERSION.SDK_INT >= 31) {
                        rv.setColorStateList(chipId, "setBackgroundTintList", null)
                    }
                    rv.setTextColor(chipId, ctx.getColor(R.color.snipt_w_text))
                }
                rv.setOnClickPendingIntent(chipId, selectTabIntent(ctx, widgetId, i, tab.key))
            }
        }

        val layoutRows = if (layoutId == R.layout.snipt_widget_sms_l) 4 else 2
        populatePage(ctx, rv, widgetId, targetPage, layoutRows, maxRows, items, emptyText, previews, accent, now)
        if (!flip) {
            // Keep the hidden page clear of stale data when updating in place (e.g. Vault move or resize).
            clearPage(rv, 1 - targetPage, layoutRows)
        } else if (maxRows < layoutRows) {
            // Compact Android 10-11 flip: clear row 2 on the outgoing page too before setDisplayedChild animates.
            clearOverflowRows(rv, 1 - targetPage, maxRows, layoutRows)
        }
        rv.setDisplayedChild(R.id.snipt_w_flipper, targetPage)
        return rv
    }

    private fun clearRow(
        rv: RemoteViews,
        rowId: Int,
        avatarId: Int,
        titleId: Int,
        dotId: Int,
        timeId: Int,
        bodyId: Int,
        copyId: Int,
    ) {
        rv.setViewVisibility(rowId, View.GONE)
        rv.setTextViewText(avatarId, "")
        rv.setTextViewText(titleId, "")
        rv.setTextViewText(bodyId, "")
        rv.setTextViewText(timeId, "")
        rv.setViewVisibility(dotId, View.GONE)
        rv.setViewVisibility(copyId, View.GONE)
        rv.setContentDescription(rowId, "")
    }

    private fun clearPage(rv: RemoteViews, page: Int, layoutRows: Int) {
        val rows = if (page == 0) ROW_A else ROW_B
        val avatars = if (page == 0) AVATAR_A else AVATAR_B
        val titles = if (page == 0) TITLE_A else TITLE_B
        val dots = if (page == 0) DOT_A else DOT_B
        val times = if (page == 0) TIME_A else TIME_B
        val bodies = if (page == 0) BODY_A else BODY_B
        val copies = if (page == 0) COPY_A else COPY_B
        val emptyId = if (page == 0) R.id.snipt_w_a_empty else R.id.snipt_w_b_empty
        rv.setViewVisibility(emptyId, View.GONE)
        rv.setTextViewText(emptyId, "")
        for (i in 0 until layoutRows) {
            clearRow(rv, rows[i], avatars[i], titles[i], dots[i], times[i], bodies[i], copies[i])
        }
    }

    private fun clearOverflowRows(rv: RemoteViews, page: Int, fromRow: Int, layoutRows: Int) {
        val rows = if (page == 0) ROW_A else ROW_B
        val avatars = if (page == 0) AVATAR_A else AVATAR_B
        val titles = if (page == 0) TITLE_A else TITLE_B
        val dots = if (page == 0) DOT_A else DOT_B
        val times = if (page == 0) TIME_A else TIME_B
        val bodies = if (page == 0) BODY_A else BODY_B
        val copies = if (page == 0) COPY_A else COPY_B
        for (i in fromRow until layoutRows) {
            clearRow(rv, rows[i], avatars[i], titles[i], dots[i], times[i], bodies[i], copies[i])
        }
    }

    private fun populatePage(
        ctx: Context,
        rv: RemoteViews,
        widgetId: Int,
        page: Int,
        layoutRows: Int,
        maxRows: Int,
        items: JSONArray,
        emptyText: String,
        previews: Boolean,
        accent: Int?,
        now: Long,
    ) {
        val rows = if (page == 0) ROW_A else ROW_B
        val avatars = if (page == 0) AVATAR_A else AVATAR_B
        val titles = if (page == 0) TITLE_A else TITLE_B
        val dots = if (page == 0) DOT_A else DOT_B
        val times = if (page == 0) TIME_A else TIME_B
        val bodies = if (page == 0) BODY_A else BODY_B
        val copies = if (page == 0) COPY_A else COPY_B
        val emptyId = if (page == 0) R.id.snipt_w_a_empty else R.id.snipt_w_b_empty

        if (items.length() == 0) {
            rv.setViewVisibility(emptyId, View.VISIBLE)
            rv.setTextViewText(emptyId, emptyText)
            openApp(ctx, "inbox", widgetId * 100 + 1)?.let { rv.setOnClickPendingIntent(emptyId, it) }
            for (i in 0 until layoutRows) {
                clearRow(rv, rows[i], avatars[i], titles[i], dots[i], times[i], bodies[i], copies[i])
            }
            return
        }
        rv.setViewVisibility(emptyId, View.GONE)
        for (i in 0 until layoutRows) {
            val o = if (i < maxRows) items.optJSONObject(i) else null
            if (o == null) {
                clearRow(rv, rows[i], avatars[i], titles[i], dots[i], times[i], bodies[i], copies[i])
                continue
            }
            rv.setViewVisibility(rows[i], View.VISIBLE)
            bindRow(
                ctx, rv, widgetId, o, previews, accent, now,
                rows[i], avatars[i], titles[i], dots[i], times[i], bodies[i], copies[i],
                widgetId * 100 + page * 10 + i + 10,
                widgetId * 100 + page * 10 + i + 50
            )
        }
    }

    private fun bindRow(
        ctx: Context,
        rv: RemoteViews,
        widgetId: Int,
        o: JSONObject,
        previews: Boolean,
        accent: Int?,
        now: Long,
        rowId: Int,
        avatarId: Int,
        titleId: Int,
        dotId: Int,
        timeId: Int,
        bodyId: Int,
        copyId: Int,
        rowReq: Int,
        copyReq: Int,
    ) {
        val title = o.optString("title")
        val shownBody = if (previews) o.optString("body") else ctx.getString(R.string.snipt_widget_hidden)
        val ts = o.optLong("ts")
        val relTime = if (ts > 0L) {
            DateUtils.getRelativeTimeSpanString(ts, now, DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE).toString()
        } else ""
        val unread = o.optBoolean("unread", false)
        val otp = o.optBoolean("otp", false)
        val threadId = o.optLong("threadId", -1L)
        val msgId = o.optLong("msgId", -1L)
        val address = o.optString("address", "")

        val (avatarRes, initial) = avatarFor(title)
        rv.setInt(avatarId, "setBackgroundResource", avatarRes)
        rv.setTextViewText(avatarId, initial)
        rv.setTextViewText(titleId, title)
        rv.setTextViewText(bodyId, shownBody)
        rv.setTextViewText(timeId, relTime)
        rv.setViewVisibility(dotId, if (unread) View.VISIBLE else View.GONE)
        if (unread && Build.VERSION.SDK_INT >= 31 && accent != null) {
            rv.setColorStateList(dotId, "setImageTintList", ColorStateList.valueOf(accent))
        }

        val rowDesc = if (unread) {
            ctx.getString(R.string.snipt_widget_row_desc_unread, title, relTime, shownBody)
        } else {
            ctx.getString(R.string.snipt_widget_row_desc, title, relTime, shownBody)
        }
        rv.setContentDescription(rowId, rowDesc)
        openApp(ctx, "inbox", if (threadId > 0L) rowReq else widgetId * 100 + 1, threadId)?.let {
            rv.setOnClickPendingIntent(rowId, it)
        }

        val canCopy = otp && msgId > 0L && threadId > 0L && address.isNotEmpty()
        if (canCopy) {
            rv.setViewVisibility(copyId, View.VISIBLE)
            rv.setContentDescription(copyId, ctx.getString(R.string.snipt_widget_copy_desc, title))
            if (Build.VERSION.SDK_INT >= 31 && accent != null) {
                rv.setColorStateList(copyId, "setBackgroundTintList", ColorStateList.valueOf(accent))
                rv.setTextColor(copyId, onAccentColor(accent))
            }
            rv.setOnClickPendingIntent(copyId, copyOtpIntent(ctx, msgId, address, threadId, copyReq))
        } else {
            rv.setViewVisibility(copyId, View.GONE)
        }
    }

    // ---- Budget widget ----------------------------------------------------

    fun renderBudget(ctx: Context, mgr: AppWidgetManager, ids: IntArray, passedSnap: JSONObject? = null) {
        val snap = passedSnap ?: synchronized(this) { load(ctx) }
        val b = snap?.optJSONObject("budget")
        val accent = parseAccent(snap)
        for (widgetId in ids) {
            val mRv = buildBudgetRv(ctx, R.layout.snipt_widget_budget, 1, widgetId, snap, b, accent, compactLeft = false)
            if (Build.VERSION.SDK_INT >= 31) {
                val sRv = buildBudgetRv(ctx, R.layout.snipt_widget_budget_s, 0, widgetId, snap, b, accent, compactLeft = true)
                val lRv = buildBudgetRv(ctx, R.layout.snipt_widget_budget_l, 3, widgetId, snap, b, accent, compactLeft = false)
                mgr.updateAppWidget(
                    widgetId,
                    RemoteViews(mapOf(SizeF(110f, 110f) to sRv, SizeF(180f, 110f) to mRv, SizeF(180f, 200f) to lRv))
                )
            } else {
                mgr.updateAppWidget(widgetId, mRv)
            }
        }
    }

    private fun buildBudgetRv(
        ctx: Context,
        layoutId: Int,
        maxCats: Int,
        widgetId: Int,
        snap: JSONObject?,
        b: JSONObject?,
        accent: Int?,
        compactLeft: Boolean,
    ): RemoteViews {
        val rv = RemoteViews(ctx.packageName, layoutId)
        if (snap == null || b == null) {
            val label = ctx.getString(R.string.snipt_widget_budget)
            val msg = if (snap == null) ctx.getString(R.string.snipt_widget_open_app) else ctx.getString(R.string.snipt_widget_set_budget)
            rv.setTextViewText(R.id.snipt_b_label, label)
            rv.setTextViewText(R.id.snipt_b_pct, if (snap == null) "—" else "0%")
            rv.setProgressBar(R.id.snipt_b_ring, 1000, 0, false)
            rv.setContentDescription(R.id.snipt_b_ring, ctx.getString(R.string.snipt_widget_ring_desc, 0, label))
            if (!compactLeft) {
                rv.setTextViewText(R.id.snipt_b_amount, if (snap == null) "—" else msg)
                rv.setTextViewText(R.id.snipt_b_left, if (snap == null) msg else "")
            } else {
                rv.setTextViewText(R.id.snipt_b_left, msg)
            }
            for (i in 0 until maxCats) rv.setViewVisibility(CAT_ROWS[i], View.GONE)
        } else {
            val label = b.optString("label", ctx.getString(R.string.snipt_widget_budget))
            val spent = b.optDouble("spent", 0.0)
            val limit = b.optDouble("limit", 0.0)
            val daysLeft = maxOf(1, b.optInt("daysLeft", 1))
            val pct = if (limit > 0.0) (spent / limit * 100.0).coerceIn(0.0, 999.0) else 0.0
            val over = limit > 0.0 && spent > limit
            val left = maxOf(0.0, limit - spent)
            val daily = if (over) 0.0 else left / daysLeft

            rv.setTextViewText(R.id.snipt_b_label, label)
            rv.setTextViewText(R.id.snipt_b_pct, "${pct.roundToLong()}%")
            rv.setProgressBar(R.id.snipt_b_ring, 1000, (pct * 10.0).toInt().coerceIn(0, 1000), false)
            rv.setContentDescription(R.id.snipt_b_ring, ctx.getString(R.string.snipt_widget_ring_desc, pct.roundToLong().toInt(), label))
            tintProgress(ctx, rv, R.id.snipt_b_ring, pct, over, accent)

            val leftText = when {
                over -> ctx.getString(R.string.snipt_widget_over, inr(spent - limit))
                compactLeft -> ctx.getString(R.string.snipt_widget_left, inr(left))
                else -> ctx.getString(R.string.snipt_widget_left_days, inr(left), daysLeft, inr(daily))
            }
            if (!compactLeft) {
                rv.setTextViewText(R.id.snipt_b_amount, ctx.getString(R.string.snipt_widget_amount_of, inr(spent), inr(limit)))
            }
            rv.setTextViewText(R.id.snipt_b_left, leftText)
            rv.setTextColor(R.id.snipt_b_left, ctx.getColor(if (over) R.color.snipt_w_warn else R.color.snipt_w_text2))

            val cats = b.optJSONArray("categories") ?: JSONArray()
            for (i in 0 until maxCats) {
                val c = cats.optJSONObject(i)
                if (c == null) {
                    rv.setViewVisibility(CAT_ROWS[i], View.GONE)
                    continue
                }
                val cs = c.optDouble("spent", 0.0)
                val cl = c.optDouble("limit", 0.0)
                val cpct = if (cl > 0.0) (cs / cl * 100.0).coerceIn(0.0, 999.0) else 0.0
                val cOver = cl > 0.0 && cs > cl
                rv.setViewVisibility(CAT_ROWS[i], View.VISIBLE)
                rv.setTextViewText(CAT_NAMES[i], c.optString("name"))
                rv.setTextViewText(CAT_AMTS[i], "${inr(cs)} / ${inr(cl)}")
                rv.setProgressBar(CAT_BARS[i], 1000, (cpct * 10.0).toInt().coerceIn(0, 1000), false)
                tintProgress(ctx, rv, CAT_BARS[i], cpct, cOver, accent)
            }
        }
        openApp(ctx, "budget", widgetId * 100 + 4)?.let {
            rv.setOnClickPendingIntent(android.R.id.background, it)
        }
        return rv
    }

    private fun tintProgress(ctx: Context, rv: RemoteViews, id: Int, pct: Double, over: Boolean, accent: Int?) {
        if (Build.VERSION.SDK_INT < 31) return
        val color = when {
            over || pct >= 100.0 -> ctx.getColor(R.color.snipt_w_warn)
            pct >= 75.0 -> ctx.getColor(R.color.snipt_w_amber)
            else -> accent ?: ctx.getColor(R.color.snipt_w_accent)
        }
        rv.setColorStateList(id, "setProgressTintList", ColorStateList.valueOf(color))
    }
}

class SmsWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, mgr: AppWidgetManager, ids: IntArray) {
        SniptWidgets.renderSms(context, mgr, ids)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        newOptions: Bundle,
    ) {
        SniptWidgets.renderSms(context, appWidgetManager, intArrayOf(appWidgetId))
        super.onAppWidgetOptionsChanged(context, appWidgetManager, appWidgetId, newOptions)
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == SniptWidgets.ACTION_SELECT_TAB) {
            val tab = intent.getStringExtra(SniptWidgets.EXTRA_SELECT_TAB)
            val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
            if (tab != null) SniptWidgets.selectTab(context, id, tab)
            return
        }
        if (intent.action == SniptWidgets.ACTION_OTP_EXPIRED) {
            val mgr = AppWidgetManager.getInstance(context)
            val ids = mgr.getAppWidgetIds(ComponentName(context, SmsWidgetProvider::class.java))
            if (ids.isNotEmpty()) SniptWidgets.renderSms(context, mgr, ids)
            else SniptWidgets.cancelOtpExpiryAlarm(context)
            return
        }
        super.onReceive(context, intent)
    }

    override fun onDeleted(context: Context, appWidgetIds: IntArray) {
        SniptWidgets.removeWidgetPrefs(context, appWidgetIds)
        val mgr = AppWidgetManager.getInstance(context)
        if (mgr.getAppWidgetIds(ComponentName(context, SmsWidgetProvider::class.java)).isEmpty()) {
            SniptWidgets.cancelOtpExpiryAlarm(context)
        }
        super.onDeleted(context, appWidgetIds)
    }

    override fun onDisabled(context: Context) {
        SniptWidgets.cancelOtpExpiryAlarm(context)
        super.onDisabled(context)
    }
}

class BudgetWidgetProvider : AppWidgetProvider() {
    override fun onUpdate(context: Context, mgr: AppWidgetManager, ids: IntArray) {
        SniptWidgets.renderBudget(context, mgr, ids)
    }
}
