import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  NO_NOTES,
  newestNotes,
  parseBullet,
  recentNotes,
  withoutHint,
} from "../src/notes.ts";
import {
  PANELS,
  SEEN_KEY,
  WELCOME,
  cardsFromNotes,
  markSeen,
  planAutomatic,
  readSeen,
  safeStore,
  setMuted,
  spotOf,
  stepStates,
  welcomePlan,
  whatsNewPlan,
} from "../src/walkthrough.ts";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

/** A localStorage-shaped store over a Map, as the module expects. */
function store() {
  const m = new Map();
  return {
    getItem: (k) => (m.has(k) ? m.get(k) : null),
    setItem: (k, v) => m.set(k, v),
    removeItem: (k) => m.delete(k),
    raw: m,
  };
}
const notes = (version, ...bullets) => ({ version, bullets });

// ---- the release notes of the changelog ------------------------------------

test("the newest section's In short bullets are read, markup removed", () => {
  const changelog = [
    "# Changelog",
    "",
    "## 0.3.54",
    "",
    "### In short",
    "",
    "- Test my goggles. A **new** link that checks\r",
    "  the cable. [live/goggles-test-link]",
    "- Replay on TV. Shows `30 seconds` again. [live/recording]",
    "",
    "### Details",
    "",
    "- Not a card.",
    "",
    "## 0.3.53",
    "",
    "### In short",
    "",
    "- Older.",
  ].join("\n");
  const found = newestNotes(changelog);
  assert.equal(found.version, "0.3.54");
  assert.deepEqual(found.bullets, [
    "Test my goggles. A new link that checks the cable. [live/goggles-test-link]",
    "Replay on TV. Shows 30 seconds again. [live/recording]",
  ]);
});

test("a section without a version number has no version, and none without a list", () => {
  assert.equal(
    newestNotes("## Unreleased\n\n### In short\n\n- A. B.\n").version,
    null,
  );
  assert.deepEqual(newestNotes("## 0.3.1\n\n- no list\n"), NO_NOTES);
  assert.deepEqual(newestNotes(""), NO_NOTES);
  // The list runs to the end of the file too.
  assert.deepEqual(
    newestNotes("## 0.3.1\n### In short\n- One. Two.").bullets,
    ["One. Two."],
  );
});

test("a bullet is a title, a text and a hint", () => {
  assert.deepEqual(
    parseBullet("Replay on TV. Shows the last 30 seconds. [live/recording]"),
    {
      title: "Replay on TV",
      text: "Shows the last 30 seconds.",
      hint: "live/recording",
    },
  );
  // A lone sentence is only a title, and loses its period; "New:" is not part
  // of the title; a bracket in the middle is not a hint.
  assert.deepEqual(parseBullet("New: Pi health. [system/health]"), {
    title: "Pi health",
    text: "",
    hint: "system/health",
  });
  assert.deepEqual(parseBullet("A short one."), {
    title: "A short one",
    text: "",
    hint: null,
  });
  assert.equal(parseBullet("Mid [a/b] hint. Text.").hint, null);
  assert.equal(
    withoutHint("Replay on TV. Text. [live/recording]"),
    "Replay on TV. Text.",
  );
  assert.equal(withoutHint("No hint."), "No hint.");
});

test("a note points at its panel, an unknown hint at none", () => {
  const [a, b, c] = cardsFromNotes([
    "Replay on TV. Text. [live/recording]",
    "Elsewhere. Text. [live/nowhere]",
    "Plain. Text.",
  ]);
  assert.deepEqual(a.spot, { tab: "live", id: "recording" });
  assert.equal(a.wiki, "recording");
  assert.equal(b.spot, undefined);
  assert.equal(c.spot, undefined);
  assert.equal(c.wiki, undefined);
  assert.equal(spotOf(null), undefined);
});

// ---- which sheet opens ------------------------------------------------------

