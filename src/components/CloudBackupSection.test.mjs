import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { AmbiguousTradeSourceError } from '../api/core.ts';
import {
  CloudBackupSection,
  formatAmbiguousTradeMessage,
  INITIAL_RESTORE_UI_STATE,
  RestoreStatusPanels,
  restoreUiReducer,
} from './CloudBackupSection.tsx';

test('CloudBackupSection has no chooser, no delete path, and uses single abortRestoreAttempt on cleanup/cancel', () => {
  const src = readFileSync(new URL('./CloudBackupSection.tsx', import.meta.url), 'utf8');
  const manualVaultSrc = readFileSync(new URL('../api/manualVault.ts', import.meta.url), 'utf8');

  assert.ok(src.includes('needsUnlock'), 'must check needsUnlock');
  assert.ok(src.includes('unlockAndResumeRestore('), 'must call unlockAndResumeRestore');
  assert.ok(src.includes('backupRestoreResume(false)'), 'must call backupRestoreResume(false) on cancel/unmount');
  assert.ok(src.includes('abortRestoreAttempt('), 'must abort native restore attempt on cancel/unmount');
  assert.doesNotMatch(src, /cancelRestoreAttempt/, 'must not call old cancelRestoreAttempt');
  assert.ok(src.includes('AmbiguousTradeSourceError'), 'must handle AmbiguousTradeSourceError');

  // Cleanup and Cancel button must call only abortRestoreAttempt (no separate lockNativeVault); visibilitychange keeps lockNativeVault.
  const clearBody = src.slice(src.indexOf('const clearRestoreSession'), src.indexOf('const onVisibility'));
  assert.ok(clearBody.includes('abortRestoreAttempt('), 'cleanup must call abortRestoreAttempt');
  assert.ok(!clearBody.includes('lockNativeVault('), 'cleanup must not call lockNativeVault separately');

  const visBody = src.slice(src.indexOf('const onVisibility'), src.indexOf("document.addEventListener('visibilitychange'"));
  assert.ok(visBody.includes('lockNativeVault('), 'visibilitychange must still call lockNativeVault');

  const cancelBody = src.slice(src.indexOf('const handleVaultRestoreCancel'), src.indexOf('const handleFileSelected'));
  assert.ok(cancelBody.includes('abortRestoreAttempt('), 'Cancel button must call abortRestoreAttempt');
  assert.ok(!cancelBody.includes('lockNativeVault('), 'Cancel button must not call lockNativeVault separately');

  assert.doesNotMatch(
    src,
    /DuplicateCandidateChooser|deleteDuplicateCandidate|deleteMessages|restoreDeleteCandidate|vaultSessionOpen|vault-locked|duplicateChoice|confirmDelete/,
    'restore screen must have no chooser, no delete command, and no vault session polling/listener',
  );
  assert.doesNotMatch(
    manualVaultSrc,
    /deleteDuplicateCandidate|deleteMessages|restoreDeleteCandidate|keepUnlocked/,
    'manualVault must have no delete path or kept-open session',
  );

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
  assert.doesNotMatch(html, /Delete/);
});

