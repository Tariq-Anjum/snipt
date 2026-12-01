import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const kt = (file) =>
  readFileSync(new URL(`../src/main/java/app/snipt/telephony/${file}.kt`, import.meta.url), 'utf8');

test('MessageVault locks on pause and calls NativeCore.closeVaultSession without any restore bypass', () => {
  const vault = kt('MessageVault');
  const plugin = kt('TelephonyPlugin');

  assert.match(vault, /fun pause\(\)\s*\{[\s\S]*?\block\(\)/);
  assert.match(vault, /fun lock\([^)]*\)\s*\{[\s\S]*?NativeCore\.closeVaultSession\(/);
  assert.match(plugin, /override fun onPause\([^)]*\)\s*\{[\s\S]*?vault\.pause\(\)/);
  const pauseBody = vault.slice(vault.indexOf('fun pause('), vault.indexOf('fun resume('));
  assert.doesNotMatch(pauseBody, /restore/i);
});

test('MessageVault checks restore attempt atomically before installing key and zeroizes on cancel', () => {
  const vault = kt('MessageVault');
  const plugin = kt('TelephonyPlugin');

  assert.match(vault, /fun beginRestoreAttempt\(\): Long = synchronized\(attemptLock\)/);
  assert.match(vault, /fun cancelRestoreAttempt\(attemptId: Long\?\)[\s\S]*restoreAttemptCancelled = true[\s\S]*lock\(waitForCore = true\)/);
  assert.match(vault, /private fun install\(key: ByteArray, attemptId: Long\? = null\): Boolean[\s\S]*synchronized\(attemptLock\)[\s\S]*isAttemptActiveLocked\(attemptId\)[\s\S]*NativeCore\.openVaultSession/);
  assert.match(vault, /try\s*\{\s*install\(key, attemptId\)\s*\}\s*finally\s*\{\s*key\.fill\(0\)\s*\}/);
  assert.match(vault, /if \(!install\(key, attemptId\)\) return failure\(/);
  assert.match(plugin, /fun vaultRestoreBegin\(invoke: Invoke\)/);
  assert.match(plugin, /fun vaultRestoreCancel\(invoke: Invoke\)/);
  assert.match(plugin, /vault\.biometric\(args\.reason, args\.configure, args\.attemptId\)/);
  assert.match(plugin, /vault\.pin\(pin, args\.configure, args\.attemptId\)/);
});
