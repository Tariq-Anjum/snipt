package app.snipt.telephony

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.util.Base64
import app.tauri.plugin.JSObject
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.security.UnrecoverableKeyException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec

/** The saved-message vault has its own key, independent of the existing OTP vault. */
class MessageVault(private val activity: Activity) {
    private val prefs = activity.getSharedPreferences("snipt_message_vault", Context.MODE_PRIVATE)
    private val random = SecureRandom()
    private val handler = Handler(Looper.getMainLooper())
    private val expire = Runnable { expireKey() }
    private var unlocked: ByteArray? = null
    private var unlockDeadline = 0L
    private var promptInFlight = false
    private var credentialResult: (() -> Unit)? = null
    @Volatile private var foreground = true
    private var sessionOpen = false

    @Synchronized
    fun status(): JSObject {
        val mode = prefs.getString("mode", null)
        if (mode == BIOMETRIC && !deviceSecured()) return invalidated()
        return JSObject().apply {
            put("ok", currentKey() != null)
            put("configured", mode != null)
            if (mode != null) put("mode", mode)
        }
    }

    fun pause() {
        foreground = false
        lock()
    }

    fun resume() {
        foreground = true
        credentialResult?.invoke()
        credentialResult = null
    }

    @Synchronized
    fun lock() {
        handler.removeCallbacks(expire)
        unlocked?.fill(0)
        unlocked = null
        unlockDeadline = 0L
        session(0)
    }

    /** Mirrors the vault state into the Rust core, which refuses vaulted threads while it is closed. */
    private fun session(ttlMs: Long) {
        if (ttlMs == 0L && !sessionOpen) return
        sessionOpen = ttlMs > 0
        NativeCore.setVaultSession(activity.applicationContext, ttlMs)
    }

    private fun currentKey(): ByteArray? {
        if (!foreground || SystemClock.elapsedRealtime() >= unlockDeadline) lock()
        return unlocked
    }

    @Synchronized
    private fun expireKey() {
        currentKey()
    }

    private fun install(key: ByteArray) {
        lock()
        unlocked = key.copyOf()
        unlockDeadline = SystemClock.elapsedRealtime() + UNLOCK_MS
        handler.postDelayed(expire, UNLOCK_MS)
        session(UNLOCK_MS)
    }

    fun biometric(reason: String, configure: Boolean, done: (JSObject) -> Unit) {
        val mode = prefs.getString("mode", null)
        if (mode == BIOMETRIC && !deviceSecured()) {
            done(invalidated())
            return
        }
        if (!configure && mode != BIOMETRIC) {
            done(failure("A device lock is not configured for the vault"))
            return
        }
        authenticate(reason, false, done) { finishBiometric(configure) }
    }

