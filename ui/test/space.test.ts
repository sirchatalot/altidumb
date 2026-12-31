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
    const expectedSnap = metric ? 0.1 / 0.0254 : 5;
    assert.equal(before.pitch, expectedSnap);
    assert.equal(before.multiplier, 10);
    assert.equal(space.boardGrid.value.stepX, space.snapPitch.value);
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

test("Close Project respects Cancel and leaves unrelated tabs open", async () => {
  const app = await vite.ssrLoadModule("/ui/src/app.ts");
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const original = api.closeProject;
  after(() => (api.closeProject = original));
  let told = 0;
  api.closeProject = async () => void told++;
  const { variant, variants } = await vite.ssrLoadModule("/ui/src/variants.ts");
  const tab = (path: string, modified: boolean) => ({
    path, name: path, info: { state: { modified } }, id: path, view: { contentComponent: "document" },
  });
  const child = tab("Child.SchDoc", true);
  const board = tab("Board.PcbDoc", false);
  const loose = tab("Other.PcbDoc", true);
  const opened = { path: "Test.PrjPcb", documents: [child, board] };
  app.project.value = opened;
  app.documents.value = [child, board, loose];
  app.hierarchy.value = new Map([["Parent.SchDoc", [child.path]]]);
  variants.value = [{ name: "A" }];
  variant.value = "A";
  app.setLayout({
    panels: app.documents.value,
    getPanel: (id: string) => ({ id, api: { setActive() {} } }),
    removePanel: ({ id }: { id: string }) => {
      app.documents.value = app.documents.value.filter((tab: { id: string }) => tab.id !== id);
    },
  });
  const asked: string[] = [];
  app.setAskToSave(async (name: string) => { asked.push(name); return null; });
  await app.closeProject();
  assert.equal(app.project.value, opened);
  assert.equal(app.documents.value.length, 3);
  assert.equal(told, 0);
  app.setAskToSave(async (name: string) => { asked.push(name); return false; });
  await app.closeProject();
  assert.deepEqual(asked, [child.path, child.path]);
  assert.deepEqual(app.documents.value, [loose]);
  assert.equal(app.project.value, null);
  assert.equal(told, 1);
  assert.equal(app.hierarchy.value.size, 0);
  assert.equal(variant.value, null);
  assert.deepEqual(variants.value, []);

  // The project can still be closed after all its own tabs have gone.
  app.project.value = opened;
  await app.closeProject();
  assert.equal(app.project.value, null);
  assert.deepEqual(app.documents.value, [loose]);
  assert.equal(asked.length, 2);
});

test("opening a project shows its open documents again, because they show its parameters", async () => {
  const app = await vite.ssrLoadModule("/ui/src/app.ts");
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const original = { ...api };
  const open = Space.open;
  Object.defineProperty(globalThis, "localStorage", {
    value: { getItem: () => null }, configurable: true,
  });
  const reloaded: unknown[] = [];
  Space.open = async (place: { path: string }) => ({
    place, selectedObjects: [7],
    reload: async (objects: number[]) => void reloaded.push([place.path, objects]),
  });
  const board = { name: "Board.PcbDoc", path: "Board.PcbDoc", exists: true, kind: "board" };
  api.openProject = async (path: string) => ({ path, documents: [board], parameters: [] });
  api.projectVariants = async () => [];
  api.hierarchy = async () => [];
  try {
    for (const path of [board.path, "Other.PcbDoc"]) {
      await app.spaceFor({ path, page: 0 }, { kind: "board", state: null });
    }
    await app.openPath("Test.PrjPcb");
    assert.deepEqual(reloaded, [[board.path, [7]]]);
  } finally {
    Object.assign(api, original);
    Space.open = open;
    app.project.value = null;
    Reflect.deleteProperty(globalThis, "localStorage");
  }
});

