import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  isPanelSearch,
  NATIVE_TOUCH,
  PANEL_SIZES,
  panelLine,
  panelLink,
  SWIPE_MIN,
  SWIPE_TIME,
  swipeDirection,
  swipeTarget,
} from '../src/panel-mode.ts';

const ORIGIN = 'https://127.0.0.1';

test('the panel is recognised by its marker only', () => {
  assert.equal(isPanelSearch('?panel=1'), true);
  assert.equal(isPanelSearch('?x=2&panel=1'), true);
  assert.equal(isPanelSearch(''), false);
  assert.equal(isPanelSearch('?panel=0'), false);
  assert.equal(isPanelSearch('?panels=1'), false);
});

test('help opens on the panel, downloads and the spectator page do not', () => {
  assert.deepEqual(panelLink('/wiki.html#touch-panel', false, ORIGIN), {
    kind: 'help',
    href: '/wiki.html#touch-panel',
  });
  assert.deepEqual(panelLink('/wiki.html', false, ORIGIN), { kind: 'help', href: '/wiki.html' });
  assert.equal(panelLink('/watch.html', false, ORIGIN).kind, 'phone');
  assert.equal(panelLink('/api/support-bundle', false, ORIGIN).kind, 'phone');
  assert.equal(panelLink('/api/settings/export', true, ORIGIN).kind, 'phone');
  assert.equal(panelLink('blob:https://127.0.0.1/abc', true, ORIGIN).kind, 'phone');
  assert.equal(panelLink('https://example.com/', false, ORIGIN).kind, 'phone');
  assert.deepEqual(panelLink('#settings/hdmi', false, ORIGIN), { kind: 'follow' });
  assert.deepEqual(panelLink(null, false, ORIGIN), { kind: 'follow' });
});

const base = {
  enabled: true,
  state: 'running',
  panel: { name: 'card1-DSI-1', width: 800, height: 480 },
  framebuffer: { width: 1920, height: 1080, bytes_per_pixel: 2 },
  touch: { name: 'ft5x06', device: 'event0' },
  missing: [],
  browser: { installed: true, version: null, memory_mb: 380, running_seconds: 10 },
  display_server: { installed: true },
  mem_available_mb: 1200,
  error: null,
  install: null,
};

test('the status line says what the panel does, with a light', () => {
  assert.deepEqual(panelLine(null), { tone: 'unknown', text: 'Checking…' });
  assert.deepEqual(panelLine(base), { tone: 'on', text: 'On the touch screen (800 × 480), touch ready' });
  assert.match(panelLine({ ...base, touch: null }).text, /no touch controller/);
  assert.equal(panelLine({ ...base, state: 'no_browser' }).tone, 'warn');
  assert.equal(
    panelLine({ ...base, state: 'no_browser', missing: ['display server'] }).text,
    'Touch screen found, display server missing',
  );
  assert.equal(
    panelLine({ ...base, state: 'no_browser', missing: ['browser', 'display server'] }).text,
    'Touch screen found, browser and display server missing',
  );
  assert.match(panelLine({ ...base, state: 'no_browser', missing: undefined }).text, /software is missing/);
  assert.equal(panelLine({ ...base, state: 'no_panel', panel: null }).text, 'No touch screen on the DSI port');
  assert.equal(panelLine({ ...base, state: 'off' }).text, 'Off (800 × 480 found)');
  assert.equal(panelLine({ ...base, state: 'off', panel: null }).text, 'Off');
  assert.equal(panelLine({ ...base, state: 'low_memory' }).tone, 'warn');
});

test('the sizes are the ones the Pi accepts', () => {
  assert.deepEqual(
    PANEL_SIZES.map((s) => s.value),
    [100, 125, 150, 175],
  );
});

test('a swipe moves one tab in order and stops at the ends', () => {
  const tabs = ['live', 'videos', 'settings', 'system'];
  assert.equal(swipeTarget(tabs, 'live', 1), 'videos', 'Videos is never skipped');
  assert.equal(swipeTarget(tabs, 'videos', 1), 'settings');
  assert.equal(swipeTarget(tabs, 'settings', -1), 'videos');
  assert.equal(swipeTarget(tabs, 'live', -1), null, 'nothing before Live');
  assert.equal(swipeTarget(tabs, 'system', 1), null, 'no wrap-around');
  assert.equal(swipeTarget(tabs, 'nowhere', 1), null);
  assert.equal(swipeTarget(tabs, 'live', 2), null);
});

const at = (x, y, t) => ({ x, y, t });

test('a quick sideways swipe goes to the next or previous tab', () => {
  assert.equal(swipeDirection(at(400, 200, 0), at(250, 210, 200)), 1, 'finger to the left: next tab');
  assert.equal(swipeDirection(at(300, 200, 0), at(420, 190, 150)), -1, 'finger to the right: previous');
  assert.equal(swipeDirection(at(400, 200, 0), at(400 - SWIPE_MIN, 200, 100)), 1, 'just far enough');
  assert.equal(swipeDirection(at(400, 200, 0), at(250, 200, SWIPE_TIME)), 1, 'just quick enough');
});

test('taps, scrolls and slow drags are no tab swipes', () => {
  assert.equal(swipeDirection(at(400, 200, 0), at(402, 201, 80)), 0, 'a tap');
  assert.equal(swipeDirection(at(400, 200, 0), at(400 - SWIPE_MIN + 1, 200, 100)), 0, 'too short');
  assert.equal(swipeDirection(at(400, 300, 0), at(380, 60, 150)), 0, 'a scroll up');
  assert.equal(swipeDirection(at(400, 300, 0), at(300, 240, 150)), 0, 'not twice as far sideways');
  assert.equal(swipeDirection(at(400, 300, 0), at(280, 240, 150)), 1, 'exactly twice as far sideways');
  assert.equal(swipeDirection(at(400, 200, 0), at(250, 200, SWIPE_TIME + 1)), 0, 'too slow');
  assert.equal(swipeDirection(at(400, 200, 100), at(250, 200, 50)), 0, 'time going backwards');
  assert.equal(swipeDirection(at(400, 200, 0), at(250, 200, NaN)), 0);
});

test('sliders, the keyboard, the terminal and graphs keep real touches', () => {
  for (const s of ['input[type="range"]', '.panel-keyboard', '.terminal-screen', '.graph-plot']) {
    assert.ok(NATIVE_TOUCH.includes(s), s);
  }
});
