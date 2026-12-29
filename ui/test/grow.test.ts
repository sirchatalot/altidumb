import assert from "node:assert/strict";
import { test } from "node:test";
import type { Reach } from "../src/api.ts";
import { grow, type Growth } from "../src/grow.ts";

const finds = (found: Partial<Record<Reach, number[]>>) => async (_: number[], reach: Reach) => found[reach] ?? [];

test("Tab goes from a segment to its layer, all layers, the pads, and back", async () => {
  const find = finds({
    physicalOnLayer: [2, 1, 3],
    physical: [1, 2, 3, 4, 5],
    physicalWithPads: [1, 2, 3, 4, 5, 9],
  });
  let state: Growth | null = null;
  let selected = [2];
  const seen: number[][] = [];
  for (let i = 0; i < 8; i++) {
    state = await grow(state, selected, find);
    selected = state.shown;
    seen.push([...selected].sort());
  }
  const round = [[1, 2, 3], [1, 2, 3, 4, 5], [1, 2, 3, 4, 5, 9], [2]];
  assert.deepEqual(seen, [...round, ...round]);
});

test("steps that add nothing are left out", async () => {
  // One segment between two pads.
  const find = finds({ physicalOnLayer: [7], physical: [7], physicalWithPads: [7, 8, 9] });
  const first = await grow(null, [7], find);
  assert.deepEqual(first.shown, [7, 8, 9]);
  assert.deepEqual((await grow(first, first.shown, find)).shown, [7]);
  // Nothing is connected at all.
  assert.deepEqual((await grow(null, [7], finds({}))).shown, [7]);
});

test("another selection is a new start", async () => {
  const find = async (objects: number[], reach: Reach) => (reach === "physicalOnLayer" ? [...objects, 50] : []);
  const first = await grow(null, [1], find);
  assert.deepEqual(first.shown, [1, 50]);
  const other = await grow(first, [4], find);
  assert.deepEqual([other.start, other.shown], [[4], [4, 50]]);
});
