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
Object.defineProperty(globalThis, "window", { value: new EventTarget() });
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

test("T, G, A (Repour All) prompts to restore when all polygons are shelved", async () => {
  const { commands } = await vite.ssrLoadModule("/ui/src/commands.tsx");
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const app = await vite.ssrLoadModule("/ui/src/app.ts");
  const space = board(false);

  const originalPolygons = api.polygons;
  const originalEdit = api.edit;
  const edits: unknown[] = [];
  api.edit = async (place: { path: string; page: number }, edit: unknown) => {
    edits.push(edit);
    return { document: { path: place.path, pages: [], state: { modified: true } }, page: place.page, objects: [] };
  };
  try {
    // When all polygons are shelved, Repour All opens a Yes/No prompt instead of throwing NoPolygon.
    const shelved = [{ index: 0, name: "GND", net: "GND", layer: 1, shelved: true, modified: false, area: 100 }];
    api.polygons = async () => shelved;
    const run = commands["polygons.repourAll"].run(space);
    await new Promise((r) => setTimeout(r, 10));
    assert.ok(app.dialog.value, "expected confirmation dialog when all polygons are shelved");
    app.dialog.value.props.accept();
    await run;
    assert.equal(edits.length, 1);
    assert.deepEqual(edits[0], {
      type: "polygons",
      polygons: [{ ...shelved[0], shelved: false }],
    });

    // When at least one polygon is unshelved, Repour All repours immediately without prompting.
    edits.length = 0;
    app.dialog.value = null;
    api.polygons = async () => [{ ...shelved[0], shelved: false }];
    await commands["polygons.repourAll"].run(space);
    assert.equal(app.dialog.value, null);
    assert.deepEqual(edits, [{ type: "repour", objects: null }]);
  } finally {
    app.dialog.value = null;
    api.polygons = originalPolygons;
    api.edit = originalEdit;
  }
});

test("3D board rotates with Shift+left-drag, Shift+right-drag, and Shift+trackpad drag", async () => {
  const { Camera } = await vite.ssrLoadModule("/ui/src/solid.ts");
  const space = board(false);
  const camera = new Camera();
  space.camera = camera;

  // Minimal DOM target shim to exercise Space.listen without a full browser DOM.
  type Handler = (ev: Record<string, unknown>) => void;
  const canvasListeners = new Map<string, Handler[]>();
  const windowListeners = new Map<string, Handler[]>();
  const prevAdd = window.addEventListener;
  const emit = (map: Map<string, Handler[]>, type: string, ev: Record<string, unknown>) => {
    for (const fn of map.get(type) ?? []) fn({ preventDefault() {}, ...ev });
  };
  window.addEventListener = ((type: string, fn: Handler) => {
    windowListeners.set(type, [...(windowListeners.get(type) ?? []), fn]);
  }) as typeof window.addEventListener;
  const fakeCanvas = {
    width: 800,
    height: 600,
    focus() {},
    setPointerCapture() {
      throw new Error("simulated WebKit capture rejection");
    },
    getBoundingClientRect: () => ({ left: 100, top: 50, width: 800, height: 600 }),
    addEventListener(type: string, fn: Handler) {
      canvasListeners.set(type, [...(canvasListeners.get(type) ?? []), fn]);
    },
  };
  const stop = (space as unknown as { listen(c: unknown): () => void }).listen(fakeCanvas);
  try {
    // Shift key on window shows the 3D sphere even before clicking the canvas.
    emit(windowListeners, "keydown", { key: "Shift", shiftKey: true, ctrlKey: false });
    assert.ok(space.sphere.value, "Shift should show the 3D directional sphere");

    // 1. Shift + Left-Drag (Mac trackpad click-drag) rotates the camera.
    const before1 = [...camera.toward];
    emit(canvasListeners, "pointerdown", { button: 0, pointerId: 1, clientX: 400, clientY: 300, shiftKey: true, ctrlKey: false });
    emit(windowListeners, "pointermove", { button: 0, clientX: 460, clientY: 340, shiftKey: true, ctrlKey: false });
    emit(windowListeners, "pointerup", { button: 0, clientX: 460, clientY: 340, shiftKey: true, ctrlKey: false });
    assert.notDeepEqual(camera.toward, before1, "Shift+left-drag should rotate 3D board");

    // 2. Shift + Right-Drag (even if setPointerCapture throws in WebKit) rotates the camera.
    const before2 = [...camera.toward];
    emit(canvasListeners, "pointerdown", { button: 2, pointerId: 2, clientX: 400, clientY: 300, shiftKey: true, ctrlKey: false });
    emit(windowListeners, "pointermove", { button: 2, clientX: 350, clientY: 260, shiftKey: true, ctrlKey: false });
    emit(windowListeners, "pointerup", { button: 2, clientX: 350, clientY: 260, shiftKey: true, ctrlKey: false });
    assert.notDeepEqual(camera.toward, before2, "Shift+right-drag should rotate 3D board");

    // 3. Shift + two-finger Mac trackpad wheel rotates the camera instead of panning.
    const before3 = [...camera.toward];
    emit(canvasListeners, "wheel", {
      deltaX: 12,
      deltaY: -18,
      deltaMode: 0,
      timeStamp: 1000,
      wheelDeltaY: 54,
      offsetX: 300,
      offsetY: 250,
      shiftKey: true,
      ctrlKey: false,
      metaKey: false,
      altKey: false,
    });
    assert.notDeepEqual(camera.toward, before3, "Shift+trackpad two-finger drag should rotate 3D board");
  } finally {
    stop();
    window.addEventListener = prevAdd;
  }
});

