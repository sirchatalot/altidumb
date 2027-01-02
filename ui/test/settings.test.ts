import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { Listing } from "../src/api.ts";
import { cursorLines, snapCursor } from "../src/cursor.ts";
import { clampDialogPosition, clampDialogSize } from "../src/dialogGeometry.ts";
import { nextNyanDelay, nextNyanTop, NYAN_DURATION_MS, NYAN_MAX_DELAY_MS, NYAN_MIN_DELAY_MS } from "../src/nyan.ts";
import { DEFAULTS, isSingleLayerEnabled, nextSingleLayerMode, notCopied, read, sheetDisplay, write } from "../src/settings.ts";
import { nearestPad, sheetKeepWires, shouldDragComponent } from "../src/tools/snap.ts";

test("settings that were kept come back", () => {
  const own = { ...DEFAULTS, removeLoops: false, boardSnap: 2.5, units: "mm" as const };
  assert.deepEqual(read(write(own)), own);
  assert.equal(write({ ...DEFAULTS }), "{}");
});

test("what makes no sense is left out", () => {
  assert.deepEqual(read(null), DEFAULTS);
  assert.deepEqual(read("not JSON"), DEFAULTS);
  assert.deepEqual(read("null"), DEFAULTS);
  assert.deepEqual(read('{"boardSnap":0,"sheetSnap":"x","clickClears":1,"other":true}'), DEFAULTS);
  assert.deepEqual(read('{"cursor":"huge"}'), DEFAULTS);
  assert.equal(read('{"cursor":"large90"}').cursor, "large90");
  assert.deepEqual(read('{"sheetCursor":"giant","compDrag":"maybe"}'), DEFAULTS);
  const kept = read('{"sheetCursor":"tiny45","compDrag":"connectedTracks","smartComponentSnap":false,"alwaysDrag":false}');
  assert.deepEqual(
    [kept.sheetCursor, kept.compDrag, kept.smartComponentSnap, kept.alwaysDrag],
    ["tiny45", "connectedTracks", false, false],
  );
});

test("a board can only have colors that there are", () => {
  assert.equal(read('{"maskColor":"blue","finish":"silver"}').maskColor, "blue");
  const wrong = read('{"maskColor":"plaid","finish":"cheese"}');
  assert.deepEqual([wrong.maskColor, wrong.finish], ["green", "gold"]);
});

test("highlighting stays within its limits", () => {
  const kept = read('{"liveOutline":5,"liveWithShift":false,"dimming":0.3}');
  assert.deepEqual([kept.liveOutline, kept.liveWithShift, kept.dimming], [5, false, 0.3]);
  const wrong = read('{"liveOutline":9,"dimming":2}');
  assert.deepEqual([wrong.liveOutline, wrong.dimming], [DEFAULTS.liveOutline, DEFAULTS.dimming]);
});

test("the Preferences dialog keeps a fixed size across pages", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  const block = (selector: string) => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
    assert.ok(match, `missing CSS rule for ${selector}`);
    return match[1];
  };
  const root = block(".preferences");
  assert.match(root, /height:\s*[^;]+;/);
  assert.match(root, /minmax\(0,\s*1fr\)/);
  const menu = block(".preferences > .choices");
  assert.match(menu, /height:\s*100%/);
  const body = block(".preferences > section");
  assert.match(body, /overflow-y:\s*auto/);
  assert.match(body, /min-height:\s*0/);
});

test("cursorLines draws 90-degree, 45-degree, full-window, and tiny cursors", () => {
  const small90 = cursorLines("small90", [10, 20], 2);
  assert.deepEqual(small90, [
    [[-14, 20], [34, 20]],
    [[10, -4], [10, 44]],
  ]);
  const large90 = cursorLines("large90", [10, 20], 2);
  assert.equal(large90[0][1][0] - large90[0][0][0], 2e6);
  assert.equal(large90[1][1][1] - large90[1][0][1], 2e6);
  const small45 = cursorLines("small45", [10, 20], 2);
  assert.deepEqual(small45, [
    [[-14, -4], [34, 44]],
    [[-14, 44], [34, -4]],
  ]);
  const tiny45 = cursorLines("tiny45", [10, 20], 2);
  assert.deepEqual(tiny45, [
    [[-2, 8], [22, 32]],
    [[-2, 32], [22, 8]],
  ]);
});

