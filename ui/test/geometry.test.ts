import assert from "node:assert/strict";
import { test } from "node:test";
import { angle, corner, distance, increment, outline, quarterCenter } from "../src/geometry.ts";

test("designators count up", () => {
  assert.equal(increment("9"), "10");
  assert.equal(increment("A09"), "A10");
  assert.equal(increment("D7"), "D8");
  assert.equal(increment("D7", 2), "D9");
  assert.equal(increment("A09", 5), "A14");
  assert.equal(increment("VCC", 3), "VCC");
});

test("lines turn corners as chosen", () => {
  assert.deepEqual(corner([0, 0], [100, 50], "90", false), [[100, 0]]);
  assert.deepEqual(corner([0, 0], [100, 50], "90", true), [[0, 50]]);
  assert.deepEqual(corner([0, 0], [100, 50], "45", false), [[50, 0]]);
  assert.deepEqual(corner([0, 0], [100, -50], "45", true), [[50, -50]]);
  // Nothing to turn.
  assert.deepEqual(corner([0, 0], [100, 0], "90", false), []);
  assert.deepEqual(corner([0, 0], [80, 80], "45", false), []);
  assert.deepEqual(corner([0, 0], [100, 50], "any", false), []);
});

test("arcs go counterclockwise, past zero if they have to", () => {
  const lines = outline([0, 0], 10, 10, 270, 90);
  const near = (p: [number, number], x: number, y: number) => Math.hypot(p[0] - x, p[1] - y) < 1e-9;
  assert.ok(near(lines[0][0], 0, -10));
  assert.ok(near(lines.at(-1)![1], 0, 10));
  assert.ok(lines.some(([p]) => near(p, 10, 0)), "through the right side");
});

test("an arc by its edge is a quarter of a circle, counterclockwise", () => {
  assert.deepEqual(quarterCenter([100, 0], [0, 100]), [0, 0]);
  for (const [start, end] of [[[3, 4], [90, -20]], [[0, 0], [-50, 10]], [[7, 7], [7, 80]]] as [number, number][][]) {
    const center = quarterCenter(start, end);
    assert.ok(Math.abs(distance(center, start) - distance(center, end)) < 1e-9);
    const sweep = (angle(center, end) - angle(center, start) + 360) % 360;
    assert.ok(Math.abs(sweep - 90) < 1e-9, String(sweep));
  }
});