test("Ctrl+W toggles clearance boundaries during interactive routing", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { routeTracks } = await vite.ssrLoadModule("/ui/src/tools/route.ts");
  const space = board();
  const sizes = {
    width: 8,
    limits: [5, 20],
    via: { diameter: 24, hole: 12 },
    diameterLimits: [16, 40],
    holeLimits: [8, 20],
  };
  const original = { ...api };
  const boundariesSeen: boolean[] = [];
  api.routeStart = async () => ({ net: null, width: null, layers: [] });
  api.routeSizes = async () => sizes;
  api.preview = async (_: unknown, edit: { request: import("../src/api").RouteRequest }) => {
    boundariesSeen.push(Boolean(edit.request.boundaries));
    return { scene: new ArrayBuffer(12), sections: [], hidden: [] };
  };
  const choose = space.choose.bind(space);
  let step = 0;
  space.choose = (prompt: string, options: object) => {
    step++;
    if (step === 1) return Promise.resolve([10, 20]);
    if (step > 2) return Promise.resolve(null);
    return choose(prompt, options);
  };
  try {
    const work = routeTracks(space);
    await new Promise((done) => setImmediate(done));
    assert.ok(space.choosing);
    assert.equal(boundariesSeen[0], false);
    assert.ok(!space.mode.value.includes("Clearance Boundaries"));
    assert.ok(space.toolKey("Ctrl+W"));
    assert.ok(space.choosing, "Ctrl+W must not cancel active route");
    assert.ok(space.mode.value.includes("Clearance Boundaries"));
    space.pick?.ghost?.([10, 20]);
    await new Promise((done) => setImmediate(done));
    assert.equal(boundariesSeen.at(-1), true);
    assert.ok(space.toolKey("Ctrl+W"));
    assert.ok(!space.mode.value.includes("Clearance Boundaries"));
    space.cancelPick();
    await work;
  } finally {
    Object.assign(api, original);
  }
});

test("Ctrl that began a drag on a sheet still leaves it on the grid", () => {
  const info = { layers: [], metric: false, datum: [0, 0], origin: [0, 0] };
  const space = new Space({ path: "Test.SchDoc", page: 0 }, "schematic", info, {}, true);
  space.redraw = () => {};
  const at = [103, 58];
  const snapped = space.snapped(at);
  assert.notDeepEqual(snapped, at);
  void space.choose("", { snap: true });
  space.setCtrl(true);
  assert.deepEqual(space.aimed(at), at);
  space.isCtrlForDrag = true;
  space.setCtrl(true);
  assert.deepEqual(space.aimed(at), snapped);
  // Pressed again, it holds back the grid as always.
  space.setCtrl(false);
  space.setCtrl(true);
  assert.deepEqual(space.aimed(at), at);
});