test("canvas keeps OS cursor visible and draws mode-specific snap cursors (#34)", () => {
  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  assert.doesNotMatch(css, /cursor:\s*none/, "OS cursor must stay visible while tools are active");

  // Schematic: crosshair + small gray X when snapping to grid, red X on electrical hotspot.
  const schGrid = snapCursor("sch", "small90", [100, 200], 2, { snapping: true, hotspot: false });
  assert.equal(schGrid.lines.length, 4);
  assert.equal(schGrid.rings.length, 0);
  const schHot = snapCursor("sch", "small90", [100, 200], 2, { snapping: true, hotspot: true });
  assert.equal(schHot.lines.length, 4);
  assert.deepEqual(schHot.lines[2].color, [220, 0, 0, 255]);
  const sch45 = snapCursor("sch", "small45", [100, 200], 2, { snapping: true, hotspot: false });
  assert.equal(sch45.lines.length, 2, "45-degree cursor already draws an X");

  // PCB: green cross before hotspot snap, green cross + circle ring on hotspot snap.
  const pcbFree = snapCursor("pcb", "small90", [50, 60], 2, { snapping: true, hotspot: false });
  assert.equal(pcbFree.lines.length, 2);
  assert.equal(pcbFree.rings.length, 0);
  assert.deepEqual(pcbFree.lines[0].color, [0, 230, 100, 255]);

  const pcbHot = snapCursor("pcb", "small90", [50, 60], 2, { snapping: true, hotspot: true });
  assert.equal(pcbHot.lines.length, 2);
  assert.equal(pcbHot.rings.length, 1);
  assert.deepEqual(pcbHot.rings[0].at, [50, 60]);
  assert.equal(pcbHot.rings[0].radius, 14);
  assert.deepEqual(pcbHot.rings[0].color, [0, 230, 100, 255]);
});

test("Smart Component Snap picks the nearest pad in scene coordinates", () => {
  const table: Listing = {
    columns: [
      ["Designator", null],
      ["Location", null],
    ],
    objects: [
      { object: 1, kind: "Component", cells: [[1, { type: "point", value: [100, 100] }]] },
      { object: 2, kind: "Pad", cells: [[1, { type: "point", value: [110, 100] }]] },
      { object: 3, kind: "Pad", cells: [[1, { type: "point", value: [150, 100] }]] },
      { object: 4, kind: "Track", cells: [[1, { type: "point", value: [148, 100] }]] },
    ],
  };
  // Origin is [10, 20], so pads are at [100, 80] and [140, 80] in scene space.
  assert.deepEqual(nearestPad(table, [10, 20], [138, 82]), [140, 80]);
  assert.deepEqual(nearestPad(table, [10, 20], [105, 81]), [100, 80]);
  // Without pads, Smart Component Snap falls back to the component's own reference point.
  const noPads: Listing = { ...table, objects: [table.objects[0], table.objects[3]] };
  assert.equal(nearestPad(noPads, [10, 20], [138, 82]), null);
});

test("Comp Drag and Always Drag decide whether connected wiring stays attached", () => {
  const comp = [{ kind: "Component", owner: null }];
  const pad = [{ kind: "Pad", owner: "R1" }];
  const designator = [{ kind: "Designator", owner: "R1" }];
  const track = [{ kind: "Track", owner: null }];
  assert.equal(shouldDragComponent("none", true, false, comp), false);
  assert.equal(shouldDragComponent("none", false, true, comp), true);
  assert.equal(shouldDragComponent("connectedTracks", true, false, comp), true);
  assert.equal(shouldDragComponent("connectedTracks", true, false, pad), true);
  assert.equal(shouldDragComponent("connectedTracks", true, false, designator), false);
  assert.equal(shouldDragComponent("connectedTracks", true, false, track), false);
  assert.equal(shouldDragComponent("connectedTracks", false, false, comp), false);

  assert.equal(sheetKeepWires(true, false), true);
  assert.equal(sheetKeepWires(true, true), false);
  assert.equal(sheetKeepWires(false, false), false);
  assert.equal(sheetKeepWires(false, true), true);
});

test("Nyan Cat is enabled by default and schedules infrequent ~1s flybys", () => {
  assert.equal(DEFAULTS.nyanCat, true);
  assert.equal(read('{"nyanCat":false}').nyanCat, false);
  assert.equal(read('{"nyanCat":"yes"}').nyanCat, true);
  assert.equal(NYAN_DURATION_MS, 1000);
  assert.equal(nextNyanDelay(() => 0), NYAN_MIN_DELAY_MS);
  assert.equal(nextNyanDelay(() => 1), NYAN_MAX_DELAY_MS);
  const mid = nextNyanDelay(() => 0.5);
  assert.ok(mid > NYAN_MIN_DELAY_MS && mid < NYAN_MAX_DELAY_MS);
  assert.equal(nextNyanTop(() => 0), 12);
  assert.equal(nextNyanTop(() => 1), 82);
});

test("Bill of Materials dialog is movable and resizable within the viewport", () => {
  assert.deepEqual(clampDialogPosition(-40, 20, 600, 400, 1200, 800), [0, 20]);
  assert.deepEqual(clampDialogPosition(900, 600, 600, 400, 1200, 800), [600, 400]);
  assert.deepEqual(clampDialogSize(200, 100, 100, 50, 420, 240, 1200, 800), [420, 240]);
  assert.deepEqual(clampDialogSize(1400, 900, 100, 50, 420, 240, 1200, 800), [1100, 750]);

  const bill = readFileSync(new URL("../src/BillDialog.tsx", import.meta.url), "utf8");
  assert.match(bill, /movable="bom"/);
  assert.match(bill, /\bresizable\b/);

  const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
  assert.match(css, /dialog\.resizable\[open\]\s*\{[^}]*display:\s*flex;/);
  assert.match(css, /dialog\.resizable\s+\.table\s*\{[^}]*flex:\s*1 1 auto;/);
  assert.match(css, /dialog\s+\.resize-handle\s*\{[^}]*cursor:\s*nwse-resize;/);
});

