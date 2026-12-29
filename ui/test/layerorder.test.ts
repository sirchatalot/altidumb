import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_ORDER, inOrder, isOrder, moved } from "../src/layerorder.ts";
import { DEFAULTS, read } from "../src/settings.ts";

// As the engine lists them, from the bottom up.
const LAYERS = [0, 58, 57, 38, 36, 34, 32, 84, 40, 39, 3, 2, 37, 35, 1, 33, 56, 74, 81, 82, 83, 85];
const drawn = (current: number, flipped = false, order = DEFAULT_ORDER) =>
  inOrder(LAYERS, { order, current, flipped });

test("silkscreen is over copper, whatever the current layer is", () => {
  for (const current of [1, 2, 32, 57]) {
    for (const flipped of [false, true]) {
      const all = drawn(current, flipped);
      const at = (layer: number) => all.indexOf(layer);
      assert.equal(all.length, LAYERS.length);
      for (const print of [33, 34]) {
        for (const copper of [1, 2, 3, 32, 39]) {
          assert.ok(at(print) > at(copper), `${print} over ${copper}`);
        }
      }
      // Pads with holes are over that, and the board is behind everything.
      assert.ok(at(74) > at(33) && at(81) > at(74));
      assert.equal(at(0), 0);
      assert.equal(all.at(-1), 83);
      assert.equal(at(84), at(32) + 1);
    }
  }
});

test("the current layer is over the other copper", () => {
  assert.deepEqual(
    drawn(32).filter((l) => l <= 32 && l > 0),
    [3, 2, 1, 32],
  );
  assert.deepEqual(
    drawn(1).filter((l) => l <= 32 && l > 0),
    [32, 3, 2, 1],
  );
  // One that is further in front anyway stays there.
  assert.deepEqual(drawn(33), drawn(74));
});

test("a flipped board shows its other side in front", () => {
  assert.deepEqual(
    drawn(57, true).filter((l) => l <= 38 && l > 0),
    [37, 38, 35, 36, 1, 2, 3, 32, 33, 34],
  );
  assert.deepEqual(
    drawn(57).filter((l) => l <= 38 && l > 0),
    [38, 37, 36, 35, 32, 3, 2, 1, 34, 33],
  );
});

test("the order can be changed, and is kept", () => {
  const order = moved(moved(DEFAULT_ORDER, "topOverlay", 1), "topOverlay", 1);
  assert.equal(moved(DEFAULT_ORDER, "multi", -1), DEFAULT_ORDER);
  assert.equal(moved(moved(DEFAULT_ORDER, "signal", 1), "signal", -1), DEFAULT_ORDER);
  assert.ok(isOrder(order));
  assert.equal(read(JSON.stringify({ layerOrder: order })).layerOrder, order);
  assert.equal(read('{"layerOrder":"multi,signal"}').layerOrder, DEFAULTS.layerOrder);
});