test("PCB Selection Filter excludes unchecked object kinds in hit, area, and group selection (#35, #40, #41, #42)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { allSelectable, isKindSelectable, toggleAll, toggleCategory } = await vite.ssrLoadModule(
    "/ui/src/selectionFilter.ts",
  );
  const info = {
    layers: [{ id: 1, name: "Top Layer", group: "signal", shown: true, used: true, color: [200, 0, 0] }],
    metric: true,
    datum: [0, 0],
    origin: [0, 0],
  };
  const space = new Space({ path: "Board.PcbDoc", page: 0 }, "board", info, {}, true);
  space.redraw = () => {};
  const original = { hit: api.hit, selectArea: api.selectArea, selectGroup: api.selectGroup, describe: api.describe };
  const summaries = [
    { object: 1, kind: "3D Body", name: "Body1", net: null, owner: "U1", polygon: false },
    { object: 2, kind: "Component", name: "U1", net: null, owner: null, polygon: false },
    { object: 3, kind: "Track", name: "Track", net: "GND", owner: null, polygon: false },
    { object: 4, kind: "Region", name: "GND", net: "GND", owner: null, polygon: true },
    { object: 5, kind: "Polygon Pour Cutout", name: "", net: null, owner: null, polygon: false },
  ];
  const seenAreaCategories: (string[] | null)[] = [];
  const seenGroupCategories: (string[] | null)[] = [];
  api.hit = async () => summaries;
  api.selectArea = async (_p: unknown, _a: unknown, _t: unknown, _s: unknown, categories: string[] | null = null) => {
    seenAreaCategories.push(categories);
    // Simulate >200 tracks returned directly by the engine with no 200-item describe cap (#40).
    return categories?.includes("tracks") ? Array.from({ length: 250 }, (_, i) => 100 + i) : [2, 3];
  };
  api.selectGroup = async (_p: unknown, _g: unknown, _s: unknown, categories: string[] | null = null) => {
    seenGroupCategories.push(categories);
    return [3];
  };
  api.describe = async () => ({
    objects: [],
    kinds: {},
    sections: [],
    bounds: null,
    boxes: [],
    handles: [],
    sides: 0,
    members: [],
  });
  try {
    // Default All Objects includes everything.
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [1, 2, 3, 4, 5]);

    // Unchecking 3D Bodies excludes them from clicks, passes engine categories on area/group, and does not cap at 200 (#40, #41).
    space.setSelectionFilter(toggleCategory(allSelectable(), "bodies"));
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [2, 3, 4, 5]);
    assert.deepEqual((await space.hit([0, 0], false)).map((o: { object: number }) => o.object), [1, 2, 3, 4, 5]);
    await space.selectIn([0, 0, 100, 100], true);
    assert.equal(space.selectedObjects.length, 250);
    assert.equal(seenAreaCategories.at(-1)?.includes("bodies"), false);
    assert.equal(seenAreaCategories.at(-1)?.includes("tracks"), true);
    await space.selectGroup({ type: "outside", area: [0, 0, 10, 10] });
    assert.equal(seenGroupCategories.at(-1)?.includes("bodies"), false);

    // Enabling ONLY Polygons still selects poured polygon regions and Polygon Pour Cutouts (#42).
    const onlyPolygons = toggleCategory(toggleAll(allSelectable()), "polygons");
    space.setSelectionFilter(onlyPolygons);
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [4, 5]);
    assert.equal(isKindSelectable(onlyPolygons, "Region", true), true);
    assert.equal(isKindSelectable(onlyPolygons, "Region", false), false);
    assert.equal(isKindSelectable(onlyPolygons, "Polygon Pour Cutout", false), true);

    // All Objects toggle turns everything off, then back on.
    const none = toggleAll(allSelectable());
    space.setSelectionFilter(none);
    assert.deepEqual(await space.hit([0, 0]), []);
    space.setSelectionFilter(toggleAll(none));
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [1, 2, 3, 4, 5]);
  } finally {
    Object.assign(api, original);
  }
});

