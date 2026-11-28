import type { PanelStatus } from "./types";

/**
 * The web interface on the Pi's own touch panel (`src/panel/` on the Pi): the
 * browser there opens it as `/?panel=1`. On the panel the page drops the
 * blurred background and other costly looks (it is drawn in software), opens
 * help pages inside itself (there is no tab bar to come back with), has its
 * own keyboard and switches tabs with a sideways swipe.
 */
export function isPanelSearch(search: string): boolean {
  return new URLSearchParams(search).get("panel") === "1";
}

/** This page is the one on the touch panel. */
export const onPanel: boolean =
  typeof window !== "undefined" && isPanelSearch(window.location.search);

/** What a tap on a link does on the panel. */
export type PanelLink =
  | { kind: "help"; href: string }
  | { kind: "phone"; message: string }
  | { kind: "follow" };

/**
 * `href`: the link's address as written, `download`: it has the `download`
 * attribute, `origin`: the page's own. Help pages open in the panel's help
 * sheet; downloads, the spectator page (a second video decoder next to the
 * live picture) and other sites are for a phone; the rest is followed.
 */
export function panelLink(
  href: string | null,
  download: boolean,
  origin: string,
): PanelLink {
  if (!href) return { kind: "follow" };
  let url: URL;
  try {
    url = new URL(href, origin);
  } catch {
    return { kind: "follow" };
  }
  if (url.origin !== origin)
    return { kind: "phone", message: "Open that on a phone" };
  if (url.pathname === "/wiki.html")
    return { kind: "help", href: `${url.pathname}${url.hash}` };
  if (url.pathname === "/watch.html")
    return {
      kind: "phone",
      message: "The spectator page is for phones",
    };
  if (download || url.pathname.startsWith("/api/"))
    return {
      kind: "phone",
      message: "Downloads work on a phone or computer",
    };
  return { kind: "follow" };
}

export type PanelTone = "on" | "off" | "warn" | "unknown";

/** The panel's status as one short line with a traffic light. */
export function panelLine(s: PanelStatus | null): {
  tone: PanelTone;
  text: string;
} {
  if (!s) return { tone: "unknown", text: "Checking…" };
  const size = s.panel ? `${s.panel.width} × ${s.panel.height}` : "";
  switch (s.state) {
    case "running":
      return {
        tone: "on",
        text: s.touch
          ? `On the touch screen (${size}), touch ready`
          : `On the touch screen (${size}), no touch controller found`,
      };
    case "starting":
      return { tone: "warn", text: "Starting the browser…" };
    case "restarting":
      return { tone: "warn", text: "Stopped; starts again by itself" };
    case "low_memory":
      return { tone: "warn", text: "Paused: not enough free memory" };
    case "no_browser":
      return {
        tone: "warn",
        text: s.missing?.length
          ? `Touch screen found, ${s.missing.join(" and ")} missing`
          : "Touch screen found, its software is missing",
      };
    case "no_framebuffer":
      return { tone: "off", text: "Touch screen found, but no picture output" };
    case "no_panel":
      return { tone: "off", text: "No touch screen on the DSI port" };
    default:
      return { tone: "off", text: s.panel ? `Off (${size} found)` : "Off" };
  }
}

/** The sizes of `Settings.panel_scale` (percent). */
export const PANEL_SIZES: { value: number; label: string }[] = [
  { value: 100, label: "Small" },
  { value: 125, label: "Normal" },
  { value: 150, label: "Large" },
  { value: 175, label: "Huge" },
];

/** Where a sideways drag means something else than switching tabs: sliders,
 *  the keyboard, the terminal, the graphs' scrubbing. */
export const NATIVE_TOUCH =
  'input[type="range"], .panel-keyboard, .terminal-screen, .xterm, .graph-plot, [data-touch="native"]';

/** The tab a sideways swipe leads to: `dir` +1 the next, -1 the previous;
 *  `null` past either end (no wrap-around). */
export function swipeTarget(
  tabs: readonly string[],
  current: string,
  dir: number,
): string | null {
  const i = tabs.indexOf(current);
  if (i < 0 || (dir !== 1 && dir !== -1)) return null;
  return tabs[i + dir] ?? null;
}

/** A tab swipe: at least this far sideways (CSS pixels), at least twice as
 *  far sideways as up or down, within this time (ms). */
export const SWIPE_MIN = 60;
export const SWIPE_TIME = 700;

/** Where a finger was, and when (ms, an event's `timeStamp`). */
export type TouchPoint = { x: number; y: number; t: number };

/** What a finger that went down at `start` and lifted at `end` did: +1 a
 *  swipe to the next tab (the finger moved left), -1 to the previous one,
 *  0 anything else (a tap, a scroll, a slow drag). */
export function swipeDirection(start: TouchPoint, end: TouchPoint): 1 | -1 | 0 {
  const dx = end.x - start.x;
  const dy = end.y - start.y;
  const dt = end.t - start.t;
  if (!(dt >= 0 && dt <= SWIPE_TIME)) return 0;
  if (Math.abs(dx) < SWIPE_MIN || Math.abs(dx) < 2 * Math.abs(dy)) return 0;
  return dx < 0 ? 1 : -1;
}
