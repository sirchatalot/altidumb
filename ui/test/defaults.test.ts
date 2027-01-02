import assert from "node:assert/strict";
import test from "node:test";
import type { Value } from "../src/api";
import { canBeDefault, isDefaults, NO_DEFAULTS, withDefault, withoutDefaults } from "../src/defaults.ts";
import { DEFAULTS, read, write } from "../src/settings.ts";
import { length, setMetricDigits } from "../src/units.ts";

const wide: Value = { type: "length", value: 20 };
const narrow: Value = { type: "length", value: 5 };

test("a default is changed, added and taken away", () => {
  const one = withDefault(NO_DEFAULTS, "track", "Width", wide);
  const two = withDefault(one, "via", "Diameter", wide);
  assert.deepEqual(withDefault(two, "track", "Width", narrow).track, [["Width", narrow]]);
  assert.deepEqual(two.track, [["Width", wide]]);
  assert.deepEqual(withoutDefaults(two, "track"), { via: [["Diameter", wide]] });
});

test("what belongs to one object is no default", () => {
  for (const key of ["Net", "Designator", "Layer", "Location", "Corner", "Vertex2"]) {
    assert.ok(!canBeDefault(key), key);
  }
  for (const key of ["Width", "Diameter", "Text", "FontId"]) assert.ok(canBeDefault(key), key);
});

test("defaults are kept, and damaged ones are left out", () => {
  const boardDefaults = withDefault(NO_DEFAULTS, "track", "Width", wide);
  const kept = read(write({ ...DEFAULTS, boardDefaults, boardPermanent: true }));
  assert.deepEqual(kept.boardDefaults, boardDefaults);
  assert.equal(kept.boardPermanent, true);
  assert.ok(!write(DEFAULTS).includes("Defaults"));
  const damaged = [
    null,
    [],
    { track: 5 },
    { track: [["Width"]] },
    { track: [["Width", { type: "length" }]] },
    { track: [["Net", { type: "text", value: "GND" }]] },
  ];
  for (const sheetDefaults of damaged) {
    assert.ok(!isDefaults(sheetDefaults));
    assert.deepEqual(read(JSON.stringify({ sheetDefaults })).sheetDefaults, {});
  }
});

test("the cursor has a color, and metric lengths as many digits as wanted", () => {
  const kept = (text: object) => read(JSON.stringify(text));
  assert.equal(kept({ cursorColor: "#ff0000" }).cursorColor, "#ff0000");
  assert.equal(kept({ cursorColor: "red" }).cursorColor, DEFAULTS.cursorColor);
  for (const digits of [0, 7, 2.5, "3"]) assert.equal(kept({ metricDigits: digits }).metricDigits, 4);
  setMetricDigits(kept({ metricDigits: 2 }).metricDigits);
  assert.equal(length(10, "mm"), "0.25mm");
  assert.equal(length(10.1234, "mil"), "10.123mil");
  setMetricDigits(DEFAULTS.metricDigits);
  assert.equal(length(10, "mm"), "0.254mm");
});