test("PCB Snap Options and bottom-left X/Y readout respect snap grid and Snap Distance (#35)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { length } = await vite.ssrLoadModule("/ui/src/units.ts");
  const info = {
    layers: [{ id: 1, name: "Top Layer", group: "signal", shown: true, used: true, color: [200, 0, 0] }],
    metric: true,
    datum: [0, 0],
    origin: [0, 0],
  };
  const space = new Space({ path: "Board.PcbDoc", page: 0 }, "board", info, {}, true);
  space.redraw = () => {};
  const step01mm = 0.1 / 0.0254;
  space.setSnap(step01mm);
  space.pointer.value = [51.743 / 0.0254, 51.76 / 0.0254];
  const [sx, sy] = space.toUser(space.displayedPointer());
  assert.equal(length(sx, "mm"), "51.7mm");
  assert.equal(length(sy, "mm"), "51.8mm");

  // Disabling grid snapping or holding Ctrl shows raw unsnapped coordinates.
  space.toggleSnap();
  const [ux, uy] = space.toUser(space.displayedPointer());
  assert.equal(length(ux, "mm"), "51.743mm");
  assert.equal(length(uy, "mm"), "51.76mm");
  space.toggleSnap();
  space.setCtrl(true);
  assert.equal(length(space.toUser(space.displayedPointer())[0], "mm"), "51.743mm");
  space.setCtrl(false);

  // Snap Options: PCB default Snap Distance is 10 mil, Object Hotspots mode, Objects for Snapping, and Snap Distance reach.
  assert.equal(space.snapDistance.value, 10);
  const { defaultSnapTargets, toggleSnapTarget } = await vite.ssrLoadModule("/ui/src/selectionFilter.ts");
  const original = { connection: api.connection };
  const calls: { reach: number; kinds: string[] | null }[] = [];
  api.connection = async (
    _place: unknown,
    _at: unknown,
    reach: number,
    _layer: unknown,
    kinds: string[] | null = null,
  ) => {
    calls.push({ reach, kinds });
    return [100, 100];
  };
  try {
    space.setObjectSnap("current");
    assert.equal(space.objectSnap.value, "current");
    space.setSnapDistance(15);
    assert.equal(space.snapDistance.value, 15);
    const noTexts = toggleSnapTarget(defaultSnapTargets(), "texts");
    space.setSnapTargets(noTexts);
    void space.choose("", { snap: true, electrical: true });
    await space.lookForConnection([90, 100]);
    assert.equal(calls.at(-1)?.reach, 15);
    assert.equal(calls.at(-1)?.kinds?.includes("pads"), true);
    assert.equal(calls.at(-1)?.kinds?.includes("texts"), false);
    assert.deepEqual(space.aimed([90, 100]), [100, 100]);
    // Outside the 15 mil snap distance, hotspot does not capture.
    assert.notDeepEqual(space.aimed([80, 100]), [100, 100]);
    space.cancelPick();
  } finally {
    Object.assign(api, original);
  }
});

test("Schematic Selection Filter and Snap Options filter hits and default Electrical Grid to 40 mil (#35)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { allSchSelectable, toggleAllSch, toggleSchCategory } = await vite.ssrLoadModule(
    "/ui/src/selectionFilter.ts",
  );
  const info = { layers: [], metric: false, datum: [0, 0], origin: [0, 0], area: [0, 0, 1000, 1000] };
  const space = new Space({ path: "Sheet.SchDoc", page: 0 }, "schematic", info, { layers: [] }, true);
  space.redraw = () => {};
  assert.equal(space.snapDistance.value, 40);
  assert.equal(space.electricalGridOn.value, true);

  // Shift+E on schematic toggles Electrical Grid on/off.
  space.cycleObjectSnap();
  assert.equal(space.electricalGridOn.value, false);
  space.cycleObjectSnap();
  assert.equal(space.electricalGridOn.value, true);

  const items = [
    { object: 1, kind: "Wire", name: "NET1", net: "NET1", owner: null },
    { object: 2, kind: "Part", name: "R1", net: null, owner: null },
    { object: 3, kind: "Pin", name: "R1-1", net: "NET1", owner: "R1" },
  ];
  const original = { hit: api.hit, selectArea: api.selectArea, describe: api.describe };
  api.hit = async () => items;
  let lastAreaCats: string[] | null = null;
  api.selectArea = async (_p: unknown, _a: unknown, _t: unknown, _s: unknown, categories: string[] | null = null) => {
    lastAreaCats = categories;
    return [3];
  };
  api.describe = async (_place: unknown, objects: number[]) => ({
    objects: items.filter((i) => objects.includes(i.object)),
    kinds: {},
    sections: [],
    bounds: null,
    boxes: [],
    handles: [],
    sides: 0,
    members: [],
  });
  try {
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [1, 2, 3]);
    // Unchecking Wires and Components leaves only Pins selectable.
    let filter = toggleSchCategory(allSchSelectable(), "wires");
    filter = toggleSchCategory(filter, "components");
    space.setSchSelectionFilter(filter);
    assert.deepEqual((await space.hit([0, 0])).map((o: { object: number }) => o.object), [3]);
    await space.selectIn([0, 0, 100, 100], true);
    assert.deepEqual(space.selectedObjects, [3]);
    assert.equal(lastAreaCats?.includes("pins"), true);
    assert.equal(lastAreaCats?.includes("wires"), false);
    space.setSchSelectionFilter(toggleAllSch(allSchSelectable()));
    assert.deepEqual(await space.hit([0, 0]), []);
  } finally {
    Object.assign(api, original);
  }
});

