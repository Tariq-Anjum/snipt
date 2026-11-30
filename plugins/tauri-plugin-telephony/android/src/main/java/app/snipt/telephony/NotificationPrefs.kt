package app.snipt.telephony

import android.content.Context
import org.json.JSONObject

object NotificationPrefs {
    private const val PREFS = "snipt_native_notifications"
    const val MESSAGING = "messaging.notifications"
    const val COMPANION = "messaging.rcs.companion"
    const val FINANCE = "finance.notifications"
    const val BUDGET = "budget.notifications"
    const val PAYMENT = "reminders.payment"
    const val DELIVERY_REPORTS = "messaging.sms.deliveryReports"
    const val MMS_AUTO_DOWNLOAD = "messaging.mms.autoDownload"
    const val MMS_MAX_SIZE = "messaging.mms.maxSizeKb"
    const val GROUP_MMS = "messaging.groupMms"
    private const val ROLE = "defaultSmsRole"
    private val keys = setOf(MESSAGING, COMPANION, FINANCE, BUDGET, PAYMENT, DELIVERY_REPORTS, MMS_AUTO_DOWNLOAD, GROUP_MMS)

    @Synchronized
    fun updateRole(ctx: Context, held: Boolean): Boolean {
        val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        if (prefs.contains(ROLE) && prefs.getBoolean(ROLE, false) == held) return false
        prefs.edit().putBoolean(ROLE, held).remove(MESSAGING).apply()
        return true
    }

    @Synchronized
    fun set(ctx: Context, settings: JSONObject) {
        val held = ProviderSync.roleHeld(ctx)
        updateRole(ctx, held)
        val edit = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
        for (key in keys) {
            val value = settings.opt(key)
            if (value is Boolean) edit.putBoolean(key, value)
        }
        val size = settings.opt(MMS_MAX_SIZE)
        if (size is Number && size.toInt() in 1..10_240) edit.putInt(MMS_MAX_SIZE, size.toInt())
        edit.apply()
    }

    @Synchronized
    fun enabled(ctx: Context, key: String): Boolean {
        val held = ProviderSync.roleHeld(ctx)
        updateRole(ctx, held)
        val default = when (key) {
            MESSAGING -> held
            else -> true // delivery reports and group MMS keep their pre-setting behaviour
        }
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(key, default)
    }

    fun mmsLimitBytes(ctx: Context): Int =
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getInt(MMS_MAX_SIZE, 8_192) * 1024
}
