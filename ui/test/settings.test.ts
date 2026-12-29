import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULTS, read, write } from "../src/settings.ts";

test("settings that were kept come back", () => {
  const own = { ...DEFAULTS, removeLoops: false, boardSnap: 2.5, units: "mm" as const };
  assert.deepEqual(read(write(own)), own);
  assert.equal(write({ ...DEFAULTS }), "{}");
});

test("what makes no sense is left out", () => {
  assert.deepEqual(read(null), DEFAULTS);
  assert.deepEqual(read("not JSON"), DEFAULTS);
  assert.deepEqual(read("null"), DEFAULTS);
  assert.deepEqual(read('{"boardSnap":0,"sheetSnap":"x","clickClears":1,"other":true}'), DEFAULTS);
  assert.deepEqual(read('{"cursor":"huge"}'), DEFAULTS);
  assert.equal(read('{"cursor":"large90"}').cursor, "large90");
});

test("a board can only have colors that there are", () => {
  assert.equal(read('{"maskColor":"blue","finish":"silver"}').maskColor, "blue");
  const wrong = read('{"maskColor":"plaid","finish":"cheese"}');
  assert.deepEqual([wrong.maskColor, wrong.finish], ["green", "gold"]);
});
