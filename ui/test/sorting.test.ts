import assert from "node:assert/strict";
import { test } from "node:test";
import { clicked, findTyped, keyOf, sorted } from "../src/sorting.ts";

test("names are sorted as people do, and numbers by size", () => {
  const names = ["R10", "c1", "R2", "C1", "Alpha"];
  assert.deepEqual(sorted(names, (n) => n), ["Alpha", "c1", "C1", "R2", "R10"]);
  assert.deepEqual(sorted(names, (n) => n, true), ["R10", "R2", "c1", "C1", "Alpha"]);
  assert.deepEqual(sorted([10, -5, 9], (n) => n), [-5, 9, 10]);
  const black = keyOf({ type: "color", value: [0, 0, 0] });
  assert.ok(black < keyOf({ type: "color", value: [0, 0, 128] }));
});

test("a second click on a header turns the order around", () => {
  const first = clicked({ column: "Name", down: true }, "Color");
  assert.deepEqual(first, { column: "Color", down: false });
  assert.deepEqual(clicked(first, "Color"), { column: "Color", down: true });
  assert.deepEqual(clicked(clicked(first, "Color"), "Color"), first);
});

test("typing finds what begins with it first", () => {
  const names = ["CAP_SMD", "MCU", "SMD_LED", "smd_res"];
  assert.equal(findTyped(names, "smd"), 2);
  assert.equal(findTyped(names, "smd_r"), 3);
  assert.equal(findTyped(names, "p_s"), 0);
  assert.equal(findTyped(names, "x"), -1);
});