test("a phone that has never been walked through gets the tour", () => {
  const s = store();
  const plan = planAutomatic({ seen: readSeen(s), notes: notes("0.3.54", "A. B.") });
  assert.equal(plan.mode, "welcome");
  assert.equal(plan.cards, WELCOME);
  // The tour introduces the release the phone is on: no sheet right after it.
  markSeen(s, plan);
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes("0.3.54", "A. B.") }),
    null,
  );
});

test("a new version brings its notes once, older ones nothing", () => {
  const s = store();
  markSeen(s, welcomePlan("0.3.53"));
  const news = notes("0.3.54", "Replay on TV. Text. [live/recording]");
  const plan = planAutomatic({ seen: readSeen(s), notes: news });
  assert.equal(plan.mode, "whatnew");
  assert.equal(plan.version, "0.3.54");
  assert.equal(plan.title, "New in v0.3.54");
  assert.equal(plan.cards.length, 1);
  markSeen(s, plan);
  assert.equal(planAutomatic({ seen: readSeen(s), notes: news }), null);
  // A phone that has seen 0.3.54 is not told about 0.3.53 (a switch back).
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes("0.3.53", "A. B.") }),
    null,
  );
  // 0.3.56 after 0.3.54: news again, whatever lies between.
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes("0.3.56", "A. B.") }).version,
    "0.3.56",
  );
});

test("nothing opens by itself while muted, without notes or for an unreleased build", () => {
  const s = store();
  setMuted(s, true);
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes("0.3.54", "A. B.") }),
    null,
  );
  assert.equal(readSeen(s).muted, true);
  setMuted(s, false);
  markSeen(s, welcomePlan());
  assert.equal(planAutomatic({ seen: readSeen(s), notes: NO_NOTES }), null);
  assert.equal(planAutomatic({ seen: readSeen(s), notes: notes("0.3.54") }), null);
  // No version number yet: only on demand.
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes(null, "A. B.") }),
    null,
  );
  const manual = whatsNewPlan(notes(null, "A. B."));
  assert.equal(manual.title, "New in this version");
  assert.equal(whatsNewPlan(NO_NOTES), null);
});

test("closing the tour by hand marks it seen, the notes by hand mark the version", () => {
  const s = store();
  markSeen(s, welcomePlan());
  assert.equal(readSeen(s).welcome, true);
  assert.deepEqual(readSeen(s).versions, []);
  markSeen(s, whatsNewPlan(notes("0.3.54", "A. B.")));
  markSeen(s, whatsNewPlan(notes("0.3.54", "A. B.")));
  assert.deepEqual(readSeen(s).versions, ["0.3.54"]);
});

test("storage that is missing, broken or refusing never throws", () => {
  assert.deepEqual(readSeen(null), { welcome: false, versions: [], muted: false });
  markSeen(null, welcomePlan());
  setMuted(null, true);
  const s = store();
  s.raw.set(SEEN_KEY, "{not json");
  assert.equal(readSeen(s).welcome, false);
  s.raw.set(SEEN_KEY, JSON.stringify({ welcome: true, versions: ["x", 3, "0.3.1"], muted: "yes" }));
  assert.deepEqual(readSeen(s), { welcome: true, versions: ["x", "0.3.1"], muted: false });
  // A version that is not one is skipped, not thrown over.
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: notes("0.3.2", "A. B.") }).version,
    "0.3.2",
  );
  const refusing = {
    getItem: () => {
      throw new Error("blocked");
    },
    setItem: () => {
      throw new Error("blocked");
    },
    removeItem: () => {
      throw new Error("blocked");
    },
  };
  assert.equal(readSeen(refusing).welcome, false);
  markSeen(refusing, welcomePlan());
  setMuted(refusing, true);
});

