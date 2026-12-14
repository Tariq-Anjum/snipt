package app.snipt.telephony

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.Locale
import org.json.JSONObject

/** A failure the user can read as it is. */
internal class UpdateError(message: String) : IOException(message)

/**
 * Snipt updates itself from its own GitHub releases until it is in an app store (same scheme as LiQuiD).
 * check() reads only the newest release's description. install() runs when the user taps Install: it downloads
 * Snipt-arm64.apk, checks it against the release's SHA256SUMS, the package name and a higher versionCode, then
 * hands it to Android, which asks the user once more. Android itself refuses an app signed with another key.
 * Only GitHub over https is contacted; no message data is ever sent.
 */
internal object AppUpdate {
    private const val LATEST = "https://api.github.com/repos/Tariq-Anjum/snipt/releases/latest"
    private const val APK = "Snipt-arm64.apk"
    private const val MOST_APK = 80_000_000L
    private const val MOST_TEXT = 200_000L
    private const val HOPS = 5

    class Release(val version: String, val notes: String, val size: Long, val apkUrl: String, val sumsUrl: String)

    /** The release last offered to the user; install() uses only this one. */
    @Volatile private var offered: Release? = null

    fun version(c: Context): String =
        c.packageManager.getPackageInfo(c.packageName, 0).versionName ?: "?"

    /** "v1.4.0" is newer than "1.3.9"; anything unreadable is not. */
    fun newer(latest: String, mine: String): Boolean {
        val shape = Regex("\\d{1,6}(\\.\\d{1,6}){0,4}")
        val l = latest.removePrefix("v").removePrefix("V")
        if (!shape.matches(l) || !shape.matches(mine)) return false
        val a = l.split('.').map { it.toInt() }
        val b = mine.split('.').map { it.toInt() }
        for (i in 0 until maxOf(a.size, b.size)) {
            val x = a.getOrElse(i) { 0 }
            val y = b.getOrElse(i) { 0 }
            if (x != y) return x > y
        }
        return false
    }

    /** The release notes' first lines, without Markdown signs, short enough for a dialog. */
    fun notes(body: String): String {
        val out = StringBuilder()
        for (line in body.split(Regex("\\r?\\n"))) {
            val plain = line.replace(Regex("[#*_`>]"), "").replaceFirst(Regex("^\\s*[-+]\\s+"), "").trim()
            if (plain.isEmpty()) continue
            if (out.isNotEmpty()) out.append('\n')
            out.append(plain)
            if (out.length > 400) return out.substring(0, 397) + "\u2026"
        }
        return out.toString()
    }

    /** The hash listed for a file in a SHA256SUMS text, or null. */
    fun hashFor(sums: String, name: String): String? {
        for (line in sums.split('\n')) {
            val part = line.trim().split(Regex("\\s+\\*?"))
            if (part.size == 2 && part[1] == name && part[0].matches(Regex("[0-9a-fA-F]{64}"))) return part[0].lowercase(Locale.ROOT)
        }
        return null
    }

    /** Only GitHub, only https: the download link leads on to GitHub's file server. */
    fun trusted(url: URL): Boolean {
        val host = url.host.lowercase(Locale.ROOT)
        return url.protocol == "https" &&
            (host == "github.com" || host == "api.github.com" || host.endsWith(".githubusercontent.com"))
    }

    /** Slow. Null when this is the newest version. */
    fun check(c: Context): Release? {
        val release = try { JSONObject(text(LATEST)) } catch (_: org.json.JSONException) { throw UpdateError("Unexpected answer from GitHub") }
        val tag = release.optString("tag_name")
        if (release.optBoolean("draft") || release.optBoolean("prerelease") || !newer(tag, version(c))) {
            offered = null
            return null
        }
        var apk: JSONObject? = null
        var sums: String? = null
        val assets = release.optJSONArray("assets") ?: throw UpdateError("The new version has no app for phones yet")
        for (i in 0 until assets.length()) {
            val asset = assets.getJSONObject(i)
            when (asset.optString("name")) {
                APK -> apk = asset
                "SHA256SUMS" -> sums = asset.optString("browser_download_url")
            }
        }
        val app = apk ?: throw UpdateError("The new version has no app for phones yet")
        if (sums.isNullOrEmpty()) throw UpdateError("The new version has no checksum list")
        val found = Release(tag.removePrefix("v").removePrefix("V"), notes(release.optString("body")),
            app.optLong("size"), app.optString("browser_download_url"), sums)
        offered = found
        return found
    }

