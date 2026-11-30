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
    private const val ROLE = "defaultSmsRole"
    private val keys = setOf(MESSAGING, COMPANION, FINANCE, BUDGET, PAYMENT)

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
            if (value is Boolean && (key != MESSAGING || held)) edit.putBoolean(key, value)
        }
        edit.apply()
    }

    @Synchronized
    fun enabled(ctx: Context, key: String): Boolean {
        val held = ProviderSync.roleHeld(ctx)
        if (key == MESSAGING && !held) return false
        updateRole(ctx, held)
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(key, true)
    }
}
