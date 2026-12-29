import assert from "node:assert/strict";
import { test } from "node:test";
import { play, SOUNDS } from "../src/sounds.ts";

test("sounds are short, and not too loud", () => {
  for (const [name, tones] of Object.entries(SOUNDS)) {
    const end = Math.max(...tones.map((t) => t.at + t.for));
    assert.ok(end <= 0.55, `${name} takes ${end} s`);
    for (const t of tones) {
      assert.ok(t.loud > 0 && t.loud <= 0.5 && t.for >= 0.02, name);
      // Pitches glide by factors, so none can be zero.
      assert.ok(t.from >= 40 && (t.to ?? t.from) >= 40, name);
    }
  }
});

test("nothing happens while they are off, or on a machine without sound", () => {
  play("start");
});
