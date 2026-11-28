import { test } from 'node:test';
import assert from 'node:assert/strict';
import { tvQrBlocked, tvQrRequest } from '../src/tv-qr.ts';

const ready = { mode: 'off', available: true, wifi: true, address: true };

test('the TV codes can be switched on only with a screen and an address', () => {
  assert.equal(tvQrBlocked(null), '');
  assert.equal(tvQrBlocked(ready), '');
  assert.equal(tvQrBlocked({ ...ready, available: false }), 'No screen on the HDMI port');
  assert.equal(tvQrBlocked({ ...ready, address: false }), 'No address to show yet');
  // No screen wins: it is the one the pilot can fix by plugging in.
  assert.equal(tvQrBlocked({ ...ready, available: false, address: false }), 'No screen on the HDMI port');
});

test('switching on asks for the chosen layout, off for off', () => {
  assert.equal(tvQrRequest(true, 'beside'), 'beside');
  assert.equal(tvQrRequest(true, 'full'), 'full');
  assert.equal(tvQrRequest(false, 'full'), 'off');
});
