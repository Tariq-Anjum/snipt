import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { BottomNav, TopBar } from './TopBar.tsx';
import { InboxSelectionBar } from './InboxActions.tsx';

test('the navigation exposes budget and settings while hiding stocks with no trading activity', () => {
  const render = (showStocks) => renderToStaticMarkup(createElement(BottomNav, { activeTab: 'budget', showStocks }));
  assert.match(render(false), /Budget/);
  assert.match(render(false), /Settings/);
  assert.doesNotMatch(render(false), /Stocks/);
  assert.match(render(true), /Stocks/);
});

test('the inbox header includes All SIMs and the selection actions', () => {
  const selection = createElement(InboxSelectionBar, { count: 2, all: true, onToggleAll: () => {}, disabled: (action) => action === 'reply' });
  const html = renderToStaticMarkup(createElement(TopBar, { activeTab: 'inbox', sim: 'all', simSlots: 2, selection }));
  assert.match(html, /All SIMs/);
  assert.match(html, /SIM 2/);
  assert.match(html, /2 selected/);
  assert.match(html, /Select all in current tab/);
  assert.match(html, /aria-label="Delete"/);
  assert.match(html, /aria-label="Save to Vault"/);
});