test("child sheets use project paths or the parent folder and ignore non-sheet links", async () => {
  const { childSheet } = await vite.ssrLoadModule("/ui/src/paths.ts");
  const parent = "/test/Root.SchDoc";
  const child = "/test/parts/Power.SchDoc";
  const project = { documents: [parent, child].map((path) => ({ path, kind: "schematic" })) };
  assert.equal(childSheet(parent, "POWER.schdoc", project), child);
  assert.equal(childSheet(parent, "parts\\Power.SchDoc", project), child);
  assert.equal(childSheet(parent, "Power.SchDoc", null), "/test/Power.SchDoc");
  const unrelated = { documents: [project.documents[1]] };
  assert.equal(childSheet(parent, "Power.SchDoc", unrelated), "/test/Power.SchDoc");
  project.documents.push({ path: "/test/other/Power.SchDoc", kind: "schematic" });
  assert.equal(childSheet(parent, "Power.SchDoc", project), null);
  assert.equal(childSheet(parent, "parts/Power.SchDoc", project), child);
  assert.equal(childSheet(parent, "Test.PrjPcb", project), null);
  assert.equal(childSheet(parent, "File Name", null), null);
  assert.equal(childSheet(parent, "..\\Other.SchDoc", null), null);
});

test("Tab pauses a live route and resumes at the same point with the edited sizes", async () => {
  const { routeTracks } = await vite.ssrLoadModule("/ui/src/tools/route.ts");
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const space = board();
  const start = [110, 70];
  const sizes = {
    width: 8, limits: [5, 12], via: { diameter: 24, hole: 10 },
    diameter_limits: [18, 32], hole_limits: [8, 14],
  };
  const original = { ...api };
  const previews: import("../src/api").RouteRequest[] = [];
  api.routeStart = async () => ({ net: null, width: null, layers: [] });
  api.routeSizes = async () => sizes;
  api.preview = (_: unknown, edit: { request: import("../src/api").RouteRequest }) => {
    previews.push(edit.request);
    return new Promise(() => {});
  };
  const choose = space.choose.bind(space);
  let step = 0;
  space.choose = (prompt: string, options: object) => {
    step++;
    if (step === 1) return Promise.resolve(start);
    if (step > 2) return Promise.resolve(null);
    return choose(prompt, options);
  };
  api.route = async (_: unknown, request: import("../src/api").RouteRequest) => {
    previews.push(request);
    return { points: [] };
  };
  try {
    const work = routeTracks(space);
    await new Promise((done) => setImmediate(done));
    assert.ok(space.toolKey("Tab"));
    assert.equal(space.routing.value.width, 8);
    assert.ok(space.toolKey("Esc"));
    assert.equal(space.routing.value, null);
    assert.ok(space.choosing);
    assert.ok(space.toolKey("Tab"));
    space.finishPick([160, 75]);
    assert.ok(space.choosing);
    space.routing.value.resume({ width: 9, via: { diameter: 26, hole: 12 }, conflicts: "push" });
    assert.equal(space.routing.value, null);
    assert.ok(space.toolKey("*"));
    space.lookedAt = [160, 75];
    space.finishPick([160, 75]);
    await work;
    // The refused route starts another preview with the chosen width.
    assert.equal(previews.length, 3);
    assert.equal(previews[2].width, 9);
    assert.deepEqual(previews[1].from, start);
    assert.equal(previews[1].width, 9);
    assert.deepEqual(previews[1].via, { diameter: 26, hole: 12 });
    assert.equal(previews[1].conflicts, "push");
  } finally {
    Object.assign(api, original);
  }
});

