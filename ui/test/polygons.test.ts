import assert from "node:assert/strict";
import { test } from "node:test";
import type { PolygonEntry } from "../src/api.ts";
import { byArea, moved, reordered } from "../src/polygons.ts";

const polygon = (index: number, layer: number, order: number, area: number): PolygonEntry => ({
  index,
  layer,
  order,
  area,
  name: `P${index}`,
  net: null,
  shelved: false,
  locked: false,
  ignoreViolations: false,
  modified: false,
});
const all = reordered([
  polygon(0, 32, 5, 10),
  polygon(1, 1, 7, 900),
  polygon(2, 1, 2, 500),
  polygon(3, 1, 4, 20),
]);
const orders = (list: PolygonEntry[]) => list.map((p) => [p.index, p.order]);

test("polygons are listed by layer and in the order they are poured", () => {
  assert.deepEqual(orders(all), [[2, 2], [3, 4], [1, 7], [0, 5]]);
});

test("moving a polygon swaps the numbers of its layer only", () => {
  assert.deepEqual(orders(moved(all, 1, -1)), [[2, 2], [1, 4], [3, 7], [0, 5]]);
  // Not past the ends, and not to another layer.
  assert.equal(moved(all, 2, -1), all);
  assert.equal(moved(all, 1, 1), all);
  assert.equal(moved(all, 0, -1), all);
});

test("the smallest is poured first", () => {
  assert.deepEqual(orders(byArea(all)), [[3, 2], [2, 4], [1, 7], [0, 5]]);
});

test("numbers that are there twice are told apart", () => {
  const same = reordered([polygon(0, 1, 0, 9), polygon(1, 1, 0, 5), polygon(2, 1, 0, 1)]);
  assert.deepEqual(orders(byArea(same)), [[2, 0], [1, 1], [0, 2]]);
});
