import { test } from "node:test";
import assert from "node:assert/strict";
import { chosenSizes, routingLengths } from "../src/routing.ts";

import type { RouteSizes } from "../src/api";

const sizes: RouteSizes = {
  width: 8, limits: [5, 12], via: { diameter: 24, hole: 10 },
  diameter_limits: [18, 32], hole_limits: [8, 20],
};

test("interactive routing checks width, diameter, drill and the copper around it", () => {
  const read = (width: string, diameter: string, hole: string) =>
    routingLengths({ width, diameter, hole }, "mil", sizes);
  assert.deepEqual(read("0,254mm", "18", "8"), { width: 10, diameter: 18, hole: 8 });
  assert.equal(read("4", "24", "10").width, null);
  assert.equal(read("13", "24", "10").width, null);
  assert.equal(read("5", "17", "10").diameter, null);
  assert.equal(read("5", "33", "10").diameter, null);
  assert.equal(read("5", "24", "7").hole, null);
  assert.equal(read("5", "24", "21").hole, null);
  assert.equal(read("5", "18", "18").hole, null);
  assert.equal(read("5", "18", "19").hole, null);
  assert.equal(read("oops", "18", "10").width, null);
});

test("only sizes that were changed stay the same on other layers", () => {
  const shown = { width: 8, via: { diameter: 24, hole: 10 } };
  const chosen = (width: number, diameter: number, hole: number) =>
    chosenSizes(shown, { width, via: { diameter, hole }, conflicts: "push" });
  assert.deepEqual(chosen(8, 24, 10), { width: null, via: null });
  assert.deepEqual(chosen(9, 24, 10), { width: 9, via: null });
  assert.deepEqual(chosen(8, 24, 12), { width: null, via: { diameter: 24, hole: 12 } });
});