    /**
     * One system prompt, then [finish] on success. [credentialOnly] asks for the screen lock (PIN, pattern,
     * password) and no biometric, for the actions that must not depend on a fingerprint or face
     * (resetting the vault). Below Android 11 the platform cannot express that, so the prompt also takes
     * a biometric there.
     *
     * Not bound to the key with a CryptoObject, on purpose: this app supports Android 10 (minSdk 29) and
     * there a CryptoObject cannot be combined with the device-credential fallback, so a per-use key
     * would lock out users whose only lock is a PIN. The key is instead valid only for 30 s after a
     * strong biometric or credential check ([requireAuthentication]), the key is non-exportable, and the
     * unwrap below happens only inside this success callback.
     */
    private fun authenticate(reason: String, credentialOnly: Boolean, done: (JSObject) -> Unit, finish: () -> JSObject) {
        if (promptInFlight) {
            done(failure("An unlock prompt is already open"))
            return
        }
        val prompt = BiometricPrompt.Builder(activity)
            .setTitle(reason.trim().take(120).ifBlank { activity.getString(R.string.snipt_vault_unlock) })
        if (Build.VERSION.SDK_INT >= 30) {
            val allowed = if (credentialOnly) Authenticators.DEVICE_CREDENTIAL
            else Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL
            prompt.setAllowedAuthenticators(allowed)
        } else {
            @Suppress("DEPRECATION")
            prompt.setDeviceCredentialAllowed(true)
        }
        promptInFlight = true
        try {
            prompt.build().authenticate(CancellationSignal(), activity.mainExecutor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationError(code: Int, error: CharSequence) {
                        promptInFlight = false
                        done(failure(error.toString()))
                    }

                    override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                        authenticated(done, finish)
                    }
                })
        } catch (_: Exception) {
            promptInFlight = false
            done(failure("Device authentication is unavailable"))
        }
    }

    private fun authenticated(done: (JSObject) -> Unit, finish: () -> JSObject) {
        val complete = {
            promptInFlight = false
            done(finish())
        }
        if (foreground) {
            complete()
            return
        }
        // A separate device-credential screen can return its result before Snipt resumes.
        credentialResult = complete
        handler.postDelayed({
            if (credentialResult === complete) {
                credentialResult = null
                promptInFlight = false
                done(failure("Open Snipt to finish unlocking the vault"))
            }
        }, 10_000)
    }

    @Synchronized
    private fun finishBiometric(configure: Boolean): JSObject = operation {
        val mode = prefs.getString("mode", null)
        if (mode == BIOMETRIC) {
            val key = open(keystoreKey(BIOMETRIC), read("wrapped"))
            try {
                install(key)
            } finally {
                key.fill(0)
            }
        } else {
            if (mode != null && (!configure || currentKey() == null)) return@operation failure("Unlock the current vault first")
            val key = currentKey()?.copyOf() ?: randomBytes(32)
            try {
                save(BIOMETRIC, seal(keystoreKey(BIOMETRIC), key))
                install(key)
            } finally {
                key.fill(0)
            }
        }
        status()
    }

    @Synchronized
    fun pin(pin: CharArray, configure: Boolean): JSObject = operation {
        if (pin.size !in 6..32 || pin.any { it !in '0'..'9' }) {
            return@operation failure("Use 6 to 32 digits for the vault PIN")
        }
        if (configure) setupPin(pin) else unlockPin(pin)
    }

    private fun setupPin(pin: CharArray): JSObject {
        if (prefs.contains("mode") && currentKey() == null) return failure("Unlock the current vault first")
        val key = currentKey()?.copyOf() ?: randomBytes(32)
        val salt = randomBytes(16)
        val derived = derive(pin, salt)
        try {
            val wrapped = seal(keystoreKey(PIN), verifier(derived) + seal(pinKey(derived), key))
            save(PIN, wrapped, salt)
            install(key)
            return status()
        } finally {
            key.fill(0)
            derived.fill(0)
        }
    }

    /**
     * Why a reset cannot start, or null. A phone with no screen lock has no lock to prove, and anyone holding
     * it can open the app, so the vault credential is the only proof left: the vault PIN (PIN mode). A vault
     * locked by the screen lock (biometric mode) cannot be reset until the phone has one again.
     */
    @Synchronized
    fun resetBlocked(pin: CharArray): JSObject? {
        if (deviceSecured()) return null
        if (prefs.getString("mode", null) != PIN) {
            return failure("Set a screen lock on this phone first, then reset the vault")
                .put("errorCode", "vault_lock_required")
        }
        return if (pin.isEmpty()) {
            failure("Enter your vault PIN to reset the vault").put("errorCode", "vault_pin_required")
        } else null
    }

    /**
     * Erasing the vault key puts every vault conversation back in the inbox (the app does that right after
     * this returns ok), so it needs the same proof as opening the vault: the screen lock, or on a phone with
     * no screen lock the vault PIN ([resetBlocked]). The app calls this only after its own confirmation dialog.
     */
    fun reset(pin: CharArray, done: (JSObject) -> Unit) {
        if (promptInFlight) {
            pin.fill('\u0000')
            done(failure("Close the unlock prompt before resetting the vault"))
        } else if (!deviceSecured()) {
            val blocked = resetBlocked(pin)
            if (blocked != null) {
                pin.fill('\u0000')
                done(blocked)
                return
            }
            // The PIN check runs the slow key derivation and the wrong-PIN back-off: not on the UI thread.
            Thread {
                try {
                    val checked = pin(pin, false)
                    done(if (checked.optBoolean("ok")) finishReset() else checked)
                } finally {
                    pin.fill('\u0000')
                }
            }.start()
        } else {
            pin.fill('\u0000')
            authenticate(activity.getString(R.string.snipt_vault_reset), true, done) { finishReset() }
        }
    }

    @Synchronized
    private fun finishReset(): JSObject = operation {
        lock()
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        store.deleteEntry(alias(BIOMETRIC))
        store.deleteEntry(alias(PIN))
        check(prefs.edit().clear().commit())
        // The user just proved the screen lock: open the core's vault session briefly so the app can move
        // the conversations back to the inbox; it closes when the app locks the vault or after a minute.
        session(RESET_SESSION_MS)
        JSObject().put("ok", true)
    }

    private fun unlockPin(pin: CharArray): JSObject {
        if (prefs.getString("mode", null) != PIN) return failure("A vault PIN is not configured")
        if (backoffRemaining() > 0) return failure("Wait before trying your PIN again")
        val attempts = (prefs.getInt("attempts", 0) + 1).coerceAtMost(20)
        val delay = if (attempts < 3) 0L else (1_000L shl (attempts - 3)).coerceAtMost(MAX_BACKOFF_MS)
        check(prefs.edit().putInt("attempts", attempts).putLong("remaining", delay)
            .putLong("lastElapsed", SystemClock.elapsedRealtime()).putLong("lastWall", System.currentTimeMillis())
            .putInt("boot", bootCount()).commit())
        val derived = derive(pin, read("salt"))
        val wrapped = try {
            open(keystoreKey(PIN), read("wrapped"))
        } catch (e: Exception) {
            derived.fill(0)
            throw e
        }
        try {
            if (!MessageDigest.isEqual(verifier(derived), wrapped.copyOfRange(0, 32))) {
                return failure("Incorrect vault PIN")
            }
            val key = open(pinKey(derived), wrapped.copyOfRange(32, wrapped.size))
            try {
                check(clearBackoff(prefs.edit()).commit())
                install(key)
                return status()
            } finally {
                key.fill(0)
            }
        } finally {
            derived.fill(0)
            wrapped.fill(0)
        }
    }

    @Synchronized
    fun crypt(decrypt: Boolean, value: String): JSObject = operation {
        val key = currentKey() ?: return@operation failure("Unlock the vault first")
        if (value.length > MAX_ENCODED) return@operation failure("Vault data is too large")
        val cipherKey = SecretKeySpec(key, "AES")
        val output = if (decrypt) {
            val plaintext = open(cipherKey, decode(value))
            try {
                plaintext.toString(Charsets.UTF_8)
            } finally {
                plaintext.fill(0)
            }
        } else {
            val plaintext = value.toByteArray(Charsets.UTF_8)
            try {
                if (plaintext.size > MAX_PLAINTEXT) return@operation failure("Vault data is too large")
                encode(seal(cipherKey, plaintext))
            } finally {
                plaintext.fill(0)
            }
        }
        JSObject().put("ok", true).put("value", output)
    }

    private fun save(mode: String, wrapped: ByteArray, salt: ByteArray? = null) {
        check(prefs.edit().putString("mode", mode).putString("wrapped", encode(wrapped))
            .putString("salt", salt?.let(::encode)).also(::clearBackoff).commit())
    }

    private fun clearBackoff(edit: android.content.SharedPreferences.Editor) =
        edit.remove("attempts").remove("remaining").remove("lastElapsed").remove("lastWall").remove("boot")
            .remove("delay").remove("baseElapsed").remove("nextWall").remove("nextElapsed")

    /**
     * Milliseconds left of the wrong-PIN wait ([PinBackoff]). Only the remaining wait is stored, with the uptime
     * and wall clock of the last look. Elapsed time counts only on the same boot with a consistent clock; after a
     * reboot (boot count changed, uptime lower than stored, or - without a boot count - a wall clock that moved
     * by more than the uptime) the remaining wait starts again from now. A reboot or clock change therefore never
     * shortens the wait and never makes it longer than five minutes.
     */
    private fun backoffRemaining(): Long {
        val stored = prefs.getLong("remaining", 0)
        if (stored <= 0) return 0
        val next = PinBackoff.observe(
            PinBackoff.State(stored, prefs.getLong("lastElapsed", -1), prefs.getLong("lastWall", 0), prefs.getInt("boot", -1)),
            SystemClock.elapsedRealtime(), System.currentTimeMillis(), bootCount(),
        )
        check(prefs.edit().putLong("remaining", next.remaining).putLong("lastElapsed", next.elapsed)
            .putLong("lastWall", next.wall).putInt("boot", next.boot).commit())
        return next.remaining
    }

    private fun keystoreKey(mode: String): SecretKey {
        val alias = alias(mode)
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        if (prefs.getString("mode", null) == mode) throw UnrecoverableKeyException()
        val parameters = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
        if (mode == BIOMETRIC) requireAuthentication(parameters)
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(parameters.build())
            generateKey()
        }
    }

    @Suppress("DEPRECATION")
    private fun requireAuthentication(parameters: KeyGenParameterSpec.Builder) {
        parameters.setUserAuthenticationRequired(true)
        if (Build.VERSION.SDK_INT >= 30) {
            parameters.setUserAuthenticationParameters(30, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL)
        } else {
            parameters.setUserAuthenticationValidityDurationSeconds(30)
        }
    }

    private fun operation(block: () -> JSObject): JSObject = try {
        if (!foreground || activity.isFinishing || activity.isDestroyed) failure("Open Snipt to unlock the vault")
        else block()
    } catch (e: Exception) {
        if (generateSequence<Throwable>(e) { it.cause }.any {
            it is KeyPermanentlyInvalidatedException || it is UnrecoverableKeyException
        }) invalidated() else failure("Vault data or authentication could not be verified")
    }

    private fun deviceSecured(): Boolean =
        activity.getSystemService(KeyguardManager::class.java)?.isDeviceSecure == true

    private fun invalidated(): JSObject {
        lock()
        return failure("The device can no longer unlock this vault. Reset it to start over and erase its saved items.")
            .put("errorCode", "vault_key_invalidated").put("configured", true)
            .put("mode", prefs.getString("mode", null))
    }

    private fun alias(mode: String) = "snipt_saved_message_wrap_v1_$mode"

    private fun derive(pin: CharArray, salt: ByteArray): ByteArray {
        val spec = PBEKeySpec(pin, salt, 600_000, 512)
        return try {
            SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(spec).encoded
        } finally {
            spec.clearPassword()
        }
    }

    private fun pinKey(derived: ByteArray) = SecretKeySpec(derived, 0, 32, "AES")
    private fun verifier(derived: ByteArray) = derived.copyOfRange(32, 64)

    private fun seal(key: SecretKey, bytes: ByteArray): ByteArray =
        Cipher.getInstance(TRANSFORM).run {
            init(Cipher.ENCRYPT_MODE, key)
            iv + doFinal(bytes)
        }

    private fun open(key: SecretKey, blob: ByteArray): ByteArray =
        Cipher.getInstance(TRANSFORM).run {
            init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, blob, 0, 12))
            doFinal(blob, 12, blob.size - 12)
        }

    private fun bootCount(): Int =
        android.provider.Settings.Global.getInt(activity.contentResolver, android.provider.Settings.Global.BOOT_COUNT, -1)
    private fun randomBytes(size: Int) = ByteArray(size).also(random::nextBytes)
    private fun read(key: String) = decode(checkNotNull(prefs.getString(key, null)))
    private fun encode(bytes: ByteArray) = Base64.encodeToString(bytes, Base64.NO_WRAP)
    private fun decode(value: String) = Base64.decode(value, Base64.NO_WRAP)
    private fun failure(reason: String) = JSObject().put("ok", false).put("error", reason)

    companion object {
        private const val MAX_PLAINTEXT = 2_000_000
        private const val UNLOCK_MS = 5 * 60_000L
        private const val RESET_SESSION_MS = 60_000L
        private const val MAX_BACKOFF_MS = 300_000L
        private const val MAX_ENCODED = ((MAX_PLAINTEXT + 28 + 2) / 3) * 4
        private const val BIOMETRIC = "biometric"
        private const val PIN = "pin"
        private const val TRANSFORM = "AES/GCM/NoPadding"
    }
}
