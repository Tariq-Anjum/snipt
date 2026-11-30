import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { READ_ONLY_CAPABILITIES } from '../api/types.ts';
import { DEFAULT_PREFERENCES } from '../api/messagingPreferences.ts';
import { ThreadPane } from './ThreadPane.tsx';

test('an imported RCS thread promises SMS replies exactly when it shows the reply form', () => {
  for (const [canSend, senderType, expectReply] of [
    [false, 'PhoneNumber', false],
    [true, 'Alphanumeric', false],
    [true, 'PhoneNumber', true],
  ]) {
    const thread = {
      threadId: 1, displayName: 'Sender', sender: 'Sender', simSlot: 0,
      senderKind: { type: senderType }, classification: { category: 'Personal' },
      messageCount: 1, isRcsCapable: true,
    };
    const html = renderToStaticMarkup(createElement(ThreadPane, {
      thread, completedReminderIds: [], caps: { ...READ_ONLY_CAPABILITIES, canSend },
    }));
    assert.match(html, /Imported RCS/);
    assert.equal(html.includes('Replies via SMS'), expectReply);
    assert.equal(html.includes('Send message reply'), expectReply);
  }
});

test('an RCS reply goes out through Google Messages without SMS permission, and the footer says what is needed otherwise', () => {
  const thread = {
    threadId: 1, displayName: 'Friend', sender: '+919876543210', simSlot: 0,
    senderKind: { type: 'PhoneNumber' }, classification: { category: 'Personal' },
    messageCount: 1, isRcsCapable: true,
  };
  const caps = { ...READ_ONLY_CAPABILITIES, platform: 'android', canSend: false, defaultSmsRole: false };
  const render = (extra) => renderToStaticMarkup(createElement(ThreadPane, {
    thread, completedReminderIds: [], caps, preferences: DEFAULT_PREFERENCES, companionMode: true, ...extra,
  }));
  const companion = render({ companionReplyAvailable: true });
  assert.match(companion, /Send message reply/);
  assert.match(companion, /Reply via RCS Companion/);
  assert.doesNotMatch(companion, /Read-only here/);
  const none = render({ companionReplyAvailable: false });
  assert.doesNotMatch(none, /Send message reply/);
  assert.doesNotMatch(none, /this device shows your phone/);
  assert.match(none, /Replies need SMS permission/);
});
