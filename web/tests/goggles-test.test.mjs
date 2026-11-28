import { test } from 'node:test';
import assert from 'node:assert/strict';
import { advance, answer, start, stepStates, STEPS } from '../src/goggles-test.ts';

const idle = { phase: 'waiting_usb', usb_state: 'not attached', hdmi: 'fallback', hdmi_connected: true, bitrate_mbps: 0, decoder_starts: 3, power: { now: [], since_boot: [] } };
const plugged = { ...idle, usb_state: 'configured', phase: 'usb_connected' };
const talking = { ...plugged, phase: 'waiting_video' };
const live = { ...talking, phase: 'streaming', bitrate_mbps: 28, goggles_protocol: 'goggles3', input_width: 1920, input_height: 1080, input_fps: 60, hdmi: 'starting' };
const shown = { ...live, hdmi: 'playing' };
const s = (n) => n * 1000;

/** Feeds observations at the given seconds into a run. */
function play(run, steps) {
  for (const [sec, obs, pilot] of steps) {
    run = advance(run, obs, s(sec));
    if (pilot !== undefined) run = answer(run, pilot);
    run = advance(run, obs, s(sec));
  }
  return run;
}

test('the happy path ends green with the facts of the run', () => {
  let r = start(idle, 0);
  r = play(r, [[1, idle], [3, plugged], [5, talking], [11, live], [12, shown], [13, shown, true]]);
  assert.equal(r.step, 4, 'now holding');
  r = play(r, [[20, shown]]);
  assert.equal(r.verdict, null, 'still holding after 7 s');
  r = play(r, [[34, shown]]);
  assert.equal(r.verdict.id, 'ok');
  assert.equal(r.verdict.level, 'ok');
  assert.deepEqual(r.verdict.facts, ['Goggles 3', 'Picture 6 s after the goggles answered', '1920×1080 at 60 fps', '28 Mbit/s']);
  assert.deepEqual(stepStates(r), ['done', 'done', 'done', 'done', 'done']);
});

test('nothing plugged in: the Pi does not see the goggles', () => {
  let r = play(start(idle, 0), [[30, idle]]);
  assert.equal(r.verdict, null);
  r = play(r, [[61, idle]]);
  assert.equal(r.verdict.id, 'no_usb');
  assert.equal(r.verdict.level, 'bad');
  assert.match(r.verdict.detail, /data, not only power/);
  assert.deepEqual(stepStates(r), ['failed', 'pending', 'pending', 'pending', 'pending']);
});

test('plugged in but silent', () => {
  const r = play(start(idle, 0), [[2, plugged], [28, plugged]]);
  assert.equal(r.verdict.id, 'no_handshake');
  assert.equal(r.verdict.failedStep, 1);
});

test('talking but no picture: the drone, or Goggles 2 for the report', () => {
  let r = play(start(idle, 0), [[2, plugged], [4, talking], [70, talking]]);
  assert.equal(r.verdict.id, 'no_video');
  assert.match(r.verdict.detail, /drone is switched on/);
  r = play(start(idle, 0), [[2, plugged], [4, talking], [70, { ...talking, goggles_protocol: 'goggles2' }]]);
  assert.equal(r.verdict.id, 'goggles2_no_video');
  assert.match(r.verdict.detail, /experimental/);
});

test('a picture but no screen', () => {
  const noScreen = { ...live, hdmi_connected: false, hdmi: 'fallback' };
  const r = play(start(idle, 0), [[2, plugged], [4, talking], [6, noScreen], [30, noScreen]]);
  assert.equal(r.verdict.id, 'no_screen');
});

test('the pilot does not see it although the Pi plays: the screen input', () => {
  const r = play(start(idle, 0), [[2, plugged], [4, talking], [6, live], [8, shown, false]]);
  assert.equal(r.verdict.id, 'tv_input');
  assert.equal(r.verdict.level, 'warn');
});

test('the Pi waits for the answer and does not move on by itself', () => {
  const r = play(start(idle, 0), [[2, plugged], [4, talking], [6, shown], [15, shown]]);
  assert.equal(r.step, 3);
  assert.equal(r.verdict, null);
  assert.deepEqual(stepStates(r), ['done', 'done', 'done', 'active', 'pending']);
});