test('ambiguity error clears held restore panel, renders count + day only without vault content, and clears on new attempt', () => {
  const renderPanels = (state, onOpenVault) => renderToStaticMarkup(createElement(RestoreStatusPanels, {
    state,
    vaultPin: '',
    onChangeVaultPin() {},
    onConfirmUnlock() {},
    onCancelRestore() {},
    onOpenVault,
  }));

  // Simulate held unlock panel, then ambiguity error arrives.
  let state = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'NEEDS_UNLOCK',
    name: 'backup.mysms.enc',
    mode: 'pin',
  });
  assert.ok(state.vaultRestore);

  const err = new AmbiguousTradeSourceError(
    'This backup matches 2 copies of a vaulted message from 12 Nov. Open the Vault, delete the copy you don\'t want, then restore again.',
    2,
    '12 Nov',
    0,
    2,
  );
  state = restoreUiReducer(state, {
    type: 'SET_ERROR',
    message: formatAmbiguousTradeMessage(err.count, err.day, err.ordinary, err.vaulted),
    showOpenVault: err.vaulted > 0,
    clearPanel: true,
  });

  assert.equal(state.vaultRestore, null);
  assert.equal(state.showOpenVault, true);
  assert.equal(
    state.errorMessage,
    'This backup matches 2 copies of a vaulted message from 12 Nov. Open the Vault, delete the copy you don\'t want, then restore again.',
  );

  const htmlWithOpenVault = renderPanels(state, () => {});
  assert.match(htmlWithOpenVault, /2 copies of a vaulted message from 12 Nov/);
  assert.match(htmlWithOpenVault, /Open Vault/);
  assert.doesNotMatch(htmlWithOpenVault, /AX-SECRET-T|Secret vaulted preview|Thread #|Delete/);
  assert.doesNotMatch(htmlWithOpenVault, /Unlock Vault/);

  const htmlWithoutOpenVault = renderPanels(state);
  assert.match(htmlWithoutOpenVault, /2 copies of a vaulted message from 12 Nov/);
  assert.doesNotMatch(htmlWithoutOpenVault, /Open Vault/);

  // New attempt clears old error and Open Vault action.
  const nextAttempt = restoreUiReducer(state, { type: 'START_OP', clearPanel: true });
  assert.equal(nextAttempt.errorMessage, null);
  assert.equal(nextAttempt.showOpenVault, false);
  assert.equal(nextAttempt.vaultRestore, null);
  assert.equal(nextAttempt.busy, true);
  assert.equal(renderPanels(nextAttempt, () => {}), '');

  // Typing passphrase (SET_ERROR null) also clears old error and Open Vault action.
  const clearedByInput = restoreUiReducer(state, { type: 'SET_ERROR', message: null });
  assert.equal(clearedByInput.errorMessage, null);
  assert.equal(clearedByInput.showOpenVault, false);

  // Ordinary duplicate message wording omits Vault and hides Open Vault button.
  const ordinaryErr = new AmbiguousTradeSourceError(
    formatAmbiguousTradeMessage(2, '12 Nov', 2, 0),
    2,
    '12 Nov',
    2,
    0,
  );
  const ordinaryState = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'SET_ERROR',
    message: formatAmbiguousTradeMessage(ordinaryErr.count, ordinaryErr.day, ordinaryErr.ordinary, ordinaryErr.vaulted),
    showOpenVault: ordinaryErr.vaulted > 0,
    clearPanel: true,
  });
  assert.equal(
    ordinaryState.errorMessage,
    'This backup matches 2 copies of a message from 12 Nov. Open that conversation, delete the copy you don\'t want, then restore again.',
  );
  assert.equal(ordinaryState.showOpenVault, false);
  const ordinaryHtml = renderPanels(ordinaryState, () => {});
  assert.match(ordinaryHtml, /Open that conversation, delete the copy you don&#x27;t want, then restore again\./);
  assert.doesNotMatch(ordinaryHtml, /Open Vault|vaulted/);

  // Mixed duplicate message wording lists chat + Vault counts and shows Open Vault button.
  const mixedErr = new AmbiguousTradeSourceError(
    formatAmbiguousTradeMessage(3, '12 Nov', 2, 1),
    3,
    '12 Nov',
    2,
    1,
  );
  const mixedState = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'SET_ERROR',
    message: formatAmbiguousTradeMessage(mixedErr.count, mixedErr.day, mixedErr.ordinary, mixedErr.vaulted),
    showOpenVault: mixedErr.vaulted > 0,
    clearPanel: true,
  });
  assert.equal(
    mixedState.errorMessage,
    'This backup matches 3 copies of a message from 12 Nov: 2 in your chats and 1 in the Vault. Delete the copy you don\'t want there, then restore again.',
  );
  assert.equal(mixedState.showOpenVault, true);
  const mixedHtml = renderPanels(mixedState, () => {});
  assert.match(mixedHtml, /3 copies of a message from 12 Nov: 2 in your chats and 1 in the Vault\. Delete the copy you don&#x27;t want there, then restore again\./);
  assert.match(mixedHtml, /Open Vault/);
  assert.doesNotMatch(mixedHtml, /AX-SECRET-T|Secret vaulted preview|Thread #|Delete the copy.*\bDelete\b/);
});