    /** Slow. Downloads and checks the offered version, then asks Android to install it. */
    fun install(c: Context) {
        val release = offered ?: throw UpdateError("Check for updates first")
        val want = hashFor(text(release.sumsUrl), APK) ?: throw UpdateError("The release lists no checksum for the app")
        val dir = File(c.cacheDir, "update").apply { mkdirs() }
        val apk = File(dir, APK)
        try {
            download(release.apkUrl, want, apk)
            val info = c.packageManager.getPackageArchiveInfo(apk.path, 0)
            val mine = c.packageManager.getPackageInfo(c.packageName, 0)
            if (info == null || info.packageName != c.packageName) throw UpdateError("The download is not Snipt")
            if (info.longVersionCode <= mine.longVersionCode) throw UpdateError("The download is not newer than this Snipt")
            commit(c, apk)
        } finally {
            apk.delete()
        }
    }

    private fun commit(c: Context, apk: File) {
        val installer = c.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(c.packageName)
        // Android 12+ would update an app that updates itself without asking; Snipt always lets the user confirm.
        if (android.os.Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { session ->
                session.openWrite(APK, 0, apk.length()).use { out ->
                    apk.inputStream().use { it.copyTo(out, 65536) }
                    session.fsync(out)
                }
                // Mutable: Android adds the result (and the confirm screen) to this explicit intent.
                val done = PendingIntent.getBroadcast(c, id, Intent(c, UpdateDone::class.java),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
                session.commit(done.intentSender)
            }
        } catch (e: Exception) {
            installer.abandonSession(id)
            throw e
        }
    }

    private fun download(url: String, sha256: String, to: File) {
        val sha = MessageDigest.getInstance("SHA-256")
        FileOutputStream(to).use { get(url, DigestOut(it, sha), MOST_APK) }
        val got = sha.digest().joinToString("") { "%02x".format(it) }
        if (got != sha256) throw UpdateError("The download is damaged. Try again.")
    }

    private fun text(url: String): String {
        val out = ByteArrayOutputStream()
        get(url, out, MOST_TEXT)
        return out.toString("UTF-8")
    }

    private fun get(address: String, out: OutputStream, most: Long) {
        var url = URL(address)
        repeat(HOPS + 1) {
            if (!trusted(url)) throw UpdateError("Not a GitHub address")
            val web = url.openConnection() as HttpURLConnection
            try {
                web.connectTimeout = 10_000
                web.readTimeout = 20_000
                web.instanceFollowRedirects = false // Each hop is checked above.
                web.setRequestProperty("User-Agent", "Snipt")
                web.setRequestProperty("Accept", if (url.host == "api.github.com") "application/vnd.github+json" else "*/*")
                val code = web.responseCode
                val next = web.getHeaderField("Location")
                if (code / 100 == 3 && next != null) {
                    url = URL(url, next)
                    return@repeat
                }
                if (code != 200) throw UpdateError("GitHub answered $code")
                web.inputStream.use { input ->
                    val part = ByteArray(32768)
                    var total = 0L
                    while (true) {
                        val n = input.read(part)
                        if (n < 0) break
                        total += n
                        if (total > most) throw UpdateError("The download is too large")
                        out.write(part, 0, n)
                    }
                }
                return
            } finally {
                web.disconnect()
            }
        }
        throw UpdateError("Too many redirects")
    }

    private class DigestOut(private val out: OutputStream, private val sha: MessageDigest) : OutputStream() {
        override fun write(b: Int) { out.write(b); sha.update(b.toByte()) }
        override fun write(b: ByteArray, off: Int, len: Int) { out.write(b, off, len); sha.update(b, off, len) }
    }
}
