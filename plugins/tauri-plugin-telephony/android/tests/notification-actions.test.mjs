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
  assert.equal([...actions.matchAll(/Notifier\.cancel\(ctx, notifId, tag\)/g)].length, 3);
  assert.match(actions, /SmsSender\.Reply\(notifId, tag, title, text\)/);
  assert.match(native('SmsStatusReceiver'), /getStringExtra\(SmsSender\.EXTRA_REPLY_TAG\)/);
});

test('a core error keeps actions available for retry', () => {
  const actions = native('NotificationActionReceiver');
  assert.match(actions, /if \(result == null\) \{\s*toast\(ctx, R\.string\.snipt_action_failed\)\s*return\s*\}/);
  assert.match(actions, /if \(result == "null"\) null else JSONObject\(result\)/);
});
