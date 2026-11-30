import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const native = (file) => readFileSync(
  new URL(`../src/main/java/app/snipt/telephony/${file}.kt`, import.meta.url),
  'utf8',
);

test('actions and reply callbacks keep the notification identity of the selected message', () => {
  const notifier = native('Notifier');
  const actions = native('NotificationActionReceiver');
  assert.match(notifier, /val tag = msgId\.toString\(\)/);
  assert.match(notifier, /\.putExtra\(EXTRA_NOTIF_TAG, tag\)/);
  assert.match(notifier, /notify\(tag, notifId, b\.build\(\)\)/);
  assert.match(notifier, /cancel\(tag, notifId\)/);
  assert.match(actions, /getStringExtra\(Notifier\.EXTRA_NOTIF_TAG\)/);
  // stale action and Delete cancel their own notification; Mark as read cancels the messages it marked
  assert.equal([...actions.matchAll(/Notifier\.cancel\(ctx, notifId, tag\)/g)].length, 2);
  assert.match(actions, /SmsSender\.Reply\(notifId, tag, title, text\)/);
  assert.match(native('SmsStatusReceiver'), /getStringExtra\(SmsSender\.EXTRA_REPLY_TAG\)/);
});

test('a core error keeps actions available for retry', () => {
  const actions = native('NotificationActionReceiver');
  assert.match(actions, /if \(result == null\) \{\s*toast\(ctx, R\.string\.snipt_action_failed\)\s*return\s*\}/);
  assert.match(actions, /if \(result == "null"\) null else JSONObject\(result\)/);
});

test('Mark as read covers the conversation up to the notified message and cancels only the notifications it marked', () => {
  const actions = native('NotificationActionReceiver');
  const notifier = native('Notifier');
  assert.match(actions, /val read = markThreadRead\(ctx, msgId\)\s*if \(read != null\) \{\s*Notifier\.cancelMessages\(ctx, threadId, read \+ msgId\)/);
  assert.doesNotMatch(actions, /cancelThreads/);
  assert.match(actions, /ids\.add\(t\.getLong\("msgId"\)\)/);
  assert.match(actions, /return if \(ok && NativeCore\.markRead\(msgId\)\) ids else null/);
  assert.match(actions, /NativeCore\.readTargets\(msgId\)/);
  assert.match(actions, /ProviderSync\.markRead\(ctx, sms, false[\s\S]*ProviderSync\.markRead\(ctx, mms, true/);
  // Delete stays single-message
  assert.match(actions, /ACTION_DELETE -> \{[\s\S]*?ProviderSync\.delete\(ctx, listOf\(row\.id\)/);
  assert.match(notifier, /fun cancelThreads\(ctx: Context, threadIds: List<Long>\): Boolean/);
  assert.match(notifier, /n\.notification\.group in groups/);
  // newer unread messages keep their notification; the group summary is refreshed or dropped
  assert.match(notifier, /fun cancelMessages\(ctx: Context, threadId: Long, msgIds: Set<Long>\)[\s\S]*msg in msgIds[\s\S]*updateSummary\(ctx, manager, group, id\)/);
});

test('a conversation moved into the vault loses its notifications and widget previews at once, and a failure is reported', () => {
  const plugin = native('TelephonyPlugin');
  assert.match(plugin, /fun cancelNotifications\(invoke: Invoke\)[\s\S]*Notifier\.cancelThreads[\s\S]*!a\.vaulted \|\| SniptWidgets\.clearPreviews[\s\S]*put\("ok", ok\)/);
  assert.doesNotMatch(plugin, /fun cancelNotifications[\s\S]{0,400}put\("ok", true\)/);
  const widgets = native('SniptWidgets');
  assert.match(widgets, /fun clearPreviews\(ctx: Context\): Boolean[\s\S]*snap\.remove\("latest"\)[\s\S]*val written = [^\n]*\.commit\(\)[\s\S]*refreshAll\(ctx, snap\)[\s\S]*return written/);
});

test('the PIN wait keeps only the remaining time and restarts it after a suspected reboot', () => {
  const vault = native('MessageVault');
  const backoff = native('PinBackoff');
  assert.match(vault, /putLong\("remaining", delay\)[\s\S]*putLong\("lastElapsed"[\s\S]*putLong\("lastWall"/);
  assert.match(vault, /PinBackoff\.observe\(/);
  assert.match(backoff, /nowElapsed < prev\.elapsed/);
  assert.match(backoff, /if \(nowBoot >= 0\) prev\.boot != nowBoot[\s\S]*abs\(\(nowWall - prev\.wall\) - \(nowElapsed - prev\.elapsed\)\) > CLOCK_TOLERANCE_MS/);
  assert.match(backoff, /val passed = if \(rebooted\) 0L else nowElapsed - prev\.elapsed/);
});

test('vault reset on a phone with no screen lock needs the vault PIN before the dialog and before anything is revealed', () => {
  const plugin = native('TelephonyPlugin');
  const vault = native('MessageVault');
  assert.match(plugin, /vault\.resetBlocked\(pin\)\?\.let \{[\s\S]*invoke\.resolve\(it\)[\s\S]*return[\s\S]*AlertDialog/);
  assert.match(vault, /fun resetBlocked\(pin: CharArray\): JSObject\?[\s\S]*vault_lock_required[\s\S]*vault_pin_required/);
  assert.match(vault, /else if \(!deviceSecured\(\)\) \{[\s\S]*resetBlocked\(pin\)[\s\S]*val checked = pin\(pin, false\)[\s\S]*finishReset\(\)/);
  assert.doesNotMatch(vault, /else if \(!deviceSecured\(\)\) \{\s*done\(finishReset\(\)\)/);
});