test("Schematic General and Grids preferences validate and round-trip", () => {
  assert.equal(DEFAULTS.displayCrossOvers, false);
  assert.equal(DEFAULTS.autoIncrement, 1);
  assert.equal(DEFAULTS.sheetGridStyle, "lines");
  assert.equal(DEFAULTS.sheetGridColor, "#8c8c99");
  assert.equal(DEFAULTS.sheetVisibleGrid, 100);

  const loaded = read(
    JSON.stringify({
      displayCrossOvers: true,
      autoIncrement: 2,
      sheetGridStyle: "dots",
      sheetGridColor: "#336699",
      sheetVisibleGrid: 50,
    }),
  );
  assert.equal(loaded.displayCrossOvers, true);
  assert.equal(loaded.autoIncrement, 2);
  assert.equal(loaded.sheetGridStyle, "dots");
  assert.equal(loaded.sheetGridColor, "#336699");
  assert.equal(loaded.sheetVisibleGrid, 50);

  const bad = read(
    JSON.stringify({
      autoIncrement: 0,
      sheetGridStyle: "triangles",
      sheetGridColor: "blue",
      sheetVisibleGrid: -10,
    }),
  );
  assert.equal(bad.autoIncrement, 1);
  assert.equal(bad.sheetGridStyle, "lines");
  assert.equal(bad.sheetGridColor, "#8c8c99");
  assert.equal(bad.sheetVisibleGrid, 100);
});

test("Board Insight Display Available Single Layer Modes control Shift+S cycling (#39)", () => {
  assert.equal(DEFAULTS.singleLayerHide, true);
  assert.equal(DEFAULTS.singleLayerGray, true);
  assert.equal(DEFAULTS.singleLayerMono, true);

  // Default: cycles through all three modes and back to off.
  assert.equal(nextSingleLayerMode("off", DEFAULTS), "gray");
  assert.equal(nextSingleLayerMode("gray", DEFAULTS), "mono");
  assert.equal(nextSingleLayerMode("mono", DEFAULTS), "hide");
  assert.equal(nextSingleLayerMode("hide", DEFAULTS), "off");

  // Monochrome only: toggles cleanly between off and mono.
  const monoOnly = { singleLayerHide: false, singleLayerGray: false, singleLayerMono: true };
  assert.equal(nextSingleLayerMode("off", monoOnly), "mono");
  assert.equal(nextSingleLayerMode("mono", monoOnly), "off");
  assert.equal(isSingleLayerEnabled("gray", monoOnly), false);
  assert.equal(isSingleLayerEnabled("mono", monoOnly), true);

  // Gray + Hide (Mono disabled): skips mono.
  const noMono = { singleLayerHide: true, singleLayerGray: true, singleLayerMono: false };
  assert.equal(nextSingleLayerMode("off", noMono), "gray");
  assert.equal(nextSingleLayerMode("gray", noMono), "hide");
  assert.equal(nextSingleLayerMode("hide", noMono), "off");

  // All disabled: stays off, and exits an active mode back to off.
  const none = { singleLayerHide: false, singleLayerGray: false, singleLayerMono: false };
  assert.equal(nextSingleLayerMode("off", none), "off");
  assert.equal(nextSingleLayerMode("hide", none), "off");

  // Round-trips through JSON persistence.
  const loaded = read(write({ ...DEFAULTS, singleLayerGray: false, singleLayerHide: false }));
  assert.equal(loaded.singleLayerGray, false);
  assert.equal(loaded.singleLayerHide, false);
  assert.equal(loaded.singleLayerMono, true);
});

test("steps can count back, and margins of pins can be 0", () => {
  const kept = read('{"autoIncrement":-2,"secondaryIncrement":5,"nameMarginX":0,"designatorMarginY":20}');
  assert.deepEqual([kept.autoIncrement, kept.secondaryIncrement], [-2, 5]);
  assert.deepEqual([kept.nameMarginX, kept.designatorMarginY], [0, 20]);
  assert.deepEqual(read('{"autoIncrement":0,"secondaryIncrement":1.5,"nameMarginX":-1,"sheetSnap":0}'), DEFAULTS);
  const display = sheetDisplay({ ...kept, pinDirection: false });
  assert.deepEqual([display.nameMargin, display.designatorMargin], [[0, 0], [80, 20]]);
  assert.deepEqual([display.pinDirection, display.portDirection], [false, true]);
});

test("copying leaves out the kinds that are switched off", () => {
  assert.deepEqual(notCopied(DEFAULTS), []);
  assert.deepEqual(notCopied({ ...DEFAULTS, copyNotes: false, copyNoErc: false }), ["No ERC", "Note"]);
});