test("a browser that refuses its storage gives no store, and nothing breaks", () => {
  const original = globalThis.window;
  try {
    // Blocked site data: even reading `localStorage` throws.
    globalThis.window = {
      get localStorage() {
        throw new Error("SecurityError");
      },
    };
    assert.equal(safeStore(), null);
    // Storage that cannot be written (full, a private tab).
    globalThis.window = {
      localStorage: {
        getItem: () => null,
        setItem: () => {
          throw new Error("QuotaExceededError");
        },
        removeItem() {},
      },
    };
    assert.equal(safeStore(), null);
    // Storage that works is used, and the probe leaves nothing behind.
    const kept = new Map();
    globalThis.window = {
      localStorage: {
        getItem: (k) => kept.get(k) ?? null,
        setItem: (k, v) => kept.set(k, v),
        removeItem: (k) => kept.delete(k),
      },
    };
    assert.ok(safeStore());
    assert.equal(kept.size, 0);
  } finally {
    if (original === undefined) delete globalThis.window;
    else globalThis.window = original;
  }
});

test("the step list marks where the card is", () => {
  const plan = welcomePlan();
  const states = stepStates(plan, 2);
  assert.equal(states.length, plan.cards.length);
  assert.deepEqual(states.slice(0, 4), ["done", "done", "active", "pending"]);
});

// ---- the copy and the places it points at ----------------------------------

test("the tour has a short title, a line to read and a place to show for every card", () => {
  assert.ok(WELCOME.length >= 5 && WELCOME.length <= 8);
  for (const c of WELCOME) {
    assert.ok(c.title.split(/\s+/).length <= 5, `${c.id}: title is short`);
    assert.ok(c.text.length > 0 && c.text.length <= 140, `${c.id}: text`);
    assert.ok(c.spot && `${c.spot.tab}/${c.spot.id}` in PANELS, `${c.id}: spot`);
    assert.ok(c.wiki, `${c.id}: help chapter`);
  }
  assert.equal(new Set(WELCOME.map((c) => c.id)).size, WELCOME.length);
});

test("the newest changelog section reads as cards", () => {
  const found = newestNotes(read("../../CHANGELOG.md"));
  assert.ok(found.bullets.length > 0, "the newest section has an In short list");
  for (const bullet of found.bullets) {
    const { title, hint } = parseBullet(bullet);
    assert.ok(title.length > 0 && title.length <= 60, `title of ${bullet}`);
    if (hint) assert.ok(hint in PANELS, `${hint} is a known panel`);
    // The hint is the last thing and only one; nothing else in brackets.
    assert.doesNotMatch(withoutHint(bullet), /\[[a-z]+\/[a-z0-9-]+\]/);
  }
});

/** The text of every .ts/.tsx file under a directory. */
function sourceFiles(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...sourceFiles(path));
    else if (/\.tsx?$/.test(name)) out.push(readFileSync(path, "utf8"));
  }
  return out;
}

test("every panel a card points at exists in the console and has a chapter in the help", () => {
  const code = sourceFiles(
    fileURLToPath(new URL("../src", import.meta.url)),
  ).join("\n");
  const wiki = read("../public/wiki.html");
  const ids = new Set(
    [...code.matchAll(/\bid="([a-z][a-z0-9-]*)"/g)].map((m) => m[1]),
  );
  for (const [hint, panel] of Object.entries(PANELS)) {
    const [tab, id] = hint.split("/");
    assert.ok(["live", "videos", "settings", "system"].includes(tab), hint);
    assert.ok(ids.has(id), `${hint}: no id="${id}" in the console`);
    assert.ok(
      wiki.includes(`id="${panel.wiki}"`),
      `${hint}: no #${panel.wiki} in the help`,
    );
  }
  for (const c of WELCOME)
    assert.ok(wiki.includes(`id="${c.wiki}"`), `${c.id}: no #${c.wiki} in the help`);
});

// ---- a phone that skipped versions ------------------------------------------

