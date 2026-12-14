package app.snipt.telephony

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.app.role.RoleManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.core.app.NotificationManagerCompat
import android.os.Build
import android.os.PowerManager
import android.view.MotionEvent
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject

@InvokeArg
class SendArgs {
    var id: Long = -1
    var address: String = ""
    var body: String = ""
    var simSlot: Int = 0
}

@InvokeArg
class CopyArgs {
    var text: String = ""
    var clearAfterMs: Long? = null
}

@InvokeArg
class SecureArgs {
    var scope: String = "vault"
    var on: Boolean = false
}

@InvokeArg
class ToggleArgs {
    var on: Boolean = false
}

@InvokeArg
class SystemBarsArgs {
    var light: Boolean = false
}

@InvokeArg
class WidgetArgs {
    var snapshot: String = ""
    var epoch: Long? = null
}

@InvokeArg
class WidgetContactsArgs {
    var contacts: Map<String, String> = emptyMap()
}

@InvokeArg
class BackArgs {
    var enabled: Boolean = false
}

@InvokeArg
class ReadNotificationArgs {
    var threadId: Long = 0
    var smsId: Long = 0
}

@InvokeArg
class SmsConversationArgs {
    var address: String = ""
}

@InvokeArg
class ThreadIdsArgs {
    var threadIds: LongArray = LongArray(0)
}

@InvokeArg
class SyncWidgetVaultArgs {
    var threadIds: LongArray = LongArray(0)
    var replace: Boolean = false
}

@InvokeArg
class VaultResetArgs {
    var pin: String = ""
}

@InvokeArg
class ProviderIdsArgs {
    var providerIds: LongArray = LongArray(0)
    /** Ids are content://mms rows (S15). */
    var mms: Boolean = false
}

@InvokeArg
class SafSaveArgs {
    var name: String = "snipt-backup.mysms.enc"
    var content: String = ""
}

@InvokeArg
class PermissionArgs {
    var set: Array<String> = emptyArray()
}

@InvokeArg
class CompanionReplyArgs {
    var conversationKey: String = ""
    var address: String = ""
    var body: String = ""
}

@InvokeArg
class AppNotificationArgs {
    var packageName: String = ""
}

@InvokeArg
class OpenUrlArgs {
    var url: String = ""
}

@InvokeArg
class NotificationSettingsArgs {
    var settings: Map<String, Boolean> = emptyMap()
}

@InvokeArg
class MessagingPrefsArgs {
    var settings: Map<String, Any> = emptyMap()
}

@InvokeArg
class BiometricArgs {
    var reason: String = ""
    var configure: Boolean = false
    var attemptId: Long? = null
}

@InvokeArg
class VaultPinArgs {
    var pin: String = ""
    var configure: Boolean = false
    var attemptId: Long? = null
}

@InvokeArg
class VaultRestoreAbortArgs {
    var attemptId: Long? = null
}

/**
 * Activity-bound part of the telephony shell (commands from Rust). The
 * background paths (receivers, notification actions) do not depend on this
 * class or the WebView.
 */
@TauriPlugin(permissions = [
    Permission(alias = "sms", strings = [Manifest.permission.READ_SMS, Manifest.permission.RECEIVE_SMS, Manifest.permission.SEND_SMS]),
    Permission(alias = "contacts", strings = [Manifest.permission.READ_CONTACTS]),
    Permission(alias = "phone", strings = [Manifest.permission.READ_PHONE_STATE, Manifest.permission.READ_PHONE_NUMBERS]),
    Permission(alias = "notifications", strings = [Manifest.permission.POST_NOTIFICATIONS])
])
class TelephonyPlugin(private val activity: Activity) : Plugin(activity) {
    data class Compose(val address: String, val body: String)

    companion object {
        @Volatile var pendingCompose: Compose? = null
        /** Tab requested by a widget tap ("inbox" / "finance" / "compose" / "settings"). */
        @Volatile var pendingTab: String? = null
        /** Thread requested by a widget row tap. */
        @Volatile var pendingThreadId: Long? = null
        /** Largest backup the shell hands to Rust (a phone-sized limit; the core accepts up to 256 MiB). */
        const val MAX_BACKUP_BYTES = 64 * 1024 * 1024
    }