test("measurements stay on their page and follow zoom, pan and board flips until cleared", () => {
  const space = board();
  space.measure([0, 0], [3, 4]);
  space.measure([10, 0], [10, -5]);
  space.stopTool();
  space.projectMeasurements();
  assert.equal(space.dimensions.value.length, 2);
  assert.equal(board().dimensions.value.length, 0);
  const [first, second] = space.dimensions.value;
  assert.deepEqual(first.from, [700, 450]);
  assert.deepEqual(first.to, [703, 446]);
  assert.equal(first.distance, 5);
  assert.deepEqual(second.to, [710, 455]);
  space.view = { x: 2, y: 1, scale: 10, mirrored: true };
  space.projectMeasurements();
  assert.deepEqual(space.dimensions.value[0].from, [720, 460]);
  assert.deepEqual(space.dimensions.value[0].to, [690, 420]);
  assert.equal(space.dimensions.value[0].distance, 5);
  space.camera = {};
  space.projectMeasurements();
  assert.equal(space.dimensions.value.length, 0);
  space.camera = null;
  space.projectMeasurements();
  assert.equal(space.dimensions.value.length, 2);
  space.clearMeasurements();
  space.projectMeasurements();
  assert.deepEqual(space.dimensions.value, []);
});

test("Shift+C keeps dimensions on Cancel and clears them only on confirmation", async () => {
  Object.defineProperty(globalThis, "window", { value: new EventTarget() });
  const { commands } = await vite.ssrLoadModule("/ui/src/commands.tsx");
  const { dialog } = await vite.ssrLoadModule("/ui/src/app.ts");
  const space = board();
  space.measure([10, 10], [60, 30]);
  space.measure([20, 50], [50, 90]);
  const clear = () => commands["filter.clear"].run(space);
  const cancelled = clear();
  assert.ok(dialog.value);
  dialog.value.props.onClose();
  await cancelled;
  assert.equal(space.dimensions.value.length, 2);
  const confirmed = clear();
  dialog.value.props.accept();
  await confirmed;
  assert.equal(space.dimensions.value.length, 0);
  await clear();
  assert.equal(dialog.value, null);
});

test("Shift+E cycles object snap modes during routing and Ctrl inhibits all snapping", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const space = board(false);
  space.setSnap(50);
  space.setLayer(1);
  const queried: (number | null)[] = [];
  const originalConnection = api.connection;
  api.connection = async (_place: unknown, _at: unknown, _reach: unknown, layer: number | null) => {
    queried.push(layer);
    // Simulate a pad hotspot at [13, 17] on Bottom Layer (32), none on Top Layer (1).
    return layer === null || layer === 32 ? [13, 17] : null;
  };
  try {
    // Start a pick with electrical + grid snap active (as Interactive Routing does).
    space.pointer.value = [14, 18];
    const first = space.choose("Route", { snap: true, electrical: true });
    await space.lookForConnection([14, 18]);
    assert.equal(queried.at(-1), null);
    // All Layers mode snaps to the hotspot [13, 17].
    assert.deepEqual(space.aimed([14, 18]), [13, 17]);

    // Holding Ctrl temporarily inhibits both hotspot and grid snapping.
    space.setCtrl(true);
    assert.deepEqual(space.aimed([14.25, 18.75]), [14.25, 18.75]);
    space.setCtrl(false);
    await space.lookForConnection([14, 18]);
    assert.deepEqual(space.aimed([14, 18]), [13, 17]);

    // Shift+E during routing cycles All Layers -> Current Layer -> Off -> All Layers.
    assert.equal(space.objectSnap.value, "all");
    assert.equal(space.toolKey("Shift+E"), true);
    assert.equal(space.objectSnap.value, "current");
    await space.lookForConnection([14, 18]);
    assert.equal(queried.at(-1), 1);
    // On Top Layer (1), the Bottom Layer pad is ignored, so it falls back to grid snap.
    assert.deepEqual(space.aimed([14, 18]), space.snapped([14, 18]));

    assert.equal(space.toolKey("Shift+E"), true);
    assert.equal(space.objectSnap.value, "off");
    const countBeforeOff = queried.length;
    await space.lookForConnection([14, 18]);
    assert.equal(queried.length, countBeforeOff);
    assert.deepEqual(space.aimed([14, 18]), space.snapped([14, 18]));

    // Holding Ctrl in Off mode also inhibits grid snapping on click confirmation.
    space.setCtrl(true);
    space.finishPick([14.25, 18.75]);
    assert.deepEqual(await first, [14.25, 18.75]);

    // Shift+E wraps back to All Layers.
    space.cycleObjectSnap();
    assert.equal(space.objectSnap.value, "all");
  } finally {
    api.connection = originalConnection;
  }
});

