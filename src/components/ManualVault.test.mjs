import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { VaultConversationCard } from './ManualVault.tsx';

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
