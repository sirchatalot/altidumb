import assert from "node:assert/strict";
import { test } from "node:test";
import type { Point } from "../src/api.ts";
import { arrayCorners } from "../src/arrays.ts";

test("an array is as large as its boards and margins, and turns around its first corner", () => {
  const array = {
    document: "A.PcbDoc",
    size: [1000, 500] as Point,
    at: [200, 100] as Point,
    count: [3, 2] as Point,
    spacing: [1100, 600] as Point,
    rotation: 0,
  };
  assert.deepEqual(arrayCorners(array)[2], [200 + 3200, 100 + 1100]);
  const turned = arrayCorners({ ...array, rotation: 90 }).map((p) => p.map(Math.round));
  assert.deepEqual(turned, [
    [200, 100],
    [200, 3300],
    [-900, 3300],
    [-900, 100],
  ]);
});
