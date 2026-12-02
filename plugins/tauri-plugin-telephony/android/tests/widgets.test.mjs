import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { test } from 'node:test';

const res = (rel) => readFileSync(new URL(`../src/main/res/${rel}`, import.meta.url), 'utf8');
const kt = (file) => readFileSync(new URL(`../src/main/java/app/snipt/telephony/${file}.kt`, import.meta.url), 'utf8');
const manifest = () => readFileSync(new URL('../src/main/AndroidManifest.xml', import.meta.url), 'utf8');

const layoutFiles = readdirSync(new URL('../src/main/res/layout', import.meta.url))
  .filter((f) => /^snipt_widget_.*\.xml$/.test(f));

test('clearPreviews removes latest and tabs synchronously with commit()', () => {
  const widgets = kt('SniptWidgets');
  assert.match(
    widgets,
    /fun clearPreviews\(ctx: Context\): Boolean[\s\S]*snap\.remove\("latest"\)[\s\S]*snap\.remove\("tabs"\)[\s\S]*\.commit\(\)/
  );
});

test('noteIncoming uses snipt_widget_code when hasOtp and never writes raw OTP text', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /fun noteIncoming\([\s\S]*if \(hasOtp\) ctx\.getString\(R\.string\.snipt_widget_code\) else body/);
});

test('no bitmaps in RemoteViews (Android 17 bitmap ceiling safe)', () => {
  const widgets = kt('SniptWidgets');
  assert.doesNotMatch(widgets, /setImageViewBitmap|createWithBitmap/);
});

test('no infinite animations in widget layouts or provider infos', () => {
  assert.ok(layoutFiles.length >= 6, 'expected S/M/L layouts for sms and budget');
  for (const file of layoutFiles) {
    const xml = res(`layout/${file}`);
    assert.doesNotMatch(xml, /autoStart="true"/, `${file} must not autoStart`);
    assert.doesNotMatch(xml, /flipInterval/, `${file} must not set flipInterval`);
    assert.doesNotMatch(xml, /indeterminate="true"/, `${file} must not be indeterminate`);
    assert.match(xml, /android:id="@android:id\/background"/, `${file} root must use @android:id/background`);
  }
  for (const info of ['xml/snipt_widget_sms_info.xml', 'xml/snipt_widget_budget_info.xml']) {
    const xml = res(info);
    assert.match(xml, /android:updatePeriodMillis="0"/, `${info} must have updatePeriodMillis=0`);
  }
});

test('every PendingIntent in SniptWidgets.kt uses FLAG_IMMUTABLE', () => {
  const widgets = kt('SniptWidgets');
  const calls = [...widgets.matchAll(/PendingIntent\.get(?:Activity|Broadcast|Service)\([\s\S]*?\)/g)];
  assert.ok(calls.length >= 3);
  for (const [call] of calls) {
    assert.match(call, /PendingIntent\.FLAG_IMMUTABLE/, `missing FLAG_IMMUTABLE in: ${call}`);
  }
});

test('SELECT_TAB handler allow-lists tabs and never accepts Vault', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /TAB_ORDER = arrayOf\("All", "Personal", "OTP", "Banking", "Transactions"\)/);
  assert.match(widgets, /ALLOWED_TABS: Set<String> = TAB_ORDER\.toSet\(\)/);
  assert.match(widgets, /fun selectTab\([^)]*\) \{[\s\S]*tab !in ALLOWED_TABS\) return/);
  assert.doesNotMatch(widgets, /"Vault"/);
});

test('widget receivers stay exported="false"', () => {
  const m = manifest();
  assert.match(m, /android:name="app\.snipt\.telephony\.SmsWidgetProvider"\s+android:exported="false"/);
  assert.match(m, /android:name="app\.snipt\.telephony\.BudgetWidgetProvider"\s+android:exported="false"/);
});

