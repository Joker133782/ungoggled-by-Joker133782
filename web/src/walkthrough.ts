// The walkthrough: one short guided sheet on a phone's first visit, and one
// when the Pi runs a version this phone has not been told about. Pure
// functions decide which cards to show, in what order, and where "Show me"
// points, so the rules can be tested without a screen. The store is a
// localStorage-shaped object; the tests pass a plain Map.
//
// Card copy follows the project's rule: one short line, plain language for the
// pilot, explanations in the wiki (each card names its wiki chapter).
// The update cards are the release's own `### In short` bullets (`notes.ts`),
// embedded in the bundle at build time.
import { compareVersions, versionParts } from "./release-version.ts";
import { parseBullet } from "./notes.ts";
import type { ReleaseNotes } from "./notes.ts";
import type { Tab } from "./route.ts";

/** Where a card points in the app: a tab, and the panel to highlight. */
export type Spot = { tab: Tab; id: string };

export type IconKey =
  | "goggles"
  | "stream"
  | "record"
  | "hdmi"
  | "wifi"
  | "update"
  | "settings"
  | "clock"
  | "lock"
  | "image"
  | "bell"
  | "chart"
  | "terminal"
  | "usb"
  | "touch";

export type Card = {
  /** Stable, so the step list can key by it. */
  id: string;
  title: string;
  /** The rest of the sentence, under the title. May be empty. */
  text: string;
  icon: IconKey;
  /** "Show me" jumps to this panel and gives it a short accent ring. */
  spot?: Spot;
  /** The help chapter with the long version. */
  wiki?: string;
  /** The release a note belongs to, set when a sheet holds several. */
  version?: string;
};

/** A localStorage-shaped store; a Map shim works in tests. */
export type Store = {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
};

export const SEEN_KEY = "ungoggled-walkthrough";

/**
 * The browser's storage, or null when it refuses (blocked site data, some
 * private tabs: even reading `localStorage` throws there). Without storage
 * nothing could be remembered, so no sheet opens by itself: it would come back
 * on every visit.
 */
export function safeStore(): Store | null {
  try {
    const store = window.localStorage;
    const probe = `${SEEN_KEY}-probe`;
    store.setItem(probe, "1");
    store.removeItem(probe);
    return store;
  } catch {
    return null;
  }
}

/** What this phone has already been shown, and whether it wants none of it. */
export type Seen = { welcome: boolean; versions: string[]; muted: boolean };

const nothingSeen = (): Seen => ({
  welcome: false,
  versions: [],
  muted: false,
});

export function readSeen(store: Store | null): Seen {
  if (!store) return nothingSeen();
  try {
    const raw = store.getItem(SEEN_KEY);
    if (!raw) return nothingSeen();
    const data = JSON.parse(raw) as Partial<Seen>;
    return {
      welcome: data.welcome === true,
      versions: Array.isArray(data.versions)
        ? data.versions.filter((v) => typeof v === "string")
        : [],
      muted: data.muted === true,
    };
  } catch {
    return nothingSeen();
  }
}

function writeSeen(store: Store | null, seen: Seen): Seen {
  if (!store) return seen;
  try {
    store.setItem(
      SEEN_KEY,
      JSON.stringify({
        welcome: seen.welcome,
        // A phone that has seen a release has seen everything older than it.
        versions: seen.versions.slice(-12),
        muted: seen.muted,
      }),
    );
  } catch {
    /* Storage that refuses: the sheet just comes back. */
  }
  return seen;
}

/** Called when a sheet is closed, skipped, or finished. */
export function markSeen(store: Store | null, plan: Plan): Seen {
  const seen = readSeen(store);
  if (plan.mode === "welcome") seen.welcome = true;
  if (plan.version && !seen.versions.includes(plan.version))
    seen.versions.push(plan.version);
  return writeSeen(store, seen);
}

/** The sheets that open by themselves: switched off (true) or on. */
export function setMuted(store: Store | null, muted: boolean): Seen {
  return writeSeen(store, { ...readSeen(store), muted });
}

