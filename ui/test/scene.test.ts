import assert from "node:assert/strict";
import { test } from "node:test";
import { readScene, SHAPE_BYTES, updateScene } from "../src/scene.ts";

const NEW = 0xffffffff;

/** A shape that is told apart by its first number, and belongs to an object. */
const shape = (first: number, object: number) => [first, 0, 0, 0, 0, 0, 0, 0, object];
const pack = (...words: (number | number[])[]) => new Uint32Array(words.flat()).buffer;
const words = (bytes: Uint8Array) => [...new Uint32Array(bytes.slice().buffer)];

const picture = [1, 7, 0, 0, 0, 0, 5, 0x04030201, 5];
const whole = pack(1, 0, 2, 3, 2, shape(10, 0), shape(11, 1), 4, 1, shape(20, 2), 1, picture);

test("a whole drawing is read", () => {
  const scene = updateScene(null, whole);
  assert.equal(scene.number, 1);
  assert.deepEqual(scene.layers.map((l) => l.id), [3, 4]);
  assert.deepEqual(words(scene.layers[0].shapes), [shape(10, 0), shape(11, 1)].flat());
  assert.deepEqual([...scene.pictures[0].file], [1, 2, 3, 4, 5]);
  assert.equal(readScene(whole, 8).layers[1].shapes.length, SHAPE_BYTES);
});

test("only what changed is made anew", () => {
  const older = updateScene(null, whole);
  // Layer 3 gets a shape in front, so its others are shifted by one. Layer 4 stays, and layer -5 is new.
  const first = [3, 0, 3, 2, [NEW, 1, 0], [0, 2, 1], shape(9, 0)];
  const last = [-5, NEW, 1, 1, [NEW, 1, 0], shape(30, 4)];
  const scene = updateScene(older, pack(2, 1, 3, ...first, 4, 1, 1, 1, [0, 1, 0], ...last, 1));
  assert.deepEqual(scene.layers.map((l) => l.id), [3, 4, -5]);
  assert.deepEqual(words(scene.layers[0].shapes), [shape(9, 0), shape(10, 1), shape(11, 2)].flat());
  assert.equal(scene.layers[1], older.layers[1]);
  assert.deepEqual(words(scene.layers[2].shapes), shape(30, 4));
  assert.equal(scene.pictures, older.pictures);
  // The older one is as it was.
  assert.deepEqual(words(older.layers[0].shapes), [shape(10, 0), shape(11, 1)].flat());
});

test("numbers are shifted down, and a layer that lost shapes isn't taken for the same", () => {
  const older = updateScene(null, whole);
  const fewer = updateScene(older, pack(2, 1, 1, 3, 0, 1, 1, [0, 1, 0], 0, 0));
  assert.deepEqual(words(fewer.layers[0].shapes), shape(10, 0));
  assert.deepEqual(fewer.pictures, []);
  const later = updateScene(older, pack(2, 1, 1, 3, 0, 1, 1, [1, 1, NEW], 1));
  assert.deepEqual(words(later.layers[0].shapes), shape(11, 0));
});
