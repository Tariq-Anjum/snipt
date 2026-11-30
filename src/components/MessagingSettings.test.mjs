import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { DEFAULT_PREFERENCES } from '../api/messagingPreferences.ts';
import { InboxMessagingFields, NotificationSettings, ReminderSettings } from './MessagingSettings.tsx';

const settings = (extra = {}) => ({ preferences: DEFAULT_PREFERENCES, setPreference() {}, platform: 'android', onOpenBackup() {}, ...extra });
const switchFor = (html, label) => html.match(new RegExp(label + '<input[^>]*>'))?.[0] ?? '';

test('messaging alerts can be switched on while another app is the default SMS app', () => {
  const html = renderToStaticMarkup(createElement(NotificationSettings, { settings: settings(), defaultSms: false }));
  assert.ok(switchFor(html, 'Messaging notifications'));
  assert.doesNotMatch(switchFor(html, 'Messaging notifications'), /disabled/);
  assert.match(html, /Payment reminder notifications/);
});

test('bill cards in the inbox and payment reminder notifications are separate switches with separate keys', () => {
  const notifications = renderToStaticMarkup(createElement(NotificationSettings, { settings: settings(), defaultSms: true }));
  const reminders = renderToStaticMarkup(createElement(ReminderSettings, { settings: settings() }));
  assert.match(notifications, /Payment reminder notifications/);
  assert.doesNotMatch(notifications, /bill reminder cards/);
  assert.match(reminders, /Show bill reminder cards in the inbox/);
  assert.doesNotMatch(reminders, /Payment reminder notifications/);
  assert.match(reminders, /Reminders, OTP codes and backup/);
  assert.equal(DEFAULT_PREFERENCES['reminders.showCards'], true);
  assert.equal(DEFAULT_PREFERENCES['reminders.payment'], true);
});

test('send on Enter is on by default again', () => {
  assert.equal(DEFAULT_PREFERENCES['messaging.sendOnEnter'], true);
});

test('SMS/MMS settings the Android build cannot apply are switched off with a reason', () => {
  const supported = renderToStaticMarkup(createElement(InboxMessagingFields, { settings: settings({ nativePrefsSupported: true }), defaultSms: true }));
  assert.doesNotMatch(supported, /cannot apply these settings/);
  assert.doesNotMatch(switchFor(supported, 'SMS delivery reports'), /disabled/);
  const missing = renderToStaticMarkup(createElement(InboxMessagingFields, { settings: settings({ nativePrefsSupported: false }), defaultSms: true }));
  assert.match(missing, /cannot apply these settings/);
  assert.match(switchFor(missing, 'SMS delivery reports'), /disabled/);
  assert.match(switchFor(missing, 'Group MMS'), /disabled/);
  assert.doesNotMatch(switchFor(missing, 'Send on Enter'), /disabled/);
});
