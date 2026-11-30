// The first sync must not change what Android did before the settings screen existed.
// Run: npx tsx --test src/api/messagingPreferences.test.ts
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { DEFAULT_PREFERENCES } from './messagingPreferences';

const prefs = readFileSync(
  new URL('../../plugins/tauri-plugin-telephony/android/src/main/java/app/snipt/telephony/NotificationPrefs.kt', import.meta.url),
  'utf8',
);

test('SMS and MMS defaults equal the 1.1.3 behaviour', () => {
  assert.equal(DEFAULT_PREFERENCES['messaging.sms.deliveryReports'], true);
  assert.equal(DEFAULT_PREFERENCES['messaging.mms.autoDownload'], true);
  assert.equal(DEFAULT_PREFERENCES['messaging.mms.maxSizeKb'], 8192);
  assert.equal(DEFAULT_PREFERENCES['messaging.groupMms'], true);
});

test('the native side defaults to the same values', () => {
  // delivery reports, group MMS and automatic download are on unless the user turned them off
  assert.match(prefs, /else -> true/);
  // the MMS limit is 8 MB (8192 KB) unless the user set one
  assert.match(prefs, /MMS_MAX_SIZE, 8_192\) \* 1024/);
});
