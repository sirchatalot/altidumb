import assert from "node:assert/strict";
import { test } from "node:test";
import { Held } from "../src/held.ts";

test("what is let go stays in its new place until the change is made", () => {
  const held = new Held<string>();
  assert.deepEqual(held.draw({ shapes: "R1", from: [100, 100] }, [150, 80])?.by, [50, -20]);
  assert.equal(held.waiting, null);
  held.letGo([7, 8]);
  assert.equal(held.waiting?.shapes, "R1");
  assert.deepEqual(held.waiting?.by, [50, -20]);
  assert.deepEqual(held.hidden, [7, 8]);
  assert.equal(held.clear(), true);
  assert.equal(held.waiting, null);
  assert.deepEqual(held.hidden, []);
});

test("objects come back if nothing stands for them", () => {
  const held = new Held<string>();
  held.draw({ shapes: "R1", from: [0, 0] }, [10, 0]);
  // The last preview failed, so nothing was drawn.
  held.draw(null, [20, 0]);
  held.letGo([7]);
  assert.equal(held.waiting, null);
  assert.deepEqual(held.hidden, []);
});

test("nothing is left of an earlier move", () => {
  const held = new Held<string>();
  held.draw({ shapes: "R1", from: [0, 0] }, [10, 0]);
  assert.equal(held.clear(), false);
  held.letGo([7]);
  assert.equal(held.waiting, null);
});