test("Ctrl+M Measure Distance enables snap grid and electrical hotspot snapping (#31)", async () => {
  const { commands } = await vite.ssrLoadModule("/ui/src/commands.tsx");
  const space = board(false);
  const seen: { snap?: boolean; electrical?: boolean }[] = [];
  space.choose = async (_prompt: string, options?: { snap?: boolean; electrical?: boolean }) => {
    seen.push({ snap: options?.snap, electrical: options?.electrical });
    if (seen.length === 1) return [0, 0];
    return null;
  };
  await commands["reports.measure"].run(space);
  assert.deepEqual(seen, [
    { snap: true, electrical: true },
    { snap: true, electrical: true },
  ]);
});

test("Cartesian Grid Editor supports asymmetric Step X/Y, display styles, and color shading", async () => {
  const { adjustHex, defaultBoardGrid } = await vite.ssrLoadModule("/ui/src/grid.ts");
  const space = board(false);
  const cfg = {
    ...defaultBoardGrid(10),
    stepX: 10,
    stepY: 25,
    linked: false,
    fine: "lines" as const,
    coarse: "dots" as const,
    multiplier: 2 as const,
    fineColor: "#406080",
    coarseColor: "#a0b0c0",
  };
  space.setBoardGrid(cfg);
  assert.equal(space.snapPitch.value, 10);
  assert.equal(space.snapPitchY.value, 25);
  // Datum is [20, 40], origin is [3, 5] -> user offset is [-17, -35].
  // Point [23, 52] in scene = [6, 17] in user -> snaps to [10, 25] in user = [27, 60] in scene.
  assert.deepEqual(space.snapped([23, 52]), [27, 60]);
  const drawn = space.grid();
  assert.equal(drawn.pitch, 10);
  assert.equal(drawn.pitchY, 25);
  assert.equal(drawn.fine, "lines");
  assert.equal(drawn.coarse, "dots");
  assert.equal(drawn.multiplier, 2);
  assert.equal(adjustHex("#808080", 24), "#989898");
  assert.equal(adjustHex("#101010", -40), "#000000");
});

test("WebGL grid fragment shader does not shadow GLSL built-in step()", async () => {
  const fs = await import("node:fs");
  const src = fs.readFileSync(new URL("../src/renderer.ts", import.meta.url), "utf8");
  const match = src.match(/const GRID_FRAGMENT = `([\s\S]*?)`;/);
  assert.ok(match, "GRID_FRAGMENT shader source not found");
  assert.doesNotMatch(match[1], /\buniform\s+\w+\s+step\s*;/);
});

test("Schematic grid follows Schematic - Grids preferences", async () => {
  const { set, DEFAULTS } = await vite.ssrLoadModule("/ui/src/settings.ts");
  const info = { layers: [], metric: false, datum: [0, 0], origin: [0, 0], area: [0, 0, 1000, 1000] };
  const space = new Space({ path: "Test.SchDoc", page: 0 }, "schematic", info, {}, true);
  try {
    set({ sheetGridStyle: "dots", sheetGridColor: "#ff0000", sheetVisibleGrid: 50 });
    const g = space.grid();
    assert.equal(g.pitch, 50);
    assert.equal(g.fine, "dots");
    assert.equal(g.color[0], 1);
    assert.equal(g.color[1], 0);
  } finally {
    set({
      sheetGridStyle: DEFAULTS.sheetGridStyle,
      sheetGridColor: DEFAULTS.sheetGridColor,
      sheetVisibleGrid: DEFAULTS.sheetVisibleGrid,
    });
  }
});