test('goggles that already stream skip to the screen step', () => {
  let r = start(shown, 0);
  assert.equal(r.skipped, true);
  assert.equal(r.step, 3);
  r = play(r, [[1, shown, true]]);
  assert.equal(r.step, 4);
  r = play(r, [[22, shown]]);
  assert.equal(r.verdict.id, 'ok');
  assert.ok(!r.verdict.facts.some((f) => f.startsWith('Picture ')), 'no time to a picture that was already there');
});

test('a decoder that keeps restarting is not steady', () => {
  let r = play(start(shown, 0), [[1, shown, true]]);
  r = play(r, [[8, { ...shown, decoder_starts: 4 }], [22, { ...shown, decoder_starts: 6 }]]);
  assert.equal(r.verdict.id, 'unstable');
  assert.match(r.verdict.detail, /restarted 3 times/);
});

test('losing the picture while holding is not steady either', () => {
  let r = play(start(shown, 0), [[1, shown, true]]);
  r = play(r, [[9, { ...shown, phase: 'waiting_video', bitrate_mbps: 0 }], [11, shown], [23, shown]]);
  assert.equal(r.verdict.id, 'unstable');
});

test('a cable that flaps is named, and a weak supply beats everything', () => {
  let r = play(start(shown, 0), [[1, shown, true]]);
  r = play(r, [[5, { ...shown, usb_state: 'not attached' }], [7, shown], [9, { ...shown, usb_state: 'not attached' }], [23, shown]]);
  assert.equal(r.verdict.id, 'usb_drops');
  const weak = { ...shown, power: { now: ['under-voltage'], since_boot: ['under-voltage'] } };
  r = play(start(shown, 0), [[1, shown, true], [10, weak], [23, shown]]);
  assert.equal(r.verdict.id, 'power');
  assert.equal(r.verdict.level, 'bad');
});

test('a weak supply during a failed step is added to the advice', () => {
  const weak = { ...idle, power: { now: ['under-voltage'], since_boot: ['under-voltage'] } };
  const r = play(start(idle, 0), [[2, weak], [61, weak]]);
  assert.equal(r.verdict.id, 'no_usb');
  assert.match(r.verdict.detail, /weak power supply/);
});

test('heat alone is not reported as a weak power supply', () => {
  const hot = { ...shown, power: { now: ['throttled', 'soft temperature limit'], since_boot: ['throttled'] } };
  let r = play(start(shown, 0), [[1, shown, true], [10, hot], [23, hot]]);
  assert.equal(r.verdict.id, 'ok');
  const weak = { ...idle, power: { now: ['throttled', 'under-voltage'], since_boot: [] } };
  r = play(start(idle, 0), [[2, weak], [61, weak]]);
  assert.match(r.verdict.detail, /weak power supply/);
});

test('V1/V2 goggles on a USB-A port pass step 1 by their handshake phase', () => {
  const v1v2 = { ...idle, goggles_mode: 'v1v2' };
  let r = play(start(v1v2, 0), [[2, v1v2], [4, { ...v1v2, phase: 'usb_connected' }], [6, { ...v1v2, phase: 'waiting_video' }]]);
  assert.equal(r.step, 2, 'on to the drone step although usb_state never changed');
  r = play(start(v1v2, 0), [[61, v1v2]]);
  assert.equal(r.verdict.id, 'no_usb');
  assert.match(r.verdict.detail, /USB-A ports/);
  assert.doesNotMatch(r.verdict.detail, /USB-C/);
  const g3 = play(start(idle, 0), [[61, idle]]);
  assert.match(g3.verdict.detail, /USB-C port/);
});

test('losing the picture while waiting for the screen is not reported as a screen problem', () => {
  const lost = { ...shown, phase: 'waiting_video', bitrate_mbps: 0, hdmi: 'fallback' };
  const r = play(start(shown, 0), [[2, lost], [25, lost]]);
  assert.equal(r.verdict.id, 'unstable');
  assert.match(r.verdict.title, /stopped/);
});

test('counts read in the right grammar', () => {
  let r = play(start(shown, 0), [[1, shown, true]]);
  r = play(r, [[9, { ...shown, phase: 'waiting_video', bitrate_mbps: 0 }], [11, shown], [23, shown]]);
  assert.match(r.verdict.detail, /restarted 1 time in/);
});

test('every step has a label and a timeout', () => {
  assert.equal(STEPS.length, 5);
  for (const step of STEPS) assert.ok(step.label && step.timeoutMs > 0);
});
