import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compareVersions, versionParts } from '../src/release-version.ts';
test('stable semantic versions compare numerically', () => {
  assert.equal(compareVersions('0.10.0', '0.9.9'), 1);
  assert.equal(compareVersions('v1.0.0', '1.0.0'), 0);
  for (const v of ['1.0', '01.2.3', '1.0.0-beta', '1.0.0+meta', '999999999999999999.0.0']) assert.equal(versionParts(v), null);
});
