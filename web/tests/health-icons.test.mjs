import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { HEALTH_ICONS, healthIcon } from "../src/health-icons.ts";

test("every health row the server can send has its own icon", () => {
  const rust = readFileSync(
    new URL("../../src/health.rs", import.meta.url),
    "utf8",
  );
  const ids = new Set(
    [...rust.matchAll(/\brow\(\s*"([a-z_]+)"/g)].map((m) => m[1]),
  );
  assert.ok(ids.size >= 10, `found only ${[...ids]}`);
  for (const id of ids) assert.ok(id in HEALTH_ICONS, `no icon for ${id}`);
});

test("an unknown row gets the chip, not a crash", () => {
  assert.equal(healthIcon("power"), "bolt");
  assert.equal(healthIcon("something-new"), "chip");
  assert.equal(healthIcon("constructor"), "chip");
});