    private val vault = MessageVault(activity)
    private var lastRole: Boolean? = null
    private var secureVault = false
    private var secureGlobal = false
    private var backCallback: OnBackPressedCallback? = null
    private var boost: DisplayBoost? = null
    private var webView: WebView? = null
    private var insetsJs: String? = null

    @SuppressLint("ClickableViewAccessibility")
    override fun load(webView: WebView) {
        this.webView = webView
        val ctx = activity.applicationContext
        // Pinch must never zoom the whole page; the web layer scales message
        // text itself (viewport also sets user-scalable=no).
        webView.settings.setSupportZoom(false)
        webView.settings.builtInZoomControls = false
        webView.settings.displayZoomControls = false
        // Keystore DEK into the shared core before the UI lists vault items;
        // then provider sync. The first onResume of a cold start runs before
        // the plugin is loaded, and the role may have been granted outside
        // the app (Settings / adb), so import or reconcile here too.
        refreshRole()
        syncInbox()

        // Predictive back: disabled unless the web layer has something to close.
        (activity as? ComponentActivity)?.let { a ->
            val cb = object : OnBackPressedCallback(false) {
                override fun handleOnBackPressed() {
                    if (NativeCore.ensure(ctx)) NativeCore.emit("back")
                }
            }
            a.onBackPressedDispatcher.addCallback(a, cb)
            backCallback = cb
        }

        // Edge-to-edge insets -> CSS vars (--inset-*, CSS px).
        ViewCompat.setOnApplyWindowInsetsListener(webView) { v, insets ->
            val i = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val d = v.resources.displayMetrics.density
            // Edge-to-edge (targetSdk 35+) stops adjustResize from shrinking the window, so the
            // keyboard would cover the composer: shrink the WebView by the IME height ourselves.
            // The keyboard covers the navigation bar, so the bottom inset is 0 while it is open.
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
            (v.layoutParams as? android.view.ViewGroup.MarginLayoutParams)?.let { lp ->
                if (lp.bottomMargin != ime) {
                    lp.bottomMargin = ime
                    v.layoutParams = lp
                }
            }
            val bottom = if (ime > 0) 0 else i.bottom
            insetsJs = "(function(s){s.setProperty('--inset-top','${i.top / d}px');" +
                "s.setProperty('--inset-bottom','${bottom / d}px');" +
                "document.documentElement.classList.toggle('kb-open',${ime > 0});" +
                "s.setProperty('--inset-left','${i.left / d}px');" +
                "s.setProperty('--inset-right','${i.right / d}px');})(document.documentElement.style)"
            pushInsets()
            insets
        }
        ViewCompat.requestApplyInsets(webView)
        // Cold start from a widget tap: the UI pulls the tab on its first takeCompose.
        takeWidgetTab(activity.intent)
        // The page may load after the first insets pass: re-push a few times.
        for (ms in longArrayOf(800, 2_000, 5_000)) webView.postDelayed({ pushInsets() }, ms)

        val b = DisplayBoost(activity, webView)
        boost = b
        webView.setOnTouchListener { _, ev ->
            if (ev.actionMasked == MotionEvent.ACTION_DOWN || ev.actionMasked == MotionEvent.ACTION_MOVE) b.poke()
            false
        }
    }

    private fun pushInsets() {
        val js = insetsJs ?: return
        webView?.post { webView?.evaluateJavascript(js, null) }
    }

    override fun onResume(activity: AppCompatActivity) {
        pushInsets()
        vault.resume()
        refreshRole()
        syncInbox()
    }

    override fun onPause(activity: AppCompatActivity) {
        vault.pause()
    }

    private fun syncInbox() {
        val ctx = activity.applicationContext
        val held = roleHeld()
        Thread {
            if (!NativeCore.ensure(ctx)) return@Thread
            if (held || granted(Manifest.permission.READ_SMS)) {
                if (!ProviderSync.isImported(ctx)) ProviderSync.importInbox(ctx) else ProviderSync.reconcile(ctx)
            }
            if (held) MmsDownloader.maintenance(ctx)
        }.start()
    }

