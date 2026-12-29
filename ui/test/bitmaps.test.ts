import assert from "node:assert/strict";
import { test } from "node:test";
import { bitmap, proportional, reduced } from "../src/bitmaps.ts";

test("a bitmap goes from the bottom to the top, and is white where nothing is", () => {
  // Red and nothing at the top, blue and half of black below.
  const data = Uint8Array.from([255, 0, 0, 255, 9, 9, 9, 0, 0, 0, 255, 255, 0, 0, 0, 128]);
  const made = bitmap({ width: 2, height: 2, data });
  assert.equal(made.length, 54 + 2 * 8);
  assert.deepEqual([...made.slice(0, 2)], [0x42, 0x4d]);
  const row = (at: number) => [...made.slice(54 + at * 8, 54 + at * 8 + 8)];
  assert.deepEqual(row(0), [255, 0, 0, 127, 127, 127, 0, 0]);
  assert.deepEqual(row(1), [0, 0, 255, 255, 255, 255, 0, 0]);
});

test("pictures keep their proportions", () => {
  assert.deepEqual(reduced(4000, 1000, 2000), [2000, 500]);
  assert.deepEqual(reduced(300, 200, 2000), [300, 200]);
  assert.deepEqual(proportional([0, 0], [100, -10], 2), [100, -50]);
  assert.deepEqual(proportional([0, 0], [-10, 100], 2), [-200, 100]);
});
