import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  CloudBackupSection,
  DELETED_CHOOSE_AGAIN,
  DuplicateCandidateChooser,
  INITIAL_RESTORE_UI_STATE,
  RestoreStatusPanels,
  restoreUiReducer,
  VAULT_LOCKED_CONTINUE,
} from './CloudBackupSection.tsx';

const SAMPLE_CANDIDATES = [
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

test('CloudBackupSection queries native session, subscribes to lock events, and has no retry/ignore-lock path', () => {
  const src = readFileSync(new URL('./CloudBackupSection.tsx', import.meta.url), 'utf8');
  const manualVaultSrc = readFileSync(new URL('../api/manualVault.ts', import.meta.url), 'utf8');
  assert.ok(src.includes('needsUnlock'), 'must check needsUnlock');
  assert.ok(src.includes('unlockAndResumeRestore('), 'must call unlockAndResumeRestore');
  assert.ok(src.includes('backupRestoreResume(false)'), 'must call backupRestoreResume(false) on cancel/unmount');
  assert.ok(src.includes('AmbiguousTradeSourceError'), 'must handle AmbiguousTradeSourceError');
  assert.ok(src.includes('deleteDuplicateCandidate('), 'must use deleteDuplicateCandidate');
  assert.ok(src.includes('vaultSessionOpen('), 'must query native vault session status');
  assert.ok(src.includes("'vault-locked'"), 'must subscribe to native vault-locked event');
  assert.doesNotMatch(src, /restoreUnlockedRef|\bunlocked\s*:|retryingRef|deleteDuplicateAndRetry/, 'chooser must derive solely from native session state with no retry-in-flight or lock bypass');
  assert.doesNotMatch(manualVaultSrc, /restoreDeleteCandidate|deleteDuplicateAndRetry/, 'no delete-and-retry machinery');
  const cancelIdxMv = manualVaultSrc.indexOf('await deps.cancelRestore()');
  const delIdxMv = manualVaultSrc.indexOf('await deps.deleteMessages(');
  assert.ok(cancelIdxMv > 0 && delIdxMv > cancelIdxMv, 'manualVault must cancel held restore before deleteMessages');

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

test('DuplicateCandidateChooser renders vaulted details only when native sessionOpen is true', () => {
  const lockedHtml = renderToStaticMarkup(createElement(DuplicateCandidateChooser, {
    candidates: SAMPLE_CANDIDATES,
    sessionOpen: false,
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

  const unlockedHtml = renderToStaticMarkup(createElement(DuplicateCandidateChooser, {
    candidates: SAMPLE_CANDIDATES,
    sessionOpen: true,
    busy: false,
    confirmDelete: SAMPLE_CANDIDATES[1],
    onRequestDelete() {},
    onConfirmDelete() {},
    onCancelDelete() {},
    onCancelRestore() {},
  }));
  assert.match(unlockedHtml, /AX-SECRET-T/);
  assert.match(unlockedHtml, /Secret vaulted preview/);
  assert.match(unlockedHtml, /role="alertdialog"/);
  assert.match(unlockedHtml, /Delete duplicate message in Thread #8\?/);
  assert.match(unlockedHtml, /Delete message/);
  assert.match(unlockedHtml, /Keep both/);
});

test('simulated lock event and delete paths clear previews from state and rendered output', () => {
  const renderPanels = (state) => renderToStaticMarkup(createElement(RestoreStatusPanels, {
    state,
    vaultPin: '',
    onChangeVaultPin() {},
    onConfirmUnlock() {},
    onCancelRestore() {},
    onRequestDelete() {},
    onConfirmDelete() {},
    onCancelDelete() {},
  }));

  // 1. Native query reports session open -> chooser renders vaulted sender and preview.
  let state = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'AMBIGUOUS_TRADE_SOURCE',
    candidates: SAMPLE_CANDIDATES,
    message: 'Ambiguous match',
    sessionOpen: true,
    fromUnlocked: true,
  });
  state = restoreUiReducer(state, { type: 'REQUEST_DELETE', candidate: SAMPLE_CANDIDATES[1] });
  const openHtml = renderPanels(state);
  assert.match(openHtml, /AX-SECRET-T/);
  assert.match(openHtml, /Secret vaulted preview/);
  assert.equal(state.duplicateChoice?.candidates.length, 2);
  assert.ok(state.confirmDelete);

  // 2. Simulated vault-locked event -> previews cleared from React state and rendered output, chooser closed.
  state = restoreUiReducer(state, { type: 'VAULT_LOCKED' });
  assert.equal(state.duplicateChoice, null);
  assert.equal(state.confirmDelete, null);
  assert.equal(state.sessionOpen, false);
  assert.equal(state.errorMessage, VAULT_LOCKED_CONTINUE);
  const lockedHtml = renderPanels(state);
  assert.doesNotMatch(lockedHtml, /AX-SECRET-T/);
  assert.doesNotMatch(lockedHtml, /Secret vaulted preview/);
  assert.doesNotMatch(lockedHtml, /Choose a duplicate message to delete/);
  assert.match(lockedHtml, /Vault locked — unlock to continue/);

  // 3. Confirm delete clears chooser/previews immediately and shows two-step prompt on completion.
  let delState = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'AMBIGUOUS_TRADE_SOURCE',
    candidates: SAMPLE_CANDIDATES,
    message: 'Ambiguous match',
    sessionOpen: true,
    fromUnlocked: true,
  });
  delState = restoreUiReducer(delState, { type: 'CONFIRM_DELETE_START' });
  assert.equal(delState.duplicateChoice, null);
  assert.equal(delState.confirmDelete, null);
  assert.equal(delState.sessionOpen, false);
  assert.equal(delState.busy, true);
  const inFlightHtml = renderPanels(delState);
  assert.doesNotMatch(inFlightHtml, /AX-SECRET-T/);
  assert.doesNotMatch(inFlightHtml, /Secret vaulted preview/);

  delState = restoreUiReducer(delState, { type: 'SET_STATUS', message: DELETED_CHOOSE_AGAIN });
  delState = restoreUiReducer(delState, { type: 'SET_BUSY', busy: false });
  assert.equal(delState.statusMessage, 'Deleted. Tap Restore and choose the backup again.');
  assert.match(renderPanels(delState), /Deleted\. Tap Restore and choose the backup again\./);

  // 4. Delete error path leaves chooser/previews closed and renders the error.
  let errState = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'AMBIGUOUS_TRADE_SOURCE',
    candidates: SAMPLE_CANDIDATES,
    message: 'Ambiguous match',
    sessionOpen: true,
    fromUnlocked: true,
  });
  errState = restoreUiReducer(errState, { type: 'CONFIRM_DELETE_START' });
  errState = restoreUiReducer(errState, { type: 'SET_ERROR', message: 'Delete failed' });
  const errHtml = renderPanels(errState);
  assert.doesNotMatch(errHtml, /AX-SECRET-T/);
  assert.doesNotMatch(errHtml, /Secret vaulted preview/);
  assert.match(errHtml, /Delete failed/);

  // 5. If native session already closed before unlocked ambiguity opens chooser, stay closed.
  const staleState = restoreUiReducer(INITIAL_RESTORE_UI_STATE, {
    type: 'AMBIGUOUS_TRADE_SOURCE',
    candidates: SAMPLE_CANDIDATES,
    message: 'Ambiguous match',
    sessionOpen: false,
    fromUnlocked: true,
  });
  assert.equal(staleState.duplicateChoice, null);
  assert.equal(staleState.errorMessage, VAULT_LOCKED_CONTINUE);
});
