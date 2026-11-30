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
  // stale action and Delete cancel their own notification; Mark as read clears the conversation's
  assert.equal([...actions.matchAll(/Notifier\.cancel\(ctx, notifId, tag\)/g)].length, 2);
  assert.match(actions, /SmsSender\.Reply\(notifId, tag, title, text\)/);
  assert.match(native('SmsStatusReceiver'), /getStringExtra\(SmsSender\.EXTRA_REPLY_TAG\)/);
});

test('a core error keeps actions available for retry', () => {
  const actions = native('NotificationActionReceiver');
  assert.match(actions, /if \(result == null\) \{\s*toast\(ctx, R\.string\.snipt_action_failed\)\s*return\s*\}/);
  assert.match(actions, /if \(result == "null"\) null else JSONObject\(result\)/);
});

test('Mark as read covers the conversation up to the notified message and clears its notifications', () => {
  const actions = native('NotificationActionReceiver');
  const notifier = native('Notifier');
  assert.match(actions, /Notifier\.ACTION_MARK_READ -> \{\s*if \(markThreadRead\(ctx, msgId\)\) \{\s*Notifier\.cancelThreads\(ctx, listOf\(threadId\)\)/);
  assert.match(actions, /NativeCore\.readTargets\(msgId\)/);
  assert.match(actions, /ProviderSync\.markRead\(ctx, sms, false[\s\S]*ProviderSync\.markRead\(ctx, mms, true/);
  assert.match(actions, /return ok && NativeCore\.markRead\(msgId\)/);
  // Delete stays single-message
  assert.match(actions, /ACTION_DELETE -> \{[\s\S]*?ProviderSync\.delete\(ctx, listOf\(row\.id\)/);
  assert.match(notifier, /fun cancelThreads\(ctx: Context, threadIds: List<Long>\)/);
  assert.match(notifier, /n\.notification\.group in groups/);
});

test('a conversation moved into the vault loses its notifications and widget previews at once', () => {
  const plugin = native('TelephonyPlugin');
  assert.match(plugin, /fun cancelNotifications\(invoke: Invoke\)[\s\S]*Notifier\.cancelThreads[\s\S]*if \(a\.vaulted\) SniptWidgets\.clearPreviews/);
  assert.match(native('SniptWidgets'), /fun clearPreviews[\s\S]*snap\.remove\("latest"\)[\s\S]*\.commit\(\)/);
});

test('vault reset on a phone with no screen lock needs the vault PIN before the dialog and before anything is revealed', () => {
  const plugin = native('TelephonyPlugin');
  const vault = native('MessageVault');
  assert.match(plugin, /vault\.resetBlocked\(pin\)\?\.let \{[\s\S]*invoke\.resolve\(it\)[\s\S]*return[\s\S]*AlertDialog/);
  assert.match(vault, /fun resetBlocked\(pin: CharArray\): JSObject\?[\s\S]*vault_lock_required[\s\S]*vault_pin_required/);
  assert.match(vault, /else if \(!deviceSecured\(\)\) \{[\s\S]*resetBlocked\(pin\)[\s\S]*val checked = pin\(pin, false\)[\s\S]*finishReset\(\)/);
  assert.doesNotMatch(vault, /else if \(!deviceSecured\(\)\) \{\s*done\(finishReset\(\)\)/);
});
