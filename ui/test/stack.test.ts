import assert from "node:assert/strict";
import { test } from "node:test";
import type { StackLayer } from "../src/api.ts";
import {
  addLayer,
  changeLayer,
  isSymmetric,
  keeps,
  moveLayer,
  removeLayer,
  totalThickness,
} from "../src/stack.ts";

let id = 0;
const layer = (kind: StackLayer["kind"], name: string, thickness: number | null): StackLayer => ({
  id: ++id,
  kind,
  name,
  thickness,
  material: null,
  constant: null,
  loss: null,
  net: null,
});

const two = [
  layer("overlay", "Top Overlay", null),
  layer("solderMask", "Top Solder", 0.4),
  layer("signal", "Top Layer", 1.4),
  layer("core", "Dielectric 1", 12.6),
  layer("signal", "Bottom Layer", 1.4),
  layer("solderMask", "Bottom Solder", 0.4),
  layer("overlay", "Bottom Overlay", null),
];
const names = (stack: StackLayer[]) => stack.slice(2, -2).map((l) => l.name);
/** Whether copper and dielectrics take turns. */
const isSound = (stack: StackLayer[]) =>
  stack.slice(2, -2).every((l, i) => (l.kind === "signal" || l.kind === "plane") === (i % 2 === 0));

test("four layers are made from two as in Altium's preset", () => {
  const [four, at] = addLayer(two, 2, "signal", false, true);
  const wanted = ["Top Layer", "Dielectric 2", "Layer 1", "Dielectric 1", "Layer 2", "Dielectric 3"];
  assert.deepEqual(names(four), [...wanted, "Bottom Layer"]);
  assert.equal(four[at].name, "Layer 1");
  assert.ok(isSymmetric(four) && isSound(four));
  assert.equal(totalThickness(four).toFixed(3), "24.600");
});

test("layers can be added next to any other, on both sides", () => {
  const [four] = addLayer(two, 2, "signal", false, true);
  for (const start of [two, four]) {
    for (let at = 0; at < start.length; at++) {
      for (const above of [false, true]) {
        for (const symmetric of [false, true]) {
          const [all, place] = addLayer(start, at, "plane", above, symmetric);
          const where = `${start.length} ${at} ${above} ${symmetric}`;
          assert.equal(all.length, start.length + (symmetric ? 4 : 2), where);
          assert.ok(isSound(all), where);
          assert.equal(all[place].kind, "plane", where);
          assert.ok(!start.includes(all[place]), where);
          if (symmetric) assert.ok(isSymmetric(all), where);
          assert.equal(new Set(all.map((l) => l.name)).size, all.length, where);
          // Where there is a choice, it is on the side that was asked for.
          const own = all.indexOf(start[at]);
          if (at > 2 && at < start.length - 3) assert.equal(place < own, above, where);
        }
      }
    }
  }
});

test("removing gives back what was there before", () => {
  const [four, at] = addLayer(two, 2, "signal", false, true);
  assert.deepEqual(removeLayer(four, at, true), two);
  const [three, middle] = addLayer(two, 3, "signal", true, false);
  assert.equal(names(removeLayer(three, middle, false)).length, 3);
  assert.ok(isSound(removeLayer(three, middle, false)));
  for (const kept of [0, 1, 2, 3, 4, 6]) assert.ok(keeps(two, kept));
  assert.equal(keeps(four, at), null);
  assert.deepEqual(removeLayer(two, 3, false), two);
});

test("only inner layers move, and dielectrics stay where they are", () => {
  const [four, at] = addLayer(two, 2, "signal", false, true);
  const [moved, to] = moveLayer(four, at, 1);
  assert.equal(moved[to], four[at]);
  assert.ok(isSound(moved));
  assert.deepEqual(moveLayer(moved, to, -1), [four, at]);
  assert.deepEqual(moveLayer(four, at, -1), [four, at]);
  assert.deepEqual(moveLayer(four, 2, 1), [four, 2]);
});

test("a symmetric stack changes on both sides, except for names", () => {
  const [four, at] = addLayer(two, 2, "signal", false, true);
  const thick = changeLayer(four, at, { thickness: 0.7 }, true);
  assert.equal(thick.filter((l) => l.thickness === 0.7).length, 2);
  assert.ok(isSymmetric(thick));
  const named = changeLayer(four, at, { name: "Power" }, true);
  assert.equal(named.filter((l) => l.name === "Power").length, 1);
  assert.equal(changeLayer(four, at, { thickness: 0.7 }, false).filter((l) => l.thickness === 0.7).length, 1);
  const mask = changeLayer(four, 1, { thickness: 1 }, true);
  assert.deepEqual(mask.filter((l) => l.thickness === 1).map((l) => l.name), ["Top Solder", "Bottom Solder"]);
});
