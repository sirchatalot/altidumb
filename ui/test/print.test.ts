import assert from "node:assert/strict";
import { test } from "node:test";
import { FIRST, toOptions, usualPaper } from "../src/papers.ts";

test("paper is what is usual where the user is", () => {
  assert.equal(usualPaper("en-US"), "Letter");
  assert.equal(usualPaper("fr-CA"), "Letter");
  assert.equal(usualPaper("de-DE"), "A4");
  assert.equal(usualPaper("zh-CN"), "A4");
  assert.equal(usualPaper("en"), "A4");
});

test("the scale is asked for in percent, and only counts if the drawing isn't made to fit", () => {
  assert.equal(toOptions(FIRST).paper, null);
  const a3 = { ...FIRST, size: "A3", scale: 50 };
  assert.deepEqual(toOptions(a3).paper, { width: 297, height: 420, scale: null });
  assert.deepEqual(toOptions({ ...a3, fits: false }).paper, { width: 297, height: 420, scale: 0.5 });
  assert.ok(!("size" in toOptions(a3)));
});