test("Single Layer Mode keeps ratsnest connections layer undimmed (#39)", () => {
  const layers = [
    { id: 1, shown: true, used: true, group: "signal" },
    { id: 32, shown: true, used: true, group: "signal" },
    { id: 85, shown: true, used: true, group: "other" },
  ];
  const space = new Space(
    { path: "Board.PcbDoc", page: 0 },
    "board",
    { layers, metric: true, datum: [0, 0], origin: [0, 0] },
    {},
    true,
  );
  for (const mode of ["gray", "mono", "hide"] as const) {
    space.singleLayer = mode;
    const conn = space.styles().find((s: { id: number }) => s.id === 85);
    assert.ok(conn, `ratsnest layer 85 must remain visible in ${mode} mode`);
    assert.equal(conn.tint, 0, `ratsnest layer 85 must not dim in ${mode} mode`);
  }
});

test("pendingPartSections maps schematic part fields for Tab editing before placement (#37)", async () => {
  const { pendingPartSections } = await vite.ssrLoadModule("/ui/src/tools/items.ts");
  const sections = [
    {
      title: "General",
      rows: [
        { name: "Designator", value: { type: "text", value: "R?" }, field: { record: 2, key: "Text" }, remove: null },
        { name: "Comment", value: { type: "text", value: "10k" }, field: { record: 3, key: "Text" }, remove: null },
        {
          name: "Description",
          value: { type: "text", value: "Resistor" },
          field: { record: 1, key: "ComponentDescription" },
          remove: null,
        },
        { name: "Library Reference", value: { type: "text", value: "RES" }, field: null, remove: null },
      ],
    },
    {
      title: "Location",
      rows: [
        { name: "(X/Y)", value: { type: "point", value: [0, 0] }, field: null, remove: null },
      ],
    },
    {
      title: "Parameters",
      rows: [
        { name: "Value", value: { type: "text", value: "10k" }, field: { record: 4, key: "Text" }, remove: 4 },
      ],
    },
  ];
  const mapped = pendingPartSections(sections);
  assert.deepEqual(mapped.map((s: { title: string }) => s.title), ["General", "Parameters"]);
  assert.equal(mapped[0].rows[0].field?.key, "Designator");
  assert.equal(mapped[0].rows[1].field?.key, "Comment");
  assert.equal(mapped[0].rows[2].field?.key, "ComponentDescription");
  assert.equal(mapped[0].rows[3].field, null);
  assert.equal(mapped[1].rows[0].field?.key, "Param:Value");
  assert.equal(mapped[1].rows[0].remove, null);
});

