import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { ManualVault, VaultConversationCard } from './ManualVault.tsx';
import { InboxDeleteBanner, companionDeleteNotice } from './InboxActions.tsx';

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
  const noticePattern = /Snipt isn&#x27;t your main texting app, so messages in the Vault can still be read in your main texting app, and deleting here removes only Snipt&#x27;s copy\. To fully hide and delete messages, make Snipt your default SMS app\./g;
  assert.equal(companionHtml.match(noticePattern)?.length, 1);
  assert.match(companionHtml, />Make Snipt default<\/button>/);

  for (const [platform, defaultSmsRole] of [
    ['android', true],
    ['linux', false],
    ['web', false],
    ['pending', false],
  ]) {
    const html = renderVault(platform, defaultSmsRole);
    assert.doesNotMatch(html, /your main texting app/);
    assert.doesNotMatch(html, /Make Snipt default/);
  }

  const appSrc = readFileSync(new URL('../App.tsx', import.meta.url), 'utf8');
  assert.match(appSrc, /<ManualVault[\s\S]*defaultSmsRole=\{caps\.defaultSmsRole\}[\s\S]*onRequestRole=\{handleRequestRole\}/);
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