test("the last releases with a short list are read, the build before them first", () => {
  const changelog = [
    "## Unreleased\n\n### In short\n\n- U. Text.\n",
    "## 0.3.54\n\n### In short\n\n- A. Text.\n- A2. Text.\n",
    "## 0.3.53\n\n- No short list here.\n",
    "## 0.3.52\n\n### In short\n\n- B. Text.\n\n### Details\n\n- Not a card.\n",
    "## 0.3.28 (repackaged)\n\n### In short\n\n- Not a version of its own.\n",
    "## 0.3.1\n\n### In short\n\n- C. Text.\n",
  ].join("\n");
  const all = recentNotes(changelog, 5);
  assert.deepEqual(
    all.map((r) => r.version),
    [null, "0.3.54", "0.3.52", "0.3.1"],
  );
  assert.deepEqual(all[1].bullets, ["A. Text.", "A2. Text."]);
  assert.deepEqual(all[2].bullets, ["B. Text."]);
  // Only so many numbered versions; the unreleased build does not count.
  assert.deepEqual(
    recentNotes(changelog, 2).map((r) => r.version),
    [null, "0.3.54", "0.3.52"],
  );
  // A released build has no unnumbered section in front.
  assert.deepEqual(
    recentNotes(changelog.replace("## Unreleased", "## 0.3.55"), 1).map(
      (r) => r.version,
    ),
    ["0.3.55"],
  );
  assert.deepEqual(recentNotes("", 5), []);
});

test("a phone that skipped releases gets every note since the last it saw", () => {
  const releases = [
    notes("0.3.54", "A. a.", "A2. a2."),
    notes("0.3.53", "B. b."),
    notes("0.3.52", "C. c."),
    notes("0.3.50", "D. d."),
    notes("0.3.49", "Old. already seen."),
  ];
  const s = store();
  markSeen(s, welcomePlan("0.3.49"));
  const plan = planAutomatic({
    seen: readSeen(s),
    notes: releases[0],
    releases,
  });
  assert.equal(plan.mode, "whatnew");
  assert.equal(plan.title, "New since v0.3.49");
  // The newest release first, every card says which release it is from.
  assert.deepEqual(
    plan.cards.map((c) => [c.version, c.title]),
    [
      ["0.3.54", "A"],
      ["0.3.54", "A2"],
      ["0.3.53", "B"],
      ["0.3.52", "C"],
      ["0.3.50", "D"],
    ],
  );
  assert.equal(new Set(plan.cards.map((c) => c.id)).size, plan.cards.length);
  // What is on the phone is the newest release: nothing more is shown after it.
  assert.equal(plan.version, "0.3.54");
  markSeen(s, plan);
  assert.equal(
    planAutomatic({ seen: readSeen(s), notes: releases[0], releases }),
    null,
  );
});

test("one release since the last seen one is the plain sheet of this version", () => {
  const releases = [notes("0.3.54", "A. a."), notes("0.3.53", "B. b.")];
  const s = store();
  markSeen(s, welcomePlan("0.3.53"));
  const plan = planAutomatic({ seen: readSeen(s), notes: releases[0], releases });
  assert.equal(plan.title, "New in v0.3.54");
  assert.equal(plan.cards[0].version, undefined);
  // Without the list of releases, as before: this version's notes.
  const s2 = store();
  markSeen(s2, welcomePlan("0.3.40"));
  assert.equal(
    planAutomatic({ seen: readSeen(s2), notes: releases[0] }).title,
    "New in v0.3.54",
  );
  // A build without a number in the list, or releases without notes, count for nothing.
  const odd = [notes(null, "U. u."), notes("0.3.54", "A. a."), notes("0.3.52")];
  assert.equal(
    planAutomatic({ seen: readSeen(s2), notes: odd[1], releases: odd }).title,
    "New in v0.3.54",
  );
  // A phone that never saw the tour gets the tour, not the news.
  assert.equal(
    planAutomatic({ seen: readSeen(store()), notes: releases[0], releases }).mode,
    "welcome",
  );
});
