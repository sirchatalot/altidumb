import assert from "node:assert/strict";
import { test } from "node:test";
import { edgesAt, EdgeStay, type Panning, within } from "../src/autopan.ts";
import type { Point } from "../src/api.ts";

const SIZE: Point = [800, 600];
const how: Panning = { style: "jump", speed: 1000, pause: 100, step: 300, shiftStep: 900 };

test("the pointer is at an edge near it and past it", () => {
  assert.deepEqual(edgesAt([400, 300], SIZE), [0, 0]);
  assert.deepEqual(edgesAt([5, 300], SIZE), [-1, 0]);
  assert.deepEqual(edgesAt([900, 595], SIZE), [1, 1]);
  assert.deepEqual(edgesAt([400, -50], SIZE), [0, -1]);
});

/** How far all steps of a stay go together, looked at every 10 ms. */
function total(time: number, style: Panning["style"], at: Point, shift = false): Point {
  const stay = new EdgeStay(5000);
  const sum: Point = [0, 0];
  for (let now = 5000; now <= 5000 + time; now += 10) {
    const [x, y] = stay.pan(now, at, SIZE, { ...how, style }, 0.1, shift);
    sum[0] += x;
    sum[1] += y;
  }
  return sum.map((v) => Math.round(v)) as Point;
}

test("nothing moves when the pointer only passes the edge", () => {
  for (const style of ["jump", "adaptive", "recenter"] as const) {
    assert.deepEqual(total(240, style, [799, 300]), [0, 0]);
  }
});

test("steps follow each other with a pause, and are larger with Shift", () => {
  assert.deepEqual(total(250, "jump", [799, 300]), [30, 0]);
  assert.deepEqual(total(450, "jump", [799, 300]), [90, 0]);
  assert.deepEqual(total(450, "jump", [0, 599], true), [-270, 270]);
});

test("a constant speed doesn't depend on how often it is asked", () => {
  assert.deepEqual(total(1250, "adaptive", [0, 300]), [-1000, 0]);
  const stay = new EdgeStay(0);
  assert.deepEqual(stay.pan(1250, [0, 300], SIZE, { ...how, style: "adaptive" }, 0.1, false), [-1000, 0]);
});

test("the place at the pointer comes to the middle once", () => {
  assert.deepEqual(total(2000, "recenter", [799, 100]), [399, -200]);
});

test("the window stays at the sheet, and can come back to it", () => {
  const sheet = [0, 0, 1000, 800];
  assert.deepEqual(within([500, 400], [600, 900], sheet), [600, 800]);
  assert.deepEqual(within([1500, 400], [1600, 400], sheet), [1500, 400]);
  assert.deepEqual(within([1500, -300], [1400, -200], sheet), [1400, -200]);
});