/**
 * The first-start tour: what a pilot with a new Pi needs, in the order they
 * meet it. Titles are short (they head the step list), the text is one or two
 * short sentences in the console's own words, and the long version is in the
 * wiki.
 */
export const WELCOME: Card[] = [
  {
    id: "welcome-plug",
    title: "Plug in the goggles",
    text: "Connect the goggles to the Pi and a screen to HDMI. These cards show what arrives.",
    icon: "goggles",
    spot: { tab: "live", id: "status" },
    wiki: "connect",
  },
  {
    id: "welcome-test",
    title: "No picture? Test it",
    text: "Test my goggles checks cable, goggles, drone and screen one by one.",
    icon: "goggles",
    spot: { tab: "live", id: "goggles-test-link" },
    wiki: "goggles-test",
  },
  {
    id: "welcome-record",
    title: "Record and replay",
    text: "Start a recording, save the last 30 seconds, or replay them on the TV.",
    icon: "record",
    spot: { tab: "live", id: "recording" },
    wiki: "recording",
  },
  {
    id: "welcome-videos",
    title: "Your videos",
    text: "Recordings land here: play on the TV, download as MP4, share or delete.",
    icon: "record",
    spot: { tab: "videos", id: "recordings" },
    wiki: "recording",
  },
  {
    id: "welcome-auto",
    title: "Record every flight",
    text: "Auto-record saves each flight by itself. The crash buffer saves the last 30 seconds when the signal drops.",
    icon: "settings",
    spot: { tab: "settings", id: "recording-settings" },
    wiki: "recording",
  },
  {
    id: "welcome-wifi",
    title: "Make the Wi-Fi yours",
    text: "Change the Pi's Wi-Fi name and password here. The standard password is public.",
    icon: "wifi",
    spot: { tab: "settings", id: "wifi-panel" },
    wiki: "wifi",
  },
  {
    id: "welcome-updates",
    title: "Updates and Pi health",
    text: "Your phone fetches updates and hands them to the Pi. Pi health shows power, heat and card space.",
    icon: "update",
    spot: { tab: "system", id: "software-update" },
    wiki: "updates",
  },
];

/**
 * The panels a release note can point at (its `[tab/id]` hint, also the hash
 * "Show me" jumps to), with the wiki chapter and icon of each. A hint that is
 * not here is ignored, and a test keeps every hint of the current release and
 * every id in this list real.
 */
export const PANELS: Record<string, { wiki: string; icon: IconKey }> = {
  "live/status": { wiki: "connect", icon: "goggles" },
  "live/goggles-test-link": { wiki: "goggles-test", icon: "goggles" },
  "live/recording": { wiki: "recording", icon: "record" },
  "live/stream": { wiki: "stream", icon: "stream" },
  "videos/usb": { wiki: "usb", icon: "usb" },
  "videos/recordings": { wiki: "recording", icon: "record" },
  "settings/goggles": { wiki: "goggles", icon: "goggles" },
  "settings/hdmi": { wiki: "hdmi", icon: "hdmi" },
  "settings/recording-settings": { wiki: "recording", icon: "record" },
  "settings/idle-screen": { wiki: "hdmi", icon: "image" },
  "settings/wifi-panel": { wiki: "wifi", icon: "wifi" },
  "settings/hardware": { wiki: "hardware", icon: "bell" },
  "settings/touch-panel": { wiki: "touch-panel", icon: "touch" },
  "settings/password": { wiki: "password", icon: "lock" },
  "system/software-update": { wiki: "updates", icon: "update" },
  "system/health": { wiki: "health", icon: "chart" },
  "system/system-panel": { wiki: "system", icon: "clock" },
  "system/graphs": { wiki: "graphs", icon: "chart" },
  "system/terminal": { wiki: "terminal", icon: "terminal" },
};

/** The `Spot` of a hint like "live/recording", if it names a known panel. */
export function spotOf(hint: string | null): Spot | undefined {
  if (!hint || !(hint in PANELS)) return undefined;
  const [tab, id] = hint.split("/") as [Tab, string];
  return { tab, id };
}

