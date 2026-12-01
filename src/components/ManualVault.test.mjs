import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { ManualVault, VaultConversationCard } from './ManualVault.tsx';
import { FloatingStatusStack, InboxDeleteBanner, companionDeleteNotice } from './InboxActions.tsx';
import { ConfirmDefaultSmsModal } from './SettingsSheet.tsx';

test('VaultConversationCard shows message dates and per-message delete using deleteMessages when unlocked', () => {
  const src = readFileSync(new URL('./ManualVault.tsx', import.meta.url), 'utf8');
  assert.match(src, /deleteMessages\(\[messageId\]\)/);

  const html = renderToStaticMarkup(createElement(VaultConversationCard, {
    entry: {
      id: 8,
      title: 'Broker',
      address: 'AX-ZERDHA-T',
      messages: [
        { id: 20, body: 'Trade executed', timestampMs: 1_795_336_200_000, outgoing: false, attachments: [] },
      ],
    },
    busy: false,
    onOpenSms() {},
    onDeleteMessage() {},
    onRemove() {},
  }));
  assert.match(html, /Trade executed/);
  assert.match(html, /22 Nov/);
  assert.match(html, /aria-label="Delete message 20"/);
});

test('ManualVault shows the companion notice and Make Snipt default button only when not default on Android', () => {
  const renderVault = (platform, defaultSmsRole) => renderToStaticMarkup(createElement(ManualVault, {
    platform,
    defaultSmsRole,
    lock: 'pin',
    pending: [],
    onChanged() {},
    onMoving() {},
    onLocked() {},
    onSettings() {},
    onBack() {},
    onRequestRole() {},
  }));

  const companionHtml = renderVault('android', false);
  const noticePattern = /The Vault hides conversations inside Snipt only\. Your phone still keeps its own copy of these messages, which your main texting app \(and Google Messages chat\/RCS\) can show\. Deleting here removes only Snipt&#x27;s copy while Snipt isn&#x27;t your default SMS app\. Make Snipt your default SMS app to also delete the phone&#x27;s SMS\/MMS copy when you delete a message\./g;
  assert.equal(companionHtml.match(noticePattern)?.length, 1);
  assert.match(companionHtml, />Make Snipt default<\/button>/);

  for (const [platform, defaultSmsRole] of [
    ['android', true],
    ['linux', false],
    ['web', false],
    ['pending', false],
  ]) {
    const html = renderVault(platform, defaultSmsRole);
    assert.doesNotMatch(html, /The Vault hides conversations inside Snipt only/);
    assert.doesNotMatch(html, /Make Snipt default/);
  }
});

test('Make Snipt default reuses the shared RCS warning confirmation modal from Settings', () => {
  const modalHtml = renderToStaticMarkup(createElement(ConfirmDefaultSmsModal, {
    platform: 'android',
    onCancel() {},
    onOpenNotifications() {},
    onConfirm() {},
  }));
  assert.match(modalHtml, /aria-label="RCS Warning"/);
  assert.match(modalHtml, /RCS chats will be turned off/);
  assert.match(modalHtml, /Keep Companion Mode \(RCS On\)/);
  assert.match(modalHtml, />Google Messages notifications<\/button>/);
  assert.match(modalHtml, /Turn Off RCS &amp; Set Default/);

  const nonAndroidModal = renderToStaticMarkup(createElement(ConfirmDefaultSmsModal, {
    platform: 'web',
    onCancel() {},
    onOpenNotifications() {},
    onConfirm() {},
  }));
  assert.doesNotMatch(nonAndroidModal, />Google Messages notifications<\/button>/);

  const appSrc = readFileSync(new URL('../App.tsx', import.meta.url), 'utf8');
  const vaultSrc = readFileSync(new URL('./ManualVault.tsx', import.meta.url), 'utf8');
  const settingsSrc = readFileSync(new URL('./SettingsSheet.tsx', import.meta.url), 'utf8');

  assert.match(appSrc, /<ManualVault[\s\S]*defaultSmsRole=\{caps\.defaultSmsRole\}[\s\S]*onRequestRole=\{openDefaultSmsConfirm\}/);
  assert.match(appSrc, /<SettingsSheet[\s\S]*onRequestRole=\{openDefaultSmsConfirm\}/);
  assert.match(appSrc, /<ConfirmDefaultSmsModal[\s\S]*onConfirm=\{handleConfirmDefaultSms\}/);
  assert.doesNotMatch(appSrc, /<ManualVault[\s\S]*onRequestRole=\{handleRequestRole\}/);
  assert.equal((settingsSrc + vaultSrc + appSrc).match(/RCS chats will be turned off/g)?.length, 1);
});

