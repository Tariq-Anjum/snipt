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
  assert.doesNotMatch(vault, /restore/i);
});
