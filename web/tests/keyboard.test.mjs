import { test } from 'node:test';
import assert from 'node:assert/strict';
import { deleteBack, edit, insertText, next, rows, shifted, START } from '../src/keyboard.ts';

const at = (value, start, end = start) => ({ value, start, end });
const all = (state) => rows(state).flat();

test('German QWERTZ has the umlauts and ß, English QWERTY has y on top', () => {
  const de = all(START);
  for (const k of ['ä', 'ö', 'ü', 'ß', 'z', 'y']) assert.ok(de.includes(k), k);
  assert.equal(rows(START)[1][5], 'z', 'QWERTZ');
  const en = rows({ ...START, lang: 'en' });
  assert.equal(en[1][5], 'y', 'QWERTY');
  assert.ok(!en.flat().includes('ä'));
});

test('every printable ASCII character can be typed', () => {
  for (const lang of ['de', 'en']) {
    const reachable = new Set([
      ...all({ lang, layer: 'letters', shift: 'off' }),
      ...all({ lang, layer: 'letters', shift: 'once' }),
      ...all({ lang, layer: 'symbols', shift: 'off' }),
      ' ',
    ]);
    for (let c = 32; c < 127; c++) {
      const ch = String.fromCharCode(c);
      assert.ok(reachable.has(ch), `${lang}: ${JSON.stringify(ch)} missing`);
    }
  }
});

test('shift: once for one letter, twice to lock, a third time off', () => {
  let s = next(START, { kind: 'shift' });
  assert.equal(s.shift, 'once');
  assert.equal(rows(s)[1][0], 'Q');
  assert.equal(next(s, { kind: 'char', char: 'Q' }).shift, 'off', 'used up by one letter');
  s = next(s, { kind: 'shift' });
  assert.equal(s.shift, 'lock');
  assert.equal(next(s, { kind: 'char', char: 'Q' }).shift, 'lock', 'stays for the next');
  assert.equal(next(s, { kind: 'shift' }).shift, 'off');
  // ß has no one-letter capital; Ä has.
  assert.equal(shifted('ß', 'once'), 'ß');
  assert.equal(shifted('ä', 'lock'), 'Ä');
});

test('the symbols layer drops shift, the language key keeps the layer', () => {
  let s = next(next(START, { kind: 'shift' }), { kind: 'layer' });
  assert.deepEqual(s, { lang: 'de', layer: 'symbols', shift: 'off' });
  s = next(s, { kind: 'lang' });
  assert.deepEqual(s, { lang: 'en', layer: 'symbols', shift: 'off' });
  assert.equal(next(s, { kind: 'layer' }).layer, 'letters');
  assert.equal(next(s, { kind: 'shift' }).layer, 'letters', 'shift goes back to the letters');
});

test('typing replaces the selection and moves the caret', () => {
  assert.deepEqual(insertText(at('abc', 3), 'd'), { value: 'abcd', caret: 4 });
  assert.deepEqual(insertText(at('abc', 1), 'X'), { value: 'aXbc', caret: 2 });
  assert.deepEqual(insertText(at('abcdef', 1, 4), '-'), { value: 'a-ef', caret: 2 });
  assert.deepEqual(insertText(at('abc', 3, 0), 'Z'), { value: 'Z', caret: 1 }, 'a backwards selection');
  assert.deepEqual(insertText(at('12', null, null), '3'), { value: '123', caret: 3 }, 'no caret: at the end');
  assert.deepEqual(insertText(at('ab', 9), 'c'), { value: 'abc', caret: 3 }, 'clamped');
  assert.deepEqual(edit(at('ab', 1), { kind: 'space' }), { value: 'a b', caret: 2 });
  assert.deepEqual(edit(at('ab', 2), { kind: 'char', char: 'ü' }), { value: 'abü', caret: 3 });
  assert.equal(edit(at('ab', 2), { kind: 'enter' }), null);
  assert.equal(edit(at('ab', 2), { kind: 'shift' }), null);
});

test('backspace deletes the selection or one character before the caret', () => {
  assert.deepEqual(deleteBack(at('abcd', 4)), { value: 'abc', caret: 3 });
  assert.deepEqual(deleteBack(at('abcd', 2)), { value: 'acd', caret: 1 });
  assert.deepEqual(deleteBack(at('abcd', 1, 3)), { value: 'ad', caret: 1 });
  assert.deepEqual(deleteBack(at('abcd', 0)), { value: 'abcd', caret: 0 });
  assert.deepEqual(deleteBack(at('aß', null, null)), { value: 'a', caret: 1 });
  assert.deepEqual(deleteBack(at('x😀', 3)), { value: 'x', caret: 1 }, 'a whole emoji');
  assert.deepEqual(edit(at('ab', 2), { kind: 'back' }), { value: 'a', caret: 1 });
});
