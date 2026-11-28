import { test } from "node:test";
import assert from "node:assert/strict";
import { listNote } from "../src/notes.ts";

const known = [
  "Test my goggles. On the Live tab. [live/goggles-test-link]",
  "A Pi health panel. Power, heat and card space. [system/health]",
];

test("a bullet keeps its own hint", () => {
  assert.deepEqual(listNote("Rename the Wi-Fi. Tap a network. [settings/wifi-panel]"), {
    title: "Rename the Wi-Fi",
    text: "Tap a network.",
    hint: "settings/wifi-panel",
  });
});

test("a package bullet without hint borrows it from the console's notes", () => {
  assert.deepEqual(listNote("A Pi health panel. Power, heat and card space.", known), {
    title: "A Pi health panel",
    text: "Power, heat and card space.",
    hint: "system/health",
  });
  assert.equal(listNote("Something else. Text.", known).hint, null);
});

test("an older plain bullet stays one text", () => {
  const long =
    "The spectator stream now restarts by itself when the goggles reconnect after a short drop. Nothing to do.";
  assert.deepEqual(listNote(long), { title: "", text: long, hint: null });
  assert.deepEqual(listNote("Fixed a rare hang."), {
    title: "Fixed a rare hang",
    text: "",
    hint: null,
  });
});
