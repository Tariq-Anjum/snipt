package app.snipt.telephony

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.PhoneLookup
import android.telephony.PhoneNumberUtils
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import org.json.JSONObject

object PhoneContacts {
    private data class Entry(val name: String, val starred: Boolean, val numbers: MutableSet<String> = linkedSetOf())

    fun list(ctx: Context): JSArray {
        val entries = linkedMapOf<Long, Entry>()
        val columns = arrayOf(Phone.CONTACT_ID, Phone.DISPLAY_NAME, Phone.NUMBER, Phone.STARRED)
        ctx.contentResolver.query(Phone.CONTENT_URI, columns, null, null, Phone.DISPLAY_NAME + " ASC")?.use { rows ->
            while (rows.moveToNext()) {
                val number = rows.getString(2)?.trim().orEmpty()
                if (number.isEmpty()) continue
                val entry = entries.getOrPut(rows.getLong(0)) {
                    Entry(rows.getString(1).orEmpty().ifBlank { number }, rows.getInt(3) != 0)
                }
                entry.numbers.add(number)
            }
        }
        return JSArray().apply {
            for (entry in entries.values) {
                val numbers = JSArray().apply { entry.numbers.forEach { put(it) } }
                put(JSObject().put("name", entry.name).put("numbers", numbers).put("starred", entry.starred))
            }
        }
    }

    fun dialable(address: String): String? {
        if (address.any { !it.isDigit() && it !in "+().- " }) return null
        val number = PhoneNumberUtils.stripSeparators(address)
        return number.takeIf(PhoneNumberUtils::isGlobalPhoneNumber)
    }

    fun resolve(ctx: Context, number: String): String? {
        if (ctx.checkSelfPermission(Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED) return null
        val stripped = dialable(number) ?: return null
        val uri = Uri.withAppendedPath(PhoneLookup.CONTENT_FILTER_URI, Uri.encode(stripped))
        return try {
            ctx.contentResolver.query(uri, arrayOf(PhoneLookup.DISPLAY_NAME), null, null, null)?.use { rows ->
                if (rows.moveToFirst()) rows.getString(0)?.takeIf { it.isNotBlank() } else null
            }
        } catch (_: SecurityException) {
            null
        }
    }

    fun addName(ctx: Context, number: String, message: JSONObject) {
        val name = resolve(ctx, number)
        message.put("isKnownContact", name != null)
        if (name != null) message.put("contactName", name)
    }
}
