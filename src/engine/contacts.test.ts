import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { threadTitle, type SavedContact } from './contacts.ts';

const contacts: SavedContact[] = [
  { id: 'c1', name: 'Aarav Mehta', phone: '+91 98450 12345', normalizedPhone: '9845012345', label: 'Mobile' },
];

describe('threadTitle', () => {
  it('prefers saved contact over a numeric displayName', () => {
    assert.equal(
      threadTitle({ sender: '+919845012345', displayName: '+91 98450 12345' }, contacts, true),
      'Aarav Mehta'
    );
  });

  it('normalises +91, spaces, and leading 0 to the same saved contact', () => {
    for (const sender of ['+91 98450 12345', '09845012345', '98450 12345', '098450-12345']) {
      assert.equal(threadTitle({ sender, displayName: sender }, contacts, true), 'Aarav Mehta');
    }
  });

  it('keeps displayName for an unknown phone number when granted', () => {
    assert.equal(
      threadTitle({ sender: '+91 99999 00000', displayName: 'Unknown Caller' }, contacts, true),
      'Unknown Caller'
    );
  });

  it('keeps entity displayName for DLT senders', () => {
    assert.equal(
      threadTitle({ sender: 'VM-HDFCBK-S', displayName: 'HDFC Bank' }, contacts, true),
      'HDFC Bank'
    );
    assert.equal(
      threadTitle({ sender: 'VM-HDFCBK-S', displayName: 'HDFC Bank' }, contacts, false),
      'HDFC Bank'
    );
  });

  it('shows raw sender for a phone number when contacts permission is not granted', () => {
    assert.equal(
      threadTitle({ sender: '+91 98450 12345', displayName: 'Cached Name' }, contacts, false),
      '+91 98450 12345'
    );
  });
});