test('every clickable widget view has a contentDescription', () => {
  const widgets = kt('SniptWidgets');
  const allLayouts = layoutFiles.map((f) => res(`layout/${f}`)).join('\n');
  const arrayMap = new Map();
  for (const m of widgets.matchAll(/private val (\w+) = intArrayOf\(([^)]+)\)/g)) {
    arrayMap.set(m[1], m[2].split(',').map((s) => s.trim().replace(/^R\.id\./, '')));
  }

  const hasDescInLayout = (id) => {
    const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`android:id="@(?:\\+id|android:id)/${escaped}"[\\s\\S]*?android:contentDescription="@string/`);
    return re.test(allLayouts);
  };

  const clickableArgs = [...widgets.matchAll(/setOnClickPendingIntent\(([^,]+),/g)].map((m) => m[1].trim());
  assert.ok(clickableArgs.length >= 8);

  for (const arg of clickableArgs) {
    if (arg === 'android.R.id.background') {
      for (const file of layoutFiles) {
        assert.match(
          res(`layout/${file}`),
          /android:id="@android:id\/background"[\s\S]*?android:contentDescription="@string\//,
          `${file} @android:id/background needs contentDescription`
        );
      }
      continue;
    }
    if (arg.startsWith('R.id.')) {
      const name = arg.slice(5);
      const dynamic = new RegExp(`setContentDescription\\(R\\.id\\.${name}\\b`).test(widgets);
      assert.ok(dynamic || hasDescInLayout(name), `clickable R.id.${name} missing contentDescription`);
      continue;
    }
    // Parameterized targets like chipId, rowId, copyId, emptyId
    assert.ok(
      new RegExp(`setContentDescription\\(${arg}\\b`).test(widgets) ||
        (arg === 'emptyId' && hasDescInLayout('snipt_w_a_empty') && hasDescInLayout('snipt_w_b_empty')),
      `clickable ${arg} missing setContentDescription`
    );
  }
});