    private fun refreshRole() {
        val held = roleHeld()
        val ctx = activity.applicationContext
        NotificationPrefs.updateRole(ctx, held)
        if (lastRole == held) return
        if (NativeCore.ensure(ctx)) {
            lastRole = held
            NativeCore.defaultRoleChanged(held)
        }
    }

    private fun roleHeld(): Boolean = ProviderSync.roleHeld(activity)

    private fun granted(p: String) =
        activity.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    private fun hasTelephony() =
        activity.packageManager.hasSystemFeature(PackageManager.FEATURE_TELEPHONY_MESSAGING) ||
            activity.packageManager.hasSystemFeature(PackageManager.FEATURE_TELEPHONY)

    @Command
    fun status(invoke: Invoke) = invoke.resolve(statusSnapshot())

    private fun statusSnapshot(): JSObject {
        val held = roleHeld()
        val subs = Subs.active(activity)
        val arr = JSArray()
        for (s in subs) {
            arr.put(JSObject().apply {
                put("subId", s.subId)
                put("slot", s.slot)
                put("carrier", s.carrier)
            })
        }
        return JSObject().apply {
            put("defaultSmsRole", held)
            put("canSend", hasTelephony() && granted(Manifest.permission.SEND_SMS))
            put("simSlots", subs.size.coerceIn(0, 2))
            put("subscriptions", arr)
            // S15: MMS receive works while Snipt is the default SMS app
            // (download needs RECEIVE_MMS; the ack needs SEND_SMS).
            put("mms", held && granted(Manifest.permission.RECEIVE_MMS) && hasTelephony())
            put("notifications", Notifier.canPost(activity))
            put("notificationsGranted", Notifier.canPost(activity))
            put("contactsGranted", granted(Manifest.permission.READ_CONTACTS))
            put("phoneGranted", granted(Manifest.permission.READ_PHONE_STATE) &&
                granted(Manifest.permission.READ_PHONE_NUMBERS))
            put("smsGranted", granted(Manifest.permission.READ_SMS) &&
                granted(Manifest.permission.RECEIVE_SMS) && granted(Manifest.permission.SEND_SMS))
            put("notificationListenerEnabled", activity.packageName in
                NotificationManagerCompat.getEnabledListenerPackages(activity))
        }
    }

    @Command
    override fun requestPermissions(invoke: Invoke) {
        val aliases = invoke.parseArgs(PermissionArgs::class.java).set
        if (aliases.any { it !in setOf("sms", "contacts", "phone", "notifications") }) {
            invoke.reject("Unknown permission group")
            return
        }
        val supported = aliases.distinct().filter { it != "notifications" || Build.VERSION.SDK_INT >= 33 }
        if (supported.isEmpty()) {
            status(invoke)
            return
        }
        activity.runOnUiThread { requestPermissionForAliases(supported.toTypedArray(), invoke, "permissionsResult") }
    }

    @PermissionCallback
    private fun permissionsResult(invoke: Invoke) {
        if ("sms" in invoke.parseArgs(PermissionArgs::class.java).set && granted(Manifest.permission.READ_SMS)) {
            syncInbox()
        }
        status(invoke)
    }

    @Command
    fun listContacts(invoke: Invoke) {
        if (!granted(Manifest.permission.READ_CONTACTS)) {
            invoke.reject("Contacts access not granted")
            return
        }
        Thread {
            try {
                invoke.resolve(JSObject().put("contacts", PhoneContacts.list(activity)))
            } catch (_: Exception) {
                invoke.reject("Could not read contacts")
            }
        }.start()
    }

    @Command
    fun companionReply(invoke: Invoke) {
        val a = invoke.parseArgs(CompanionReplyArgs::class.java)
        val r = SniptNotificationListenerService.reply(activity, a.conversationKey, a.address, a.body)
        invoke.resolve(JSObject(r.toString()))
    }