test("Interactive routing + and - skip non-signal layers and Num1..Num4 jump directly to signal layers (#49, #50)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { routeTracks } = await vite.ssrLoadModule("/ui/src/tools/route.ts");
  const original = { ...api };
  api.routeStart = async () => ({ net: "SIG", width: 8, layers: [1] });
  api.netObjects = async () => [];
  api.routeSizes = async () => ({
    width: 8,
    limits: [4, 50],
    via: { diameter: 20, hole: 10 },
    diameter_limits: [12, 100],
    hole_limits: [6, 50],
  });
  api.preview = () => new Promise(() => {});
  const layers = [
    { id: 1, name: "Top Layer", group: "signal", shown: true, used: true },
    { id: 2, name: "Mid-Layer 1", group: "signal", shown: true, used: true },
    { id: 3, name: "Mid-Layer 2", group: "signal", shown: true, used: true },
    { id: 32, name: "Bottom Layer", group: "signal", shown: true, used: true },
    { id: 33, name: "Top Overlay", group: "other", shown: true, used: true },
    { id: 57, name: "Mechanical 1", group: "mechanical", shown: true, used: true },
    { id: 85, name: "Connections", group: "other", shown: true, used: true },
  ];
  const space = new Space(
    { path: "FourLayer.PcbDoc", page: 0 },
    "board",
    { layers, metric: false, datum: [0, 0], origin: [0, 0] },
    {},
    true,
  );
  space.redraw = () => {};
  const choose = space.choose.bind(space);
  let step = 0;
  space.choose = (prompt: string, options: object) => {
    step++;
    if (step === 1) return Promise.resolve([0, 0]);
    return choose(prompt, options);
  };
  try {
    const running = routeTracks(space);
    await new Promise((done) => setImmediate(done));

    // + and - cycle only through signal layers (never Mechanical, Overlay, or Connections) (#49).
    assert.equal(space.currentLayer, 1);
    assert.equal(space.toolKey("+"), true);
    assert.equal(space.currentLayer, 2);
    assert.equal(space.toolKey("+"), true);
    assert.equal(space.currentLayer, 3);
    assert.equal(space.toolKey("+"), true);
    assert.equal(space.currentLayer, 32);
    assert.equal(space.toolKey("+"), true);
    assert.equal(space.currentLayer, 1);
    assert.equal(space.toolKey("-"), true);
    assert.equal(space.currentLayer, 32);

    // Exercise the keyboard dispatcher too. It normally treats Num2 as the 2D view key.
    const { handleKey } = await vite.ssrLoadModule("/ui/src/menu.ts");
    const { active } = await vite.ssrLoadModule("/ui/src/app.ts");
    const before = active.value;
    const globals = globalThis as Record<string, unknown>;
    const html = globals.HTMLElement;
    const select = globals.HTMLSelectElement;
    try {
      globals.HTMLElement = class {};
      globals.HTMLSelectElement = class {};
      active.value = space;
      handleKey({ code: "Numpad2", key: "2", target: null, preventDefault() {} });
      assert.equal(space.currentLayer, 2);
    } finally {
      active.value = before;
      if (html === undefined) delete globals.HTMLElement;
      else globals.HTMLElement = html;
      if (select === undefined) delete globals.HTMLSelectElement;
      else globals.HTMLSelectElement = select;
    }
    assert.equal(space.toolKey("Num3"), true);
    assert.equal(space.currentLayer, 3);
    assert.equal(space.toolKey("Num4"), true);
    assert.equal(space.currentLayer, 32);
    assert.equal(space.toolKey("Num1"), true);
    assert.equal(space.currentLayer, 1);

    space.stopTool();
    await running;
  } finally {
    Object.assign(api, original);
  }
});

test("Tab pauses Interactive Differential Pair Routing and resumes with edited sizes (#51)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { routePairs } = await vite.ssrLoadModule("/ui/src/tools/route.ts");
  const original = { ...api };
  const previews: { width?: number; gap?: number; viaSize?: { diameter: number; hole: number }; conflicts?: string }[] = [];
  api.routeStart = async () => ({ net: "USB_P", width: 6, layers: [1] });
  api.netObjects = async () => [];
  api.pairs = async () => [{ name: "USB", positive: "USB_P", negative: "USB_N" }];
  api.routeSizes = async () => ({
    width: 6,
    limits: [4, 40],
    via: { diameter: 20, hole: 10 },
    diameter_limits: [12, 80],
    hole_limits: [6, 40],
  });
  api.preview = (_place: unknown, edit: { type: string; request?: typeof previews[number] }) => {
    if (edit.type === "routePair" && edit.request) previews.push(edit.request);
    return new Promise(() => {});
  };
  api.routePair = async (_place: unknown, req: typeof previews[number]) => {
    previews.push(req);
    return { problem: "done" };
  };
  const layers = [
    { id: 1, name: "Top Layer", group: "signal", shown: true, used: true },
    { id: 32, name: "Bottom Layer", group: "signal", shown: true, used: true },
  ];
  const space = new Space(
    { path: "Pair.PcbDoc", page: 0 },
    "board",
    { layers, metric: false, datum: [0, 0], origin: [0, 0] },
    {},
    true,
  );
  space.redraw = () => {};
  const choose = space.choose.bind(space);
  let step = 0;
  space.choose = (prompt: string, options: object) => {
    step++;
    if (step === 1) return Promise.resolve([0, 0]);
    if (step > 2) return Promise.resolve(null);
    return choose(prompt, options);
  };
  try {
    const running = routePairs(space);
    await new Promise((done) => setImmediate(done));
    assert.equal(space.choosing, true);
    assert.equal(space.toolKey("Tab"), true);
    assert.ok(space.routing.value, "Tab must pause diff-pair routing and populate space.routing");
    assert.equal(space.routing.value.isPair, true);
    assert.equal(space.choosing, true, "Tab must NOT cancel diff-pair routing");
    space.routing.value.resume({
      width: 8,
      gap: 7,
      via: { diameter: 24, hole: 12 },
      conflicts: "ignore",
    });
    assert.equal(space.routing.value, null);
    assert.equal(space.choosing, true);
    space.lookedAt = [50, 50];
    space.finishPick([50, 50]);
    await running;
    const last = previews.at(-1);
    assert.equal(last?.width, 8);
    assert.equal(last?.gap, 7);
    assert.deepEqual(last?.viaSize, { diameter: 24, hole: 12 });
    assert.equal(last?.conflicts, "ignore");
  } finally {
    Object.assign(api, original);
  }
});

