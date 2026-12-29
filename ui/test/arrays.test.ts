import assert from "node:assert/strict";
import { test } from "node:test";
import type { Point } from "../src/api.ts";
import { arrayCorners, motionsOf } from "../src/arrays.ts";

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

test("a paste array begins at the start, and goes along or around", () => {
  const linear = motionsOf({ type: "linear", count: 3, spacing: [100, -50] }, [10, 10], [510, 10], null);
  assert.deepEqual(linear.map(([m]) => m.type === "move" && m.by), [[500, 0], [600, -50], [700, -100]]);
  const layout = { type: "circular", count: 4, degrees: 90, rotate: true } as const;
  const around = motionsOf(layout, [0, 0], [1000, 0], [0, 0]);
  const last = around.map((motions) => motions.at(-1)!);
  const places = last.map((m) => (m.type === "move" ? m.by.map((v) => Math.round(v) + 0) : []));
  assert.deepEqual(places, [[1000, 0], [0, 1000], [-1000, 0], [0, -1000]]);
  assert.deepEqual(around[1][0], { type: "rotate", degrees: 90, around: [0, 0] });
  assert.equal(motionsOf({ ...layout, rotate: false }, [0, 0], [1, 0], [0, 0])[1].length, 1);
});
