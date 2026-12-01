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

test('MessageVault aborts restore attempt before locking on one thread and refuses late auth', () => {
  const vault = kt('MessageVault');
  const plugin = kt('TelephonyPlugin');

  assert.match(vault, /fun beginRestoreAttempt\(\): Long = synchronized\(attemptLock\)/);
  const abortStart = vault.indexOf('fun abortRestoreAttempt(attemptId: Long?)');
  const abortEnd = vault.indexOf('private fun isAttemptActiveLocked', abortStart);
  assert.ok(abortStart >= 0 && abortEnd > abortStart, 'abortRestoreAttempt must exist');
  const abortBody = vault.slice(abortStart, abortEnd);
  const syncIdx = abortBody.indexOf('synchronized(attemptLock)');
  const cancelFlagIdx = abortBody.indexOf('restoreAttemptCancelled = true');
  const signalIdx = abortBody.indexOf('signal?.cancel()');
  const pendingIdx = abortBody.indexOf('cancelPending?.invoke()');
  const lockIdx = abortBody.indexOf('lock(waitForCore = true)');
  assert.ok(syncIdx > 0 && cancelFlagIdx > syncIdx, 'must mark cancelled under attemptLock');
  assert.ok(signalIdx > cancelFlagIdx && pendingIdx > signalIdx, 'must invoke captured cancels after recording cancellation');
  assert.ok(lockIdx > pendingIdx, 'must lock(waitForCore = true) after cancellation in the same call');

  assert.match(vault, /private fun install\(key: ByteArray, attemptId: Long\? = null\): Boolean[\s\S]*synchronized\(attemptLock\)[\s\S]*isAttemptActiveLocked\(attemptId\)[\s\S]*NativeCore\.openVaultSession/);
  assert.match(vault, /try\s*\{\s*install\(key, attemptId\)\s*\}\s*finally\s*\{\s*key\.fill\(0\)\s*\}/);
  assert.match(vault, /if \(!install\(key, attemptId\)\) return failure\(/);
  assert.match(plugin, /fun vaultRestoreBegin\(invoke: Invoke\)/);
  assert.match(plugin, /fun vaultRestoreAbort\(invoke: Invoke\)[\s\S]*Thread\s*\{[\s\S]*vault\.abortRestoreAttempt\(args\.attemptId\)[\s\S]*invoke\.resolve/);
  assert.doesNotMatch(plugin, /vaultRestoreCancel/);
  assert.match(plugin, /vault\.biometric\(args\.reason, args\.configure, args\.attemptId\)/);
  assert.match(plugin, /vault\.pin\(pin, args\.configure, args\.attemptId\)/);
});