/** Cards from a release's bullets (the CHANGELOG's `### In short`);
 *  `version` marks them when a sheet holds the notes of several releases. */
export function cardsFromNotes(bullets: string[], version?: string): Card[] {
  return bullets
    .filter((b) => b.trim())
    .map((bullet, i) => {
      const { title, text, hint } = parseBullet(bullet);
      const panel = hint ? PANELS[hint] : undefined;
      return {
        id: version ? `note-${version}-${i}` : `note-${i}`,
        title,
        text,
        icon: panel?.icon ?? "update",
        spot: spotOf(hint),
        wiki: panel?.wiki,
        ...(version ? { version } : {}),
      };
    });
}

export type Plan = {
  mode: "welcome" | "whatnew";
  /** The release a what's-new sheet is about; null for the tour and for a
   *  version that has no number yet. */
  version: string | null;
  /** The sheet's heading. */
  title: string;
  cards: Card[];
};

/** The tour. `version` is the release the phone is being introduced to, so it
 *  counts as seen: no second sheet about the version it is already on. */
export function welcomePlan(version: string | null = null): Plan {
  return {
    mode: "welcome",
    version,
    title: "Welcome to ungoggled",
    cards: WELCOME,
  };
}

/** The notes of this version as a sheet; null when there are none. */
export function whatsNewPlan(notes: ReleaseNotes): Plan | null {
  const cards = cardsFromNotes(notes.bullets);
  if (!cards.length) return null;
  return {
    mode: "whatnew",
    version: notes.version,
    title: notes.version ? `New in v${notes.version}` : "New in this version",
    cards,
  };
}

/**
 * What a phone that last saw the notes of `seen` is told now: the notes of
 * every release since, newest first, when the version it is on is not the next
 * one ("New since v0.3.49"); else just this version's. `releases` are the last
 * few releases, newest first.
 */
function newsSince(
  seen: string,
  notes: ReleaseNotes,
  releases: ReleaseNotes[],
): Plan | null {
  const missed = releases.filter(
    (r) =>
      r.version &&
      versionParts(r.version) &&
      r.bullets.length &&
      compareVersions(r.version, seen) > 0,
  );
  if (missed.length < 2) return whatsNewPlan(notes);
  return {
    mode: "whatnew",
    version: notes.version,
    title: `New since v${seen}`,
    cards: missed.flatMap((r) => cardsFromNotes(r.bullets, r.version ?? "")),
  };
}

/** The newest version a phone has seen the notes of, if any. Invalid versions
 *  in storage are ignored rather than throwing. */
function newestSeen(versions: string[]): string | null {
  let newest: string | null = null;
  for (const v of versions) {
    if (!versionParts(v)) continue;
    if (!newest || compareVersions(v, newest) > 0) newest = v;
  }
  return newest;
}

/**
 * The sheet that opens by itself when the console loads: the tour on a phone
 * that has never been walked through, else the notes of this version when the
 * phone has not seen them (or anything newer). Nothing when muted, nothing
 * twice for the same version, and nothing for notes without a version number
 * (a build that is not released yet), which are only a click away in the System
 * panel.
 */
export function planAutomatic(opts: {
  seen: Seen;
  notes: ReleaseNotes;
  /** The last few releases, newest first, for a phone that skipped some. */
  releases?: ReleaseNotes[];
}): Plan | null {
  const { seen, notes, releases = [] } = opts;
  if (seen.muted) return null;
  if (!seen.welcome) return welcomePlan(notes.version);
  if (!notes.version || !versionParts(notes.version)) return null;
  const newest = newestSeen(seen.versions);
  if (newest && compareVersions(notes.version, newest) <= 0) return null;
  return newest ? newsSince(newest, notes, releases) : whatsNewPlan(notes);
}

/** Marks the step list: done, current, pending. */
export type StepState = "done" | "active" | "pending";
export function stepStates(plan: Plan, index: number): StepState[] {
  return plan.cards.map((_, i) =>
    i < index ? "done" : i === index ? "active" : "pending",
  );
}