test("a second wire click highlights and deletes just the nearest segment (#56)", async () => {
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const { commands } = await vite.ssrLoadModule("/ui/src/commands.tsx");
  const place = { path: "Segment.SchDoc", page: 0 };
  const space = new Space(place, "schematic", { layers: [] }, {}, true);
  space.redraw = () => {};
  const handles = [[0, 0], [100, 0], [100, 90], [200, 90]];
  const original = { describe: api.describe, edit: api.edit };
  const edits: unknown[] = [];
  space.hit = async () => [{ object: 7, kind: "Wire" }];
  api.describe = async () => ({ handles, members: [], boxes: [], kinds: { Wire: 1 } });
  api.edit = async (_: unknown, edit: unknown) => {
    edits.push(edit);
    return { document: { path: place.path, pages: [], state: { modified: true } },
      page: 0, objects: [] };
  };
  try {
    await space.click([50, 0], {});
    assert.deepEqual(space.selectedObjects, [7]);
    assert.equal(space.wireSegment, null);
    await space.click([101, 48], {});
    assert.deepEqual(space.wireSegment, { from: [100, 0], to: [100, 90], at: [101, 48] });
    await commands["edit.clear"].run(space);
    assert.deepEqual(edits, [{ type: "breakWire", object: 7, at: [101, 48] }]);
    await space.select([7]);
    assert.equal(space.wireSegment, null);
    await space.click([170, 90], {});
    assert.deepEqual(space.wireSegment.to, [200, 90]);
    await space.click([170, 90], { shiftKey: true });
    assert.equal(space.wireSegment, null);
    assert.deepEqual(space.selectedObjects, []);
  } finally {
    Object.assign(api, original);
  }
});

test("a net under the pointer gets its outline on muted layers too, and not on hidden ones (#39, #65)", () => {
  const space = board();
  space.layers.push({ id: 85, shown: true, used: true, group: "other" });
  const layer = (id: number) => space.styles().find((item: { id: number }) => item.id === id);
  for (const mode of ["gray", "mono", "hide"]) {
    space.singleLayer = mode;
    assert.equal(layer(1).live, true);
    assert.equal(layer(85).live, true);
    assert.equal(layer(85).tint, 0);
    if (mode === "hide") {
      assert.equal(layer(32), undefined);
    } else {
      assert.equal(layer(32).live, true);
      assert.ok(layer(32).tint > 0, "its copper stays muted");
    }
  }
  space.singleLayer = "off";
  assert.equal(layer(32).live, true);
  space.showLayers([32], false);
  assert.equal(layer(32), undefined);
});

test("Tab pauses placement until resumed and late properties cannot reopen it (#37)", async () => {
  const { showPendingPart } = await vite.ssrLoadModule("/ui/src/tools/items.ts");
  const { api } = await vite.ssrLoadModule("/ui/src/api.ts");
  const space = new Space({ path: "A.SchDoc", page: 0 }, "schematic", { layers: [] }, {}, true);
  space.redraw = () => {};
  const fields = new Map();
  const old = api.previewProperties;
  const at = space.choose("Place part", {});
  try {
    api.previewProperties = async () => [];
    await showPendingPart(space, () => ({}), fields, () => {});
    space.finishPick([5, 6]);
    assert.equal(space.choosing, true);
    const pending = space.pending.value;
    pending.set("Designator", { type: "text", value: "R11" });
    pending.resume();
    await new Promise((done) => setImmediate(done));
    assert.equal(space.pending.value, null);
    assert.equal(fields.get("Designator").value, "R11");
    space.finishPick([7, 8]);
    assert.deepEqual(await at, [7, 8]);
  } finally {
    space.stopTool();
    api.previewProperties = old;
  }
});