    @Command
    fun openNotificationListenerSettings(invoke: Invoke) =
        openSettings(invoke, Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))

    @Command
    fun openDefaultSmsAppSettings(invoke: Invoke) =
        openSettings(invoke, Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS))

    @Command
    fun openSmsConversation(invoke: Invoke) {
        val address = invoke.parseArgs(SmsConversationArgs::class.java).address
        if (address.length > 128 || address.any(Char::isISOControl)) {
            invoke.reject("No SMS address is available for this conversation")
            return
        }
        val target = android.provider.Telephony.Sms.getDefaultSmsPackage(activity)
        if (target == null) {
            invoke.reject("Choose a default SMS app first")
            return
        }
        val intent = if (address.isBlank() || address.startsWith("companion:")) {
            activity.packageManager.getLaunchIntentForPackage(target)
        } else {
            Intent(Intent.ACTION_SENDTO, Uri.fromParts("smsto", address, null)).setPackage(target)
        }
        if (intent != null) openSettings(invoke, intent)
        else invoke.reject("The default SMS app could not be opened")
    }

    @Command
    fun openAppNotificationSettings(invoke: Invoke) {
        val pkg = invoke.parseArgs(AppNotificationArgs::class.java).packageName
        openSettings(invoke, Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, pkg))
    }

    /** Looks at Snipt's newest GitHub release; "version" is set only when it is newer than this app. */
    @Command
    fun checkUpdate(invoke: Invoke) {
        val ctx = activity.applicationContext
        Thread {
            try {
                val found = AppUpdate.check(ctx)
                invoke.resolve(JSObject().apply {
                    put("current", AppUpdate.version(ctx))
                    if (found != null) {
                        put("version", found.version)
                        put("notes", found.notes)
                        put("size", found.size)
                    }
                })
            } catch (e: UpdateError) {
                invoke.reject(e.message)
            } catch (_: Exception) {
                invoke.reject("GitHub could not be reached. Check the internet connection.")
            }
        }.start()
    }

    /** Downloads and checks the offered version, then Android asks the user to confirm. */
    @Command
    fun installUpdate(invoke: Invoke) {
        val ctx = activity.applicationContext
        if (!ctx.packageManager.canRequestPackageInstalls()) {
            // Android asks once per app: "Allow from this source". The user comes back and taps Install again.
            openSettings(invoke, Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + ctx.packageName)), false)
            return
        }
        Thread {
            try {
                AppUpdate.install(ctx)
                invoke.resolve(JSObject().put("ok", true))
            } catch (e: UpdateError) {
                invoke.reject(e.message)
            } catch (_: Exception) {
                invoke.reject("The update could not be downloaded. Check the internet connection and try again.")
            }
        }.start()
    }

    /** Opens a plain https link in the phone's browser; the UI decides which sites are trusted. */
    @Command
    fun openUrl(invoke: Invoke) {
        val uri = Uri.parse(invoke.parseArgs(OpenUrlArgs::class.java).url)
        if (uri.scheme != "https" || uri.host.isNullOrEmpty() || uri.userInfo != null) {
            invoke.reject("Only plain https links can be opened")
            return
        }
        openSettings(invoke, Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE))
    }

    private fun openSettings(invoke: Invoke, intent: Intent, ok: Boolean = true) {
        activity.runOnUiThread {
            try {
                activity.startActivity(intent)
                invoke.resolve(JSObject().put("ok", ok))
            } catch (_: Exception) {
                invoke.reject("Android settings are unavailable")
            }
        }
    }

    @Command
    fun setNotificationSettings(invoke: Invoke) {
        val args = invoke.parseArgs(NotificationSettingsArgs::class.java)
        NotificationPrefs.set(activity, JSONObject(args.settings))
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun setMessagingPrefs(invoke: Invoke) {
        val args = invoke.parseArgs(MessagingPrefsArgs::class.java)
        val ctx = activity.applicationContext
        val autoDownload = NotificationPrefs.enabled(ctx, NotificationPrefs.MMS_AUTO_DOWNLOAD)
        NotificationPrefs.set(ctx, JSONObject(args.settings))
        if (!autoDownload && NotificationPrefs.enabled(ctx, NotificationPrefs.MMS_AUTO_DOWNLOAD) && ProviderSync.roleHeld(ctx)) {
            Thread { MmsDownloader.maintenance(ctx) }.start()
        }
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun biometricUnlock(invoke: Invoke) {
        val args = invoke.parseArgs(BiometricArgs::class.java)
        activity.runOnUiThread { vault.biometric(args.reason, args.configure, args.attemptId) { invoke.resolve(it) } }
    }

    @Command
    fun vaultKey(invoke: Invoke) = invoke.resolve(vault.status())

    @Command
    fun vaultPin(invoke: Invoke) {
        val args = invoke.parseArgs(VaultPinArgs::class.java)
        val pin = args.pin.toCharArray()
        args.pin = ""
        Thread {
            try {
                invoke.resolve(vault.pin(pin, args.configure, args.attemptId))
            } finally {
                pin.fill('\u0000')
            }
        }.start()
    }

    @Command
    fun vaultLock(invoke: Invoke) {
        Thread {
            vault.lock(waitForCore = true)
            invoke.resolve(JSObject().put("ok", true))
        }.start()
    }

    @Command
    fun vaultRestoreBegin(invoke: Invoke) =
        invoke.resolve(JSObject().put("attemptId", vault.beginRestoreAttempt()))

    @Command
    fun vaultRestoreAbort(invoke: Invoke) {
        val args = invoke.parseArgs(VaultRestoreAbortArgs::class.java)
        Thread {
            vault.abortRestoreAttempt(args.attemptId)
            invoke.resolve(JSObject().put("ok", true))
        }.start()
    }

    @Command
    fun vaultReset(invoke: Invoke) {
        val args = invoke.parseArgs(VaultResetArgs::class.java)
        val pin = args.pin.toCharArray()
        args.pin = ""
        // On a phone with no screen lock the vault credential is the only proof; ask before the dialog.
        vault.resetBlocked(pin)?.let {
            pin.fill('\u0000')
            invoke.resolve(it)
            return
        }
        activity.runOnUiThread {
            android.app.AlertDialog.Builder(activity)
                .setTitle(R.string.snipt_vault_reset)
                .setMessage(R.string.snipt_vault_reset_warning)
                .setPositiveButton(R.string.snipt_vault_reset) { _, _ ->
                    // The screen lock is asked for next (MessageVault.reset), on the UI thread.
                    activity.runOnUiThread { vault.reset(pin) { invoke.resolve(it) } }
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> pin.fill('\u0000'); invoke.resolve(JSObject().put("ok", false)) }
                .setOnCancelListener { pin.fill('\u0000'); invoke.resolve(JSObject().put("ok", false)) }
                .show()
        }
    }

    @Command
    fun requestDefaultSmsRole(invoke: Invoke) {
        val rm = activity.getSystemService(RoleManager::class.java)
        if (rm == null || !rm.isRoleAvailable(RoleManager.ROLE_SMS)) {
            invoke.reject("SMS role is not available on this device")
            return
        }
        if (rm.isRoleHeld(RoleManager.ROLE_SMS)) {
            refreshRole()
            afterRole()
            invoke.resolve(JSObject().put("held", true))
            return
        }
        startActivityForResult(invoke, rm.createRequestRoleIntent(RoleManager.ROLE_SMS), "roleResult")
    }

    @ActivityCallback
    private fun roleResult(invoke: Invoke, result: ActivityResult) {
        val held = roleHeld()
        refreshRole()
        if (held) afterRole()
        invoke.resolve(JSObject().put("held", held))
    }

    /** Runtime prompts the role does not cover, then the first-run import. */
    private fun afterRole() {
        val want = mutableListOf<String>()
        if (Build.VERSION.SDK_INT >= 33 && !granted(Manifest.permission.POST_NOTIFICATIONS)) {
            want.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        if (!granted(Manifest.permission.READ_PHONE_STATE)) want.add(Manifest.permission.READ_PHONE_STATE)
        if (want.isNotEmpty()) activity.runOnUiThread { activity.requestPermissions(want.toTypedArray(), 7301) }
        val ctx = activity.applicationContext
        if (!ProviderSync.isImported(ctx)) Thread { ProviderSync.importInbox(ctx) }.start()
    }

    @Command
    fun importInbox(invoke: Invoke) {
        if (!roleHeld() && !granted(Manifest.permission.READ_SMS)) {
            invoke.reject("SMS access not granted")
            return
        }
        val ctx = activity.applicationContext
        Thread {
            val r = ProviderSync.importInbox(ctx)
            if (r == null) invoke.reject("SMS provider not readable")
            else invoke.resolve(JSObject().put("imported", r.first).put("skipped", r.second))
        }.start()
    }

    @Command
    fun send(invoke: Invoke) {
        val a = invoke.parseArgs(SendArgs::class.java)
        if (a.id < 0 || a.address.isBlank()) {
            invoke.reject("invalid send request")
            return
        }
        if (!granted(Manifest.permission.SEND_SMS)) {
            invoke.reject("SEND_SMS not granted")
            return
        }
        val ctx = activity.applicationContext
        Thread {
            if (SmsSender.send(ctx, a.id, a.address, a.body, a.simSlot)) invoke.resolve(JSObject().put("ok", true))
            else invoke.reject("send failed")
        }.start()
    }

    private fun results(r: List<Pair<Long, Boolean>>): JSObject {
        val arr = JSArray()
        for ((id, ok) in r) arr.put(JSObject().put("providerId", id).put("ok", ok))
        return JSObject().put("results", arr)
    }

    @Command
    fun cancelReadNotification(invoke: Invoke) {
        val a = invoke.parseArgs(ReadNotificationArgs::class.java)
        val ctx = activity.applicationContext
        Thread {
            Notifier.cancelMessages(ctx, a.threadId, setOf(a.smsId))
            invoke.resolve(JSObject().put("ok", true))
        }.start()
    }

    /** The core moved these conversations into the vault. Clear both preview surfaces independently. */
    @Command
    fun cancelNotifications(invoke: Invoke) {
        val a = invoke.parseArgs(ThreadIdsArgs::class.java)
        val ctx = activity.applicationContext
        Thread {
            val notifications = try {
                Notifier.cancelThreads(ctx, a.threadIds.toList())
            } catch (_: RuntimeException) {
                false
            }
            val widgets = try {
                val vaulted = SniptWidgets.markVaulted(ctx, a.threadIds.toList(), true)
                SniptWidgets.clearPreviews(ctx) && vaulted
            } catch (_: RuntimeException) {
                false
            }
            invoke.resolve(JSObject().put("notificationsCleared", notifications).put("widgetsCleared", widgets))
        }.start()
    }

    /** Syncs widget vault membership (replace on cold start, union on restore) and clears previews. */
    @Command
    fun syncWidgetVault(invoke: Invoke) {
        val a = invoke.parseArgs(SyncWidgetVaultArgs::class.java)
        val ctx = activity.applicationContext
        Thread {
            val ids = a.threadIds.toList()
            val notifications = if (ids.isEmpty()) {
                true
            } else {
                try {
                    Notifier.cancelThreads(ctx, ids)
                } catch (_: RuntimeException) {
                    false
                }
            }
            val widgets = try {
                SniptWidgets.syncVaulted(ctx, ids, a.replace)
            } catch (_: RuntimeException) {
                false
            }
            invoke.resolve(JSObject().put("notificationsCleared", notifications).put("widgetsCleared", widgets))
        }.start()
    }

    @Command
    fun unvaultThreads(invoke: Invoke) {
        val a = invoke.parseArgs(ThreadIdsArgs::class.java)
        val ctx = activity.applicationContext
        val ok = SniptWidgets.markVaulted(ctx, a.threadIds.toList(), false)
        invoke.resolve(JSObject().put("ok", ok))
    }

    /** Per-row results (`ok` = verified read / gone); failures are kept by Rust. */
    @Command
    fun providerMarkRead(invoke: Invoke) {
        val a = invoke.parseArgs(ProviderIdsArgs::class.java)
        val ctx = activity.applicationContext
        Thread { invoke.resolve(results(ProviderSync.markRead(ctx, a.providerIds.toList(), a.mms, localWhenNotDefault = true))) }.start()
    }

    @Command
    fun providerDelete(invoke: Invoke) {
        val a = invoke.parseArgs(ProviderIdsArgs::class.java)
        val ctx = activity.applicationContext
        Thread { invoke.resolve(results(ProviderSync.delete(ctx, a.providerIds.toList(), a.mms, localWhenNotDefault = true))) }.start()
    }

    /** Resolves only after the clip is set (the ownership-checked wipe is armed). */
    @Command
    fun copySensitive(invoke: Invoke) {
        val a = invoke.parseArgs(CopyArgs::class.java)
        SecureClipboard.copy(activity, a.text, a.clearAfterMs ?: SecureClipboard.DEFAULT_CLEAR_MS) { ok ->
            if (ok) invoke.resolve(JSObject().put("ok", true)) else invoke.reject("copy failed")
        }
    }

    /**
     * FLAG_SECURE for `vault` (sensitive screen showing) or `global` (user
     * preference). Resolves after the flag change ran on the UI thread, with
     * `ok` = the window's actual FLAG_SECURE state read back, so the web UI
     * enables reveal controls only on a confirmed secure window.
     */
    @Command
    fun setSecure(invoke: Invoke) {
        val a = invoke.parseArgs(SecureArgs::class.java)
        activity.runOnUiThread {
            if (a.scope == "global") secureGlobal = a.on else secureVault = a.on
            val on = secureGlobal || secureVault
            try {
                if (on) activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
                val actual = (activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0
                invoke.resolve(JSObject().put("ok", actual))
            } catch (e: Exception) {
                invoke.reject("could not change the secure flag")
            }
        }
    }

    @Command
    fun displayBoost(invoke: Invoke) {
        val a = invoke.parseArgs(ToggleArgs::class.java)
        activity.runOnUiThread { boost?.set(a.on) }
        invoke.resolve(JSObject().put("ok", true))
    }

    /** Status/navigation bar icon contrast follows the web theme. */
    @Command
    fun setSystemBars(invoke: Invoke) {
        val a = invoke.parseArgs(SystemBarsArgs::class.java)
        activity.runOnUiThread {
            val w = activity.window
            val c = WindowCompat.getInsetsController(w, w.decorView)
            c.isAppearanceLightStatusBars = a.light
            c.isAppearanceLightNavigationBars = a.light
            invoke.resolve(JSObject().put("ok", true))
        }
    }

    /** Stores the widget snapshot and refreshes every placed Snipt widget. */
    @Command
    fun updateWidgets(invoke: Invoke) {
        val a = invoke.parseArgs(WidgetArgs::class.java)
        val ok = SniptWidgets.store(activity.applicationContext, a.snapshot, a.epoch)
        invoke.resolve(JSObject().put("ok", ok))
    }

    @Command
    fun widgetEpoch(invoke: Invoke) {
        invoke.resolve(JSObject().put("epoch", SniptWidgets.epoch(activity.applicationContext)))
    }

    @Command
    fun syncWidgetContacts(invoke: Invoke) {
        val a = invoke.parseArgs(WidgetContactsArgs::class.java)
        val ok = SniptWidgets.storeSavedContacts(activity.applicationContext, a.contacts)
        invoke.resolve(JSObject().put("ok", ok))
    }

    @Command
    fun setBackHandler(invoke: Invoke) {
        val a = invoke.parseArgs(BackArgs::class.java)
        activity.runOnUiThread { backCallback?.isEnabled = a.enabled }
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun powerState(invoke: Invoke) {
        val pm = activity.getSystemService(PowerManager::class.java)
        invoke.resolve(JSObject().apply {
            put("powerSave", pm?.isPowerSaveMode == true)
            put("thermal", pm?.currentThermalStatus ?: 0)
        })
    }

    @Command
    fun takeCompose(invoke: Invoke) {
        val c = pendingCompose
        pendingCompose = null
        val tab = pendingTab ?: ""
        pendingTab = null
        val threadId = pendingThreadId
        pendingThreadId = null
        val out = JSObject().put("tab", tab)
        if (threadId != null && threadId > 0L) out.put("threadId", threadId)
        if (c == null) out.put("present", false)
        else out.put("present", true).put("address", c.address).put("body", c.body)
        invoke.resolve(out)
    }

    /** Widget taps reuse the compose hand-off: stash the tab/thread, ping the UI. */
    override fun onNewIntent(intent: Intent) {
        if (takeWidgetTab(intent)) {
            val ctx = activity.applicationContext
            if (NativeCore.ensure(ctx)) NativeCore.emit("compose")
        }
    }

    private fun takeWidgetTab(intent: Intent?): Boolean {
        val tab = intent?.getStringExtra(SniptWidgets.EXTRA_TAB) ?: return false
        val token = intent.getStringExtra(SniptWidgets.EXTRA_TOKEN)
        val tid = intent.getLongExtra(SniptWidgets.EXTRA_THREAD, -1L)
        intent.removeExtra(SniptWidgets.EXTRA_TAB)
        intent.removeExtra(SniptWidgets.EXTRA_THREAD)
        intent.removeExtra(SniptWidgets.EXTRA_TOKEN)
        if (!SniptWidgets.isValidLaunchToken(activity.applicationContext, token)) return false
        if (tab != "inbox" && tab != "finance" && tab != "budget" && tab != "compose" && tab != "settings") return false
        pendingTab = tab
        pendingThreadId = if (tab == "inbox" && tid > 0L) tid else null
        return true
    }

    // ---- Storage Access Framework (encrypted backup) -------------------
    // The payload is an already-encrypted envelope. It is streamed through
    // ContentResolver and never logged; errors carry no URI, name or content.

    @Command
    fun safSave(invoke: Invoke) {
        val a = invoke.parseArgs(SafSaveArgs::class.java)
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, a.name)
        }
        startActivityForResult(invoke, intent, "safSaveResult")
    }

    @ActivityCallback
    private fun safSaveResult(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) {
            invoke.resolve(JSObject().put("cancelled", true))
            return
        }
        val a = invoke.parseArgs(SafSaveArgs::class.java)
        val resolver = activity.contentResolver
        Thread {
            try {
                // "wt" truncates when the user picked an existing document.
                val os = resolver.openOutputStream(uri, "wt") ?: throw java.io.IOException()
                os.bufferedWriter(Charsets.UTF_8).use { it.write(a.content) }
                invoke.resolve(JSObject().put("cancelled", false))
            } catch (e: Exception) {
                try { DocumentsContract.deleteDocument(resolver, uri) } catch (_: Exception) {}
                invoke.reject("Could not write the backup file")
            }
        }.start()
    }

    @Command
    fun safOpen(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            // Cloud providers report arbitrary types for a ".mysms.enc" file.
            type = "*/*"
            putExtra(
                Intent.EXTRA_MIME_TYPES,
                arrayOf("application/octet-stream", "application/json", "text/plain")
            )
        }
        startActivityForResult(invoke, intent, "safOpenResult")
    }

    @ActivityCallback
    private fun safOpenResult(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) {
            invoke.resolve(JSObject().put("cancelled", true))
            return
        }
        val resolver = activity.contentResolver
        Thread {
            try {
                val name = displayName(uri)
                val input = resolver.openInputStream(uri) ?: throw java.io.IOException()
                val out = java.io.ByteArrayOutputStream()
                input.use { ins ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = ins.read(buf)
                        if (n < 0) break
                        if (out.size() + n > MAX_BACKUP_BYTES) {
                            invoke.reject("Backup file is too large")
                            return@Thread
                        }
                        out.write(buf, 0, n)
                    }
                }
                invoke.resolve(
                    JSObject().put("cancelled", false).put("name", name)
                        .put("content", out.toString(Charsets.UTF_8.name()))
                )
            } catch (e: Exception) {
                invoke.reject("Could not read the backup file")
            }
        }.start()
    }

    private fun displayName(uri: Uri): String = try {
        activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        } ?: ""
    } catch (_: Exception) {
        ""
    }
}