test('delete confirmation and result notices append the companion copy line only when not default on Android', () => {
  const companionBanner = renderToStaticMarkup(createElement(InboxDeleteBanner, {
    count: 2,
    companionAndroid: true,
    onUndo() {},
  }));
  assert.match(companionBanner, /Deleting 2 conversations/);
  assert.match(companionBanner, /Your main texting app still has its copy\./);

  const defaultBanner = renderToStaticMarkup(createElement(InboxDeleteBanner, {
    count: 1,
    companionAndroid: false,
    onUndo() {},
  }));
  assert.match(defaultBanner, /Deleting 1 conversation/);
  assert.doesNotMatch(defaultBanner, /Your main texting app still has its copy\./);

  assert.equal(
    companionDeleteNotice('Message deleted from Snipt.', 'android', false),
    'Message deleted from Snipt.\nYour main texting app still has its copy.',
  );
  for (const [platform, defaultSmsRole] of [
    ['android', true],
    ['linux', false],
    ['web', false],
    ['pending', false],
  ]) {
    assert.equal(
      companionDeleteNotice('Message deleted from Snipt.', platform, defaultSmsRole),
      'Message deleted from Snipt.',
    );
  }
});

test('FloatingStatusStack stacks delete notice above the Undo banner without overlapping', () => {
  assert.equal(renderToStaticMarkup(createElement(FloatingStatusStack, {
    deleteCount: 0,
    companionAndroid: true,
    onUndo() {},
    notice: null,
  })), '');

  const notice = companionDeleteNotice('Message deleted from Snipt.', 'android', false);
  const bothHtml = renderToStaticMarkup(createElement(FloatingStatusStack, {
    deleteCount: 2,
    companionAndroid: true,
    onUndo() {},
    notice,
  }));

  assert.match(bothHtml, /^<div class="[^"]*\bpointer-events-none\b[^"]*\bfixed\b[^"]*\bflex flex-col gap-2\b/);
  assert.equal(bothHtml.match(/\bfixed\b/g)?.length, 1);
  assert.equal(bothHtml.match(/\bpointer-events-auto\b/g)?.length, 2);

  for (const html of [
    bothHtml,
    renderToStaticMarkup(createElement(FloatingStatusStack, {
      deleteCount: 1,
      companionAndroid: false,
      onUndo() {},
      notice: null,
    })),
  ]) {
    const rootClasses = html.match(/^<div class="([^"]+)"/)?.[1] ?? '';
    assert.ok(rootClasses.split(/\s+/).includes('bottom-[calc(var(--inset-bottom,0px)+5rem)]'));
    assert.doesNotMatch(rootClasses, /(?:^|\s)(?:sm|md|lg|xl|2xl):bottom-/);
  }

  const noticeIdx = bothHtml.indexOf('Message deleted from Snipt.');
  const bannerIdx = bothHtml.indexOf('Deleting 2 conversations');
  const undoIdx = bothHtml.indexOf('>Undo</button>');
  assert.ok(noticeIdx > 0 && bannerIdx > noticeIdx && undoIdx > bannerIdx);

  const appSrc = readFileSync(new URL('../App.tsx', import.meta.url), 'utf8');
  assert.match(appSrc, /<FloatingStatusStack[\s\S]*deleteCount=\{inboxDelete\.pending\.length\}[\s\S]*notice=\{notice\}/);
});
