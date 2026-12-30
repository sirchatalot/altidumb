import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createServer } from "vite";

// Let Vite resolve the editor's imports, without starting a web server or a file watcher.
const vite = await createServer({
  configFile: false,
  server: { middlewareMode: true, ws: false, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
});
after(() => vite.close());
const { Space } = await vite.ssrLoadModule("/ui/src/space.ts");
Object.defineProperty(globalThis, "devicePixelRatio", { value: 1 });

function board(metric = true) {
  const layers = [0, 32, 1, 33].map((id) => ({
    id, shown: true, used: true, group: id === 1 || id === 32 ? "signal" : "other",
  }));
  const info = { layers, metric, datum: [20, 40], origin: [3, 5] };
  const space = new Space({ path: "Test.PcbDoc", page: 0 }, "board", info, {}, true);
  space.redraw = () => {};
  return space;
}

test("Q changes the units without moving the visible or snap grid", () => {
  for (const metric of [true, false]) {
    const space = board(metric);
    const before = space.grid();
    assert.equal(before.pitch, metric ? 1 / 0.0254 : 50);
    assert.deepEqual(before.offset, [17, 35]);
    const snap = space.snapped([14, 29]);
    const units = space.units.value;
    space.toggleUnits();
    assert.notEqual(space.units.value, units);
    assert.deepEqual(space.grid(), before);
    assert.deepEqual(space.snapped([14, 29]), snap);
  }
});

test("Single Layer Mode draws active copper over dimmed silkscreen", () => {
  const space = board();
  const order = () => space.styles().map(({ id }: { id: number }) => id);
  assert.deepEqual(order(), [0, 32, 1, 33]);
  for (const mode of ["gray", "mono"]) {
    space.singleLayer = mode;
    assert.deepEqual(order(), [0, 32, 33, 1]);
  }
  space.singleLayer = "hide";
  assert.deepEqual(order(), [0, 1]);
});

test("Shift+Tab uses the layers still visible at the last click", async () => {
  const space = board();
  space.hit = async () => space.clickable().filter((id: number) => [1, 32].includes(id))
    .reverse().map((object: number) => ({ object }));
  space.select = async (objects: number[]) => { space.selected = objects; };
  await space.click([1, 2], {});
  assert.deepEqual(space.selectedObjects, [1]);
  await space.selectNext();
  assert.deepEqual(space.selectedObjects, [32]);
  await space.selectNext();
  space.showLayers([32], false);
  await space.selectNext();
  assert.deepEqual(space.selectedObjects, [1]);
  space.showLayers([32], true);
  space.singleLayer = "hide";
  await space.selectNext();
  assert.deepEqual(space.selectedObjects, [1]);
});
