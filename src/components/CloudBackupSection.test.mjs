import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { CloudBackupSection, DuplicateCandidateChooser } from './CloudBackupSection.tsx';

test('CloudBackupSection handles needsUnlock before cancelled and releases held restore on cancel/unmount', () => {
  const src = readFileSync(new URL('./CloudBackupSection.tsx', import.meta.url), 'utf8');
  assert.ok(src.includes('needsUnlock'), 'must check needsUnlock');
  assert.ok(src.includes('unlockAndResumeRestore('), 'must call unlockAndResumeRestore');
  assert.ok(src.includes('backupRestoreResume(false)'), 'must call backupRestoreResume(false) on cancel/unmount');
  assert.ok(src.includes('AmbiguousTradeSourceError'), 'must handle AmbiguousTradeSourceError');
  assert.ok(src.includes('deleteDuplicateAndRetry('), 'must use deleteDuplicateAndRetry');

  const fnStart = src.indexOf('const handleRestoreNative');
  const fnBody = src.slice(fnStart, src.indexOf('const handleVaultRestoreConfirm'));
  const needsIdx = fnBody.indexOf('r.needsUnlock');
  const cancelIdx = fnBody.indexOf('r.cancelled');
  assert.ok(needsIdx > 0 && cancelIdx > needsIdx, 'needsUnlock check must come before cancelled branch');

  const html = renderToStaticMarkup(createElement(CloudBackupSection, {
    preferredProvider: 'google_drive',
    onChangeProvider() {},
    lastBackupAtMs: null,
    onBackupSuccess() {},
    onRestored() {},
    readOnly: false,
    nativePicker: true,
  }));
  assert.ok(!html.includes('Unlock and restore'), 'unlock panel must not render initially');
});

test('DuplicateCandidateChooser renders candidate details only when unlocked for vault rows and shows confirm dialog', () => {
  const candidates = [
    {
      messageId: 10,
      threadId: 7,
      sender: 'AX-ZERDHA-T',
      timestampMs: 1_795_336_200_000,
      preview: 'Plain copy body',
      attachmentCount: 1,
      vaulted: false,
    },
    {
      messageId: 20,
      threadId: 8,
      sender: 'AX-SECRET-T',
      timestampMs: 1_795_336_200_000,
      preview: 'Secret vaulted preview',
      attachmentCount: 2,
      vaulted: true,
    },
  ];

  // Locked: vaulted sender and preview must stay hidden
  const lockedHtml = renderToStaticMarkup(createElement(DuplicateCandidateChooser, {
    candidates,
    unlocked: false,
    busy: false,
    confirmDelete: null,
    onRequestDelete() {},
    onConfirmDelete() {},
    onCancelDelete() {},
    onCancelRestore() {},
  }));
  assert.match(lockedHtml, /Thread #7/);
  assert.match(lockedHtml, /Plain copy body/);
  assert.match(lockedHtml, /1 attachment/);
  assert.match(lockedHtml, /Thread #8/);
  assert.match(lockedHtml, /2 attachments/);
  assert.match(lockedHtml, /Vault message/);
  assert.doesNotMatch(lockedHtml, /AX-SECRET-T/);
  assert.doesNotMatch(lockedHtml, /Secret vaulted preview/);

  // Unlocked: shows vaulted details and renders confirm dialog when a candidate is picked
  const unlockedHtml = renderToStaticMarkup(createElement(DuplicateCandidateChooser, {
    candidates,
    unlocked: true,
    busy: false,
    confirmDelete: candidates[1],
    onRequestDelete() {},
    onConfirmDelete() {},
    onCancelDelete() {},
    onCancelRestore() {},
  }));
  assert.match(unlockedHtml, /AX-SECRET-T/);
  assert.match(unlockedHtml, /Secret vaulted preview/);
  assert.match(unlockedHtml, /role="alertdialog"/);
  assert.match(unlockedHtml, /Delete duplicate message in Thread #8\?/);
  assert.match(unlockedHtml, /Delete and retry restore/);
  assert.match(unlockedHtml, /Keep both/);
});
