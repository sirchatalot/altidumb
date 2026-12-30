import assert from "node:assert/strict";
import { test } from "node:test";
import type { Point } from "../src/api.ts";
import {
  type CornerWay,
  cornerChange,
  nearestOn,
  nextCornerWay,
  nextSideWay,
  sideChange,
  stepped,
} from "../src/outline.ts";

test("Shift+Space goes through the modes in Altium's order", () => {
  const ways: CornerWay[] = ["move"];
  for (let i = 0; i < 3; i++) ways.push(nextCornerWay(ways[i]));
  assert.deepEqual(ways, ["move", "segment", "arc", "move"]);
  assert.equal(nextSideWay("move"), "break");
  assert.equal(nextSideWay("incurvate"), "move");
});

test("each mode asks the engine for its own change", () => {
  const to: Point = [1, 2];
  assert.deepEqual(cornerChange("move", 3, to, 50), { type: "reshape", handle: 3, to });
  assert.deepEqual(cornerChange("arc", 3, to, 50), { type: "cut", handle: 3, to, size: 50, round: true });
  assert.deepEqual(cornerChange("segment", 3, to, 50), { type: "cut", handle: 3, to, size: 50, round: false });
  assert.deepEqual(sideChange("break", 3, to), { type: "split", handle: 3, to });
  assert.deepEqual(sideChange("incurvate", 3, to), { type: "bow", handle: 3, to });
});

test("comma and period change the size by the documented steps", () => {
  assert.equal(stepped(50, 1, false, "mil"), 51);
  assert.equal(stepped(50, -1, true, "mil"), 40);
  assert.ok(Math.abs(stepped(100, 1, true, "mm") - 110) < 1e-9);
  assert.ok(Math.abs(stepped(100, -1, false, "mm") * 0.0254 - 2.515) < 1e-4);
  // It never becomes nothing.
  assert.equal(stepped(5, -1, true, "mil"), 10);
  assert.equal(stepped(1, -1, false, "mil"), 1);
});

test("the nearest point of a border is on a side, or a corner", () => {
  const ring: Point[] = [[0, 0], [100, 0], [100, 50], [0, 50]];
  assert.deepEqual(nearestOn(ring, [30, 4]), [30, 0]);
  assert.deepEqual(nearestOn(ring, [120, 70]), [100, 50]);
  // The side that closes it counts too.
  assert.deepEqual(nearestOn(ring, [-3, 20]), [0, 20]);
  assert.equal(nearestOn([], [0, 0]), null);
});
