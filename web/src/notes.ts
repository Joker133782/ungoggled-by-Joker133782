// What the console knows about its own release notes: the `### In short`
// bullets of the newest CHANGELOG section. The build reads them once
// (`rsbuild.config.ts`) and puts them into the bundle, so the notes always
// belong to the code that shows them, on every phone and for every way the
// Pi got its version (update, file, flashed image, hand-deploy).
//
// A bullet is written as "Short title. One or two sentences. [tab/id]":
// the first sentence is the card's title, the trailing `[tab/id]` says which
// panel "Show me" points at (and is dropped from `latest.json` and the wiki by
// `scripts/version.py`). Pure functions, so the build and the tests share them.

export type ReleaseNotes = {
  /** "0.3.54" once the section carries a version; null while it is "Unreleased". */
  version: string | null;
  /** The bullets as written, with the hint, markup removed. */
  bullets: string[];
};

export const NO_NOTES: ReleaseNotes = { version: null, bullets: [] };

/** The `## ` sections of a CHANGELOG, newest first, each without its `## `. */
function sectionsOf(changelog: string): string[] {
  return changelog.replace(/\r\n/g, "\n").split(/^## /m).slice(1);
}

/** The `### In short` bullets of the newest `## ` section of a CHANGELOG. */
export function newestNotes(changelog: string): ReleaseNotes {
  const section = sectionsOf(changelog)[0];
  return section ? notesOf(section) : NO_NOTES;
}

/**
 * The notes of the newest `count` released versions that have an `### In short`
 * list, newest first, and the build that is not released yet in front of them
 * (its heading is not a number). What a phone that skipped versions is shown.
 */
export function recentNotes(changelog: string, count = 5): ReleaseNotes[] {
  const found: ReleaseNotes[] = [];
  for (const [i, section] of sectionsOf(changelog).entries()) {
    const notes = notesOf(section);
    // Only the first section may be unnumbered ("0.3.28 (repackaged)" is not
    // a version of its own).
    if (!notes.bullets.length || (!notes.version && i > 0)) continue;
    found.push(notes);
    if (found.filter((n) => n.version).length === count) break;
  }
  return found;
}

function notesOf(section: string): ReleaseNotes {
  const heading = (section.split("\n")[0] ?? "").trim();
  const block = /^### In short[ \t]*\n([\s\S]*?)(?=^#{2,3} |(?![\s\S]))/m.exec(
    section,
  );
  if (!block) return NO_NOTES;
  const bullets = (block[1] ?? "")
    .split(/^- /m)
    .slice(1)
    .map((item) =>
      item
        .split(/\s+/)
        .filter(Boolean)
        .join(" ")
        .replace(/\*\*|`/g, ""),
    )
    .filter(Boolean);
  return {
    version: /^\d+\.\d+\.\d+$/.test(heading) ? heading : null,
    bullets,
  };
}

/** `[live/recording]` at the very end of a bullet. */
const HINT_AT_END = /\s*\[([a-z]+\/[a-z0-9-]+)\]\s*$/;

export type Note = {
  title: string;
  /** The rest of the bullet; may be empty. */
  text: string;
  /** "tab/id" of the panel the note is about, if it says one. */
  hint: string | null;
};

/** One bullet as a card's title, text and panel hint. A title is a heading,
 *  so its closing period goes; a leading "New:" is not part of it. */
export function parseBullet(bullet: string): Note {
  let rest = bullet.trim();
  let hint: string | null = null;
  const found = HINT_AT_END.exec(rest);
  if (found) {
    hint = found[1] ?? null;
    rest = rest.slice(0, found.index).trim();
  }
  rest = rest.replace(/^new:\s*/i, "");
  // The first sentence; its period goes, a question mark stays.
  const sentence = /[.?!]\s+(?=\S)/.exec(rest);
  if (!sentence) return { title: rest.replace(/\.$/, ""), text: "", hint };
  const mark = rest[sentence.index] === "." ? 0 : 1;
  return {
    title: rest.slice(0, sentence.index + mark),
    text: rest.slice(sentence.index + 1).trim(),
    hint,
  };
}

/** The same text without the hint: what `latest.json` and the wiki carry. */
export function withoutHint(bullet: string): string {
  return bullet.replace(HINT_AT_END, "");
}

/** A first sentence longer than this is no short title: an older package's
 *  plain bullet, shown as one text. */
const LONGEST_TITLE = 72;

/**
 * One bullet of a package's notes as a list entry. Packages carry the bullets
 * without their hint, so the hint (and with it the icon) comes from the same
 * bullet in `known`, the console's own notes, when it is there. Older packages
 * wrote plain bullets without a short title: those keep their whole text.
 */
export function listNote(bullet: string, known: string[] = []): Note {
  const note = parseBullet(bullet);
  if (!note.hint) {
    const plain = withoutHint(bullet).trim();
    const twin = known.find((k) => withoutHint(k).trim() === plain);
    if (twin) note.hint = parseBullet(twin).hint;
  }
  if (note.title.length > LONGEST_TITLE)
    return {
      title: "",
      text: withoutHint(bullet)
        .trim()
        .replace(/^new:\s*/i, ""),
      hint: note.hint,
    };
  return note;
}
