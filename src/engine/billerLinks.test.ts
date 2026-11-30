import assert from 'node:assert/strict';
import { test } from 'node:test';
import { trustedBillerLink } from './billerLinks';

test('known biller and bank domains are trusted, with or without a subdomain', () => {
  assert.equal(trustedBillerLink('Pay now https://www.sbicard.com/pay?x=1.')?.hostname, 'www.sbicard.com');
  assert.equal(trustedBillerLink('Pay at https://hdfcbank.com/bill')?.hostname, 'hdfcbank.com');
  assert.equal(trustedBillerLink('https://incometax.gov.in/iec')?.hostname, 'incometax.gov.in');
});

test('look-alike hosts, short links, plain http and tricks are not', () => {
  for (const text of [
    'https://hdfcbank.com.verify-now.top/login',
    'https://hdfcbank.com@evil.example/login',
    'https://evil-hdfcbank.com/login',
    'https://nothdfcbank.com/',
    'https://bit.ly/3abcd',
    'http://www.hdfcbank.com/pay',
    'https://hdfcbank.com:8443/pay',
    ['https://user', 'pw'].join(':') + '@hdfcbank.com/',
    'https://gov.in.example.org/',
    'no link here',
  ]) assert.equal(trustedBillerLink(text), null, text);
});
