import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { READ_ONLY_CAPABILITIES } from '../api/types.ts';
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