test('vault gate: vaulted_threads written before clearPreviews, widgetEpoch drops stale snapshots, and write/render filter under lock', () => {
  const widgets = kt('SniptWidgets');
  const plugin = kt('TelephonyPlugin');
  assert.match(
    plugin,
    /SniptWidgets\.markVaulted\(ctx,\s*a\.threadIds\.toList\(\),\s*true\)\s*SniptWidgets\.clearPreviews\(ctx\)/
  );
  assert.match(widgets, /private const val KEY_EPOCH = "widgetEpoch"/);
  assert.match(widgets, /private const val KEY_VAULTED = "vaulted_threads"/);
  assert.match(
    widgets,
    /fun store\(ctx: Context, snapshot: String, expectedEpoch: Long\? = null\): Boolean[\s\S]*synchronized\(this\)[\s\S]*expectedEpoch != null && expectedEpoch < curEpoch\) return false[\s\S]*filterSnapshot\(raw, vaultedSet\(prefs\)\)/
  );
  assert.match(
    widgets,
    /fun clearPreviews\(ctx: Context\): Boolean[\s\S]*synchronized\(this\)[\s\S]*val nextEpoch = prefs\.getLong\(KEY_EPOCH, 0L\) \+ 1L[\s\S]*putLong\(KEY_EPOCH, nextEpoch\)/
  );
  assert.match(
    widgets,
    /fun noteIncoming\([\s\S]*synchronized\(this\)[\s\S]*val vaulted = vaultedSet\(prefs\)[\s\S]*if \(threadId > 0L && threadId in vaulted\) return[\s\S]*filterSnapshot\(base, vaulted\)/
  );
  assert.match(
    widgets,
    /fun renderSms\([\s\S]*synchronized\(this\)[\s\S]*val safeSnap = snap\?\.let \{ filterSnapshot\(it, vaultedSet\(prefs\)\) \}/
  );
});

test('spoofed open intents: per-install SecureRandom token checked before honoring widget navigation', () => {
  const widgets = kt('SniptWidgets');
  const plugin = kt('TelephonyPlugin');
  const notifier = kt('Notifier');
  assert.match(widgets, /SecureRandom\(\)\.nextBytes/);
  assert.match(widgets, /MessageDigest\.isEqual\(/);
  assert.match(widgets, /i\.putExtra\(EXTRA_TOKEN, launchToken\(ctx\)\)/);
  assert.match(notifier, /i\.putExtra\(SniptWidgets\.EXTRA_TOKEN, SniptWidgets\.launchToken\(ctx\)\)/);
  assert.match(
    plugin,
    /private fun takeWidgetTab\(intent: Intent\?\): Boolean[\s\S]*intent\.removeExtra\(SniptWidgets\.EXTRA_TAB\)[\s\S]*intent\.removeExtra\(SniptWidgets\.EXTRA_THREAD\)[\s\S]*intent\.removeExtra\(SniptWidgets\.EXTRA_TOKEN\)[\s\S]*if \(!SniptWidgets\.isValidLaunchToken\(activity\.applicationContext, token\)\) return false/
  );
});

test('contacts mirror when Snipt is closed: SmsDeliverReceiver checks Android Contacts -> Snipt mirror -> stored name -> number', () => {
  const receiver = kt('SmsDeliverReceiver');
  const widgets = kt('SniptWidgets');
  assert.match(
    receiver,
    /PhoneContacts\.resolve\(ctx, address\)\s*\?:\s*SniptWidgets\.resolveSavedContact\(ctx, address\)\s*\?:\s*o\.optString\("title", ""\)\.ifBlank \{ address \}/
  );
  assert.match(widgets, /internal fun normalizePhone\(raw: String\): String/);
  assert.match(widgets, /internal fun looksLikePhoneNumber\(sender: String\): Boolean/);
  assert.match(widgets, /fun storeSavedContacts\(ctx: Context, contacts: Map<String, String>\): Boolean/);
});

test('medium Messages layout fits its declared minimum and dark pill contrast is >= 4.5:1', () => {
  const info = res('xml/snipt_widget_sms_info.xml');
  const minH = Number(info.match(/android:minHeight="(\d+)dp"/)?.[1] ?? 0);
  const cellH = Number(info.match(/android:targetCellHeight="(\d+)"/)?.[1] ?? 0);
  assert.ok(minH >= 200, `expected minHeight >= 200dp for 2-row medium layout, got ${minH}`);
  assert.ok(cellH >= 3, `expected targetCellHeight >= 3, got ${cellH}`);

  const widgets = kt('SniptWidgets');
  assert.match(widgets, /SizeF\(180f, 110f\) to sRv/);
  assert.match(widgets, /onAppWidgetOptionsChanged/);

  const nightColors = res('values-night/snipt_widget_colors.xml');
  const hex = nightColors.match(/<color name="snipt_w_pill">#(?:FF)?([0-9A-Fa-f]{6})<\/color>/)?.[1];
  assert.ok(hex, 'missing snipt_w_pill in values-night/snipt_widget_colors.xml');
  const chan = (c) => {
    const s = parseInt(c, 16) / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const lum = 0.2126 * chan(hex.slice(0, 2)) + 0.7152 * chan(hex.slice(2, 4)) + 0.0722 * chan(hex.slice(4, 6));
  const contrast = 1.05 / (lum + 0.05);
  assert.ok(contrast >= 4.5, `expected dark pill contrast >= 4.5:1, got ${contrast.toFixed(2)}:1`);
});

test('OTP expiry schedules an inexact AlarmManager.set() at newestOtpMs + 15min and redraws on expiry', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /internal fun otpExpiryDeadlineMs\(snap: JSONObject\?, now: Long\): Long/);
  assert.match(widgets, /val deadline = newestOtpMs \+ OTP_WINDOW_MS/);
  assert.match(widgets, /am\.set\(AlarmManager\.RTC, deadline, pi\)/);
  assert.doesNotMatch(widgets, /setExact|setAlarmClock|SCHEDULE_EXACT_ALARM|USE_EXACT_ALARM/);
  assert.doesNotMatch(manifest(), /SCHEDULE_EXACT_ALARM|USE_EXACT_ALARM/);
  assert.match(widgets, /intent\.action == SniptWidgets\.ACTION_OTP_EXPIRED/);
});

test('Budget widget opens the budget screen', () => {
  const widgets = kt('SniptWidgets');
  const plugin = kt('TelephonyPlugin');
  assert.match(widgets, /openApp\(ctx, "budget", widgetId \* 100 \+ 4\)/);
  assert.match(plugin, /tab != "budget"/);
});

test('Android 10-11 compact mode hides/clears row 2 every render and clearPreviews clears all rows in every layout variant', () => {
  const widgets = kt('SniptWidgets');
  assert.match(
    widgets,
    /private fun clearRow\([\s\S]*rv\.setViewVisibility\(rowId, View\.GONE\)[\s\S]*rv\.setTextViewText\(avatarId, ""\)[\s\S]*rv\.setTextViewText\(titleId, ""\)[\s\S]*rv\.setTextViewText\(bodyId, ""\)[\s\S]*rv\.setTextViewText\(timeId, ""\)[\s\S]*rv\.setViewVisibility\(dotId, View\.GONE\)[\s\S]*rv\.setViewVisibility\(copyId, View\.GONE\)/
  );
  // Small layout clears snipt_w_s_row via clearRow when empty.
  assert.match(widgets, /if \(o == null\) \{\s*clearRow\(\s*rv,\s*R\.id\.snipt_w_s_row,/);
  // List layouts track layoutRows (2 for medium/compact, 4 for large) separately from maxRows (1 in compact).
  assert.match(widgets, /val layoutRows = if \(layoutId == R\.layout\.snipt_widget_sms_l\) 4 else 2/);
  assert.match(
    widgets,
    /private fun clearPage\(rv: RemoteViews, page: Int, layoutRows: Int\)[\s\S]*for \(i in 0 until layoutRows\) \{\s*clearRow\(/
  );
  assert.match(
    widgets,
    /private fun populatePage\([\s\S]*for \(i in 0 until layoutRows\) \{\s*val o = if \(i < maxRows\) items\.optJSONObject\(i\) else null\s*if \(o == null\) \{\s*clearRow\(/
  );
  // Pre-API 31 compact branch still uses R.layout.snipt_widget_sms with maxRows=1 (so layoutRows=2 clears row 2).
  assert.match(widgets, /minH in 152 until 200 -> buildSmsListRv\(\s*ctx,\s*R\.layout\.snipt_widget_sms,\s*1,/);
  // clearPreviews refreshes widgets even when snap was null.
  assert.match(widgets, /if \(snap == null\) \{[\s\S]*refreshAll\(ctx, null\)[\s\S]*return written/);
});

test('OTP expiry redraws ALL widget ids on expiry/after deadline before cancelling alarm, and keeps alarm before deadline', () => {
  const widgets = kt('SniptWidgets');
  assert.match(widgets, /internal fun hasExpiredOtpTab\(snap: JSONObject\?, now: Long\): Boolean/);
  assert.match(
    widgets,
    /internal fun resolveSmsRenderIds\(\s*requestedIds: IntArray,\s*allIds: IntArray,\s*snap: JSONObject\?,\s*now: Long,\s*\): IntArray[\s\S]*if \(hasExpiredOtpTab\(snap, now\)\) allIds else requestedIds/
  );
  // renderSms fetches all placed SMS widget IDs, redraws all of them before syncing/cancelling the alarm, and only flips requested IDs.
  assert.match(
    widgets,
    /val allIds = mgr\.getAppWidgetIds\(ComponentName\(ctx, SmsWidgetProvider::class\.java\)\)\s*val renderIds = resolveSmsRenderIds\(ids, allIds, safeSnap, now\)[\s\S]*for \(widgetId in renderIds\) \{[\s\S]*val flipWidget = flip && widgetId in ids[\s\S]*\}\s*syncOtpExpiryAlarm\(ctx, safeSnap, now, hasSmsWidgets = hasSmsWidgets\)/
  );
  // Before deadline: am.set keeps/reschedules without cancelling; after deadline or no widgets: am.cancel runs.
  assert.match(
    widgets,
    /private fun syncOtpExpiryAlarm\([\s\S]*val deadline = if \(hasSmsWidgets\) otpExpiryDeadlineMs\(snap, now\) else 0L\s*if \(deadline > 0L\) \{\s*am\.set\(AlarmManager\.RTC, deadline, pi\)\s*\} else \{\s*am\.cancel\(pi\)\s*\}/
  );
  // ACTION_OTP_EXPIRED collects all widget IDs and passes them to renderSms.
  assert.match(
    widgets,
    /if \(intent\.action == SniptWidgets\.ACTION_OTP_EXPIRED\) \{\s*val mgr = AppWidgetManager\.getInstance\(context\)\s*val ids = mgr\.getAppWidgetIds\(ComponentName\(context, SmsWidgetProvider::class\.java\)\)\s*if \(ids\.isNotEmpty\(\)\) SniptWidgets\.renderSms\(context, mgr, ids\)/
  );
});

test('background incoming SMS updates per-tab unread count and items using core inboxTab classification', () => {
  const widgets = kt('SniptWidgets');
  const receiver = kt('SmsDeliverReceiver');
  const jni = readFileSync(new URL('../../../../src-tauri/src/jni_bridge.rs', import.meta.url), 'utf8');
  assert.match(jni, /inbox_tab:\s*sms_types::InboxTab/);
  assert.match(jni, /tab_unread:\s*Option<std::collections::BTreeMap<sms_types::InboxTab,\s*i64>>/);
  assert.match(jni, /c\.tab_unread_counts\(None\)/);
  assert.match(receiver, /o\.optString\("inboxTab",\s*""\)/);
  assert.match(receiver, /o\.optJSONObject\("tabUnread"\)/);
  assert.match(
    widgets,
    /fun noteIncoming\([\s\S]*inboxTab: String = ""[\s\S]*tabUnread: JSONObject\? = null[\s\S]*if \(hasOtp\) snap\.put\("newestOtpMs", ts\)[\s\S]*val targetTab = when \{[\s\S]*hasOtp -> "OTP"[\s\S]*inboxTab in ALLOWED_TABS && inboxTab != "All" -> inboxTab[\s\S]*removeThreadItem\(oldObj, threadId\)[\s\S]*tabObj\.put\("unread", tabObj\.optInt\("unread", 0\) \+ movedUnread \+ 1\)/
  );
  assert.match(widgets, /if \(tabUnread != null\) \{[\s\S]*obj\.put\("unread", maxOf\(0, tabUnread\.optInt\(tab, 0\)\)\)/);
});

test('vault/widget consistency: syncVaulted supports replace (cold start) and union (restore), and read failures still clear previews', () => {
  const widgets = kt('SniptWidgets');
  const plugin = kt('TelephonyPlugin');
  const lib = readFileSync(new URL('../../../../src-tauri/src/lib.rs', import.meta.url), 'utf8');
  const commands = readFileSync(new URL('../../../../src-tauri/src/commands/mod.rs', import.meta.url), 'utf8');
  const models = readFileSync(new URL('../../src/models.rs', import.meta.url), 'utf8');
  assert.match(widgets, /fun replaceVaulted\(ctx: Context, threadIds: List<Long>\): Boolean/);
  assert.match(
    widgets,
    /fun syncVaulted\(ctx: Context, threadIds: List<Long>, replace: Boolean = false\): Boolean[\s\S]*synchronized\(this\)[\s\S]*if \(replace\) replaceVaulted\(ctx, threadIds\) else markVaulted\(ctx, threadIds, true\)[\s\S]*clearPreviews\(ctx\)/
  );
  assert.match(plugin, /class SyncWidgetVaultArgs \{[\s\S]*var replace: Boolean = false/);
  assert.match(
    plugin,
    /fun syncWidgetVault\(invoke: Invoke\)[\s\S]*invoke\.parseArgs\(SyncWidgetVaultArgs::class\.java\)[\s\S]*SniptWidgets\.syncVaulted\(ctx, ids, a\.replace\)/
  );
  assert.match(models, /pub struct WidgetVaultSync \{[\s\S]*pub thread_ids: Vec<i64>,[\s\S]*pub replace: bool,/);
  assert.match(lib, /sync_widget_vault_on_start/);
  assert.match(commands, /Ok\(ids\) => \(ids, true\),[\s\S]*Err\(_\) => \(Vec::new\(\), false\)/);
  assert.match(commands, /run_restore_collecting_vault[\s\S]*finish_restore_sync[\s\S]*attempt\(vault_threads\.clone\(\), false\)/);
});

test('OTP-stay rule: non-OTP SMS keeps thread in OTP tab with preserved otpTs while within 15-min window and never bumps newestOtpMs', () => {
  const widgets = kt('SniptWidgets');
  assert.match(
    widgets,
    /private fun freshOtpTs\(otpTab: JSONObject\?, threadId: Long, ts: Long\): Long[\s\S]*prev\.optLong\("otpTs", 0L\)\.takeIf \{ it > 0L \}[\s\S]*if \(prev\.optBoolean\("otp", false\)\) prev\.optLong\("ts", 0L\) else 0L[\s\S]*otpTs > 0L && otpTs \+ OTP_WINDOW_MS > ts/
  );
  assert.match(
    widgets,
    /val activeOtpTs = if \(hasOtp\) ts else freshOtpTs\(tabsObj\.optJSONObject\("OTP"\), threadId, ts\)[\s\S]*if \(activeOtpTs > 0L\) item\.put\("otpTs", activeOtpTs\)[\s\S]*if \(hasOtp\) snap\.put\("newestOtpMs", ts\)[\s\S]*val targetTab = when \{[\s\S]*hasOtp -> "OTP"[\s\S]*activeOtpTs > 0L -> "OTP"[\s\S]*inboxTab in ALLOWED_TABS && inboxTab != "All" -> inboxTab/
  );
});

test('OTP expiry race: renderSms reads snapshot inside synchronized(this) lock and syncs alarm from safeSnap', () => {
  const widgets = kt('SniptWidgets');
  assert.doesNotMatch(widgets, /fun renderSms\([^)]*load\(ctx\)/);
  assert.doesNotMatch(widgets, /fun refreshAll\([^)]*load\(ctx\)/);
  assert.doesNotMatch(widgets, /fun renderBudget\([^)]*load\(ctx\)/);
  assert.match(
    widgets,
    /fun renderSms\([\s\S]*synchronized\(this\) \{[\s\S]*val snap = passedSnap \?: load\(ctx\)[\s\S]*val safeSnap = snap\?\.let \{ filterSnapshot\(it, vaultedSet\(prefs\)\) \}[\s\S]*syncOtpExpiryAlarm\(ctx, safeSnap, now, hasSmsWidgets = hasSmsWidgets\)/
  );
});

test('Android 10-11 page flip clears row 2 on both outgoing and incoming pages before setDisplayedChild', () => {
  const widgets = kt('SniptWidgets');
  assert.match(
    widgets,
    /private fun clearOverflowRows\(rv: RemoteViews, page: Int, fromRow: Int, layoutRows: Int\)[\s\S]*for \(i in fromRow until layoutRows\) \{\s*clearRow\(/
  );
  assert.match(
    widgets,
    /if \(!flip\) \{\s*\/\/ Keep the hidden page clear[\s\S]*clearPage\(rv, 1 - targetPage, layoutRows\)\s*\} else if \(maxRows < layoutRows\) \{[\s\S]*clearOverflowRows\(rv, 1 - targetPage, maxRows, layoutRows\)\s*\}\s*rv\.setDisplayedChild\(R\.id\.snipt_w_flipper, targetPage\)/
  );
});

test('widget row tap forwards threadId end-to-end through Kotlin and Rust Compose model', () => {
  const widgets = kt('SniptWidgets');
  const plugin = kt('TelephonyPlugin');
  const models = readFileSync(new URL('../../src/models.rs', import.meta.url), 'utf8');
  assert.match(widgets, /if \(threadId > 0L\) i\.putExtra\(EXTRA_THREAD, threadId\)/);
  assert.match(plugin, /val tid = intent\.getLongExtra\(SniptWidgets\.EXTRA_THREAD, -1L\)/);
  assert.match(plugin, /if \(threadId != null && threadId > 0L\) out\.put\("threadId", threadId\)/);
  assert.match(models, /#\[serde\(rename_all = "camelCase"\)\]\s*pub struct Compose \{[\s\S]*pub thread_id: Option<i64>/);
});
