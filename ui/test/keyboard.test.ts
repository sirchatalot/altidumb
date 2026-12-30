import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { keyName } from "../src/keys.ts";
import { keysFor, shortcut } from "../src/keymap.ts";
import { bars, contextMenu, letterOf, popups, type Entry } from "../src/menus.ts";
import { length, parseLength } from "../src/units.ts";

type Press = Partial<KeyboardEvent> & { key: string };
const press = (event: Press) => keyName({ code: "", ...event } as KeyboardEvent);

const menus: [string, Entry[]][] = [
  ...Object.entries(bars),
  ...(["sch", "pcb"] as const).flatMap((editor) => [
    ...Object.entries(popups(editor)).map(([letter, items]): [string, Entry[]] => {
      return [`${editor} popup ${letter}`, items];
    }),
    [`${editor} context menu`, contextMenu(editor)] as [string, Entry[]],
  ]),
];

/** Calls `visit` for each menu and submenu. */
function walk(name: string, items: Entry[], visit: (name: string, items: Entry[]) => void) {
  visit(name, items);
  for (const item of items) {
    if (item !== "-" && item.items) walk(`${name} > ${item.label}`, item.items, visit);
  }
}

test("no two items of a menu share a letter", () => {
  const clashes: string[] = [];
  for (const [name, items] of menus) {
    walk(name, items, (menu, entries) => {
      const seen = new Map<string, string>();
      for (const item of entries) {
        if (item === "-" || !letterOf(item)) continue;
        const letter = letterOf(item);
        if (seen.has(letter)) clashes.push(`${menu}: ${seen.get(letter)} and ${item.label}`);
        seen.set(letter, item.label);
      }
    });
  }
  assert.deepEqual([...new Set(clashes)], []);
});

test("menus and shortcuts only name commands that exist", () => {
  const source = readFileSync(new URL("../src/commands.tsx", import.meta.url), "utf8");
  const known = new Set([...source.matchAll(/^ {2}"([\w.]+)": (?:\{|\w+\()/gm)].map((m) => m[1]));
  assert.ok(known.size > 30);
  const exists = (command: string) => command.startsWith("panel.") || known.has(command);
  for (const [name, items] of menus) {
    walk(name, items, (menu, entries) => {
      for (const item of entries) {
        if (item !== "-" && item.command) assert.ok(exists(item.command), `${menu}: ${item.command}`);
      }
    });
  }
  const keymap = readFileSync(new URL("../src/keymap.ts", import.meta.url), "utf8");
  for (const [, command] of keymap.matchAll(/^ {2}\["[^"]+", "([\w.]+)"/gm)) {
    assert.ok(exists(command), command);
  }
});

test("the sequences Altium documents lead to the right command", () => {
  const follow = (editor: "sch" | "pcb" | "schlib" | "pcblib", letters: string) => {
    let items: Entry[] | undefined;
    let command: string | undefined;
    for (const [index, letter] of [...letters].entries()) {
      const popup = index === 0 ? popups(editor.startsWith("pcb") ? "pcb" : "sch")[letter] : undefined;
      if (popup) {
        items = popup;
        continue;
      }
      const from: Entry[] = index === 0 ? bars[editor] : (items ?? []);
      const item = from.find((i) => i !== "-" && letterOf(i) === letter);
      assert.ok(item && item !== "-", `${letters}: nothing for ${letter}`);
      items = item.items;
      command = item.command ?? item.label;
    }
    return command;
  };
  assert.equal(follow("sch", "RI"), "reports.bill");
  assert.equal(follow("pcb", "RI"), "reports.bill");
  assert.equal(follow("pcb", "RB"), "reports.board");
  assert.equal(follow("sch", "VD"), "view.fit");
  assert.equal(follow("sch", "VF"), "view.fitObjects");
  assert.equal(follow("sch", "XA"), "select.none");
  assert.equal(follow("sch", "PW"), "place.wire");
  assert.equal(follow("sch", "PP"), "place.part");
  assert.equal(follow("sch", "EW"), "edit.breakWire");
  assert.equal(follow("sch", "MM"), "edit.move");
  assert.equal(follow("sch", "ED"), "edit.delete");
  assert.equal(follow("sch", "PN"), "place.netLabel");
  assert.equal(follow("sch", "PO"), "place.powerPort");
  assert.equal(follow("sch", "PVN"), "place.noErc");
  assert.equal(follow("sch", "AL"), "align.left");
  assert.equal(follow("sch", "EGG"), "align.grid");
  assert.equal(follow("sch", "MD"), "edit.drag");
  assert.equal(follow("schlib", "PP"), "place.pin");
  assert.equal(follow("pcblib", "PP"), "place.pad");
  assert.equal(follow("pcblib", "PV"), "place.via");
  assert.equal(follow("pcblib", "JR"), "jump.origin");
  assert.equal(follow("schlib", "JO"), "jump.origin");
  assert.equal(follow("schlib", "TW"), "tools.newPart");
  assert.equal(follow("pcblib", "PAU"), "place.fullCircle");
  assert.equal(follow("pcblib", "EFC"), "edit.referenceCenter");
  assert.equal(follow("schlib", "PL"), "place.line");
  assert.equal(follow("schlib", "PR"), "place.rectangle");
  assert.equal(follow("sch", "TP"), "tools.preferences");
  assert.equal(follow("pcb", "VF"), "view.fit");
  assert.equal(follow("sch", "SI"), "select.inside");
  assert.equal(follow("pcb", "SO"), "select.outside");
  assert.equal(follow("pcb", "SF"), "select.free");
  assert.equal(follow("pcb", "ESL"), "select.locked");
  assert.equal(follow("pcb", "SY"), "select.layer");
  assert.equal(follow("pcb", "SC"), "select.physical");
  assert.equal(follow("pcb", "SP"), "select.copper");
  assert.equal(follow("pcb", "XI"), "deselect.inside");
  assert.equal(follow("pcb", "JP"), "jump.pad");
  assert.equal(follow("pcb", "JE"), "jump.marker");
  assert.equal(follow("pcb", "TE"), "tools.teardrops");
  assert.equal(follow("pcb", "DU"), "design.updateSchematics");
  assert.equal(follow("pcb", "DC"), "design.classes");
  assert.equal(follow("pcb", "DMR"), "room.rectangle");
  assert.equal(follow("sch", "FD"), "file.smartPdf");
  assert.equal(follow("pcb", "PKT"), "place.keepoutTrack");
  assert.equal(follow("pcb", "PT"), "place.track");
  assert.equal(follow("pcb", "PS"), "place.string");
  assert.equal(follow("pcb", "PG"), "place.polygonPour");
  assert.equal(follow("pcb", "PU"), "place.polygonCutout");
  assert.equal(follow("pcb", "AA"), "align.dialog");
  assert.equal(follow("pcb", "AD"), "align.distributeHorizontally");
  assert.equal(follow("pcb", "TGH"), "polygons.shelveAll");
  assert.equal(follow("pcb", "TGE"), "polygons.restoreAll");
  assert.equal(follow("pcb", "TGA"), "polygons.repourAll");
  assert.equal(follow("pcb", "TGM"), "polygons.manager");
  assert.equal(follow("pcb", "TGV"), "polygons.repourViolating");
  assert.equal(follow("pcb", "DR"), "design.rules");
  assert.equal(follow("pcb", "FTX"), "output.gerbers");
  assert.equal(follow("pcb", "DSD"), "board.shapeFromSelection");
  assert.equal(follow("pcb", "DSO"), "board.modifyShape");
  assert.equal(follow("pcb", "DSB"), "board.move");
  assert.equal(follow("pcb", "DS3"), "board.shapeFromBody");
  assert.equal(follow("pcb", "DSP"), "board.trace");
  assert.equal(follow("pcb", "TD"), "tools.ruleCheck");
  assert.equal(follow("pcb", "TM"), "tools.resetMarkers");
  assert.equal(follow("pcb", "TB"), "tools.browseViolations");
  assert.equal(follow("pcb", "DK"), "design.layerStack");
  assert.equal(follow("pcb", "PI"), "route.pairs");
  assert.equal(follow("pcb", "UI"), "route.pairs");
  assert.equal(follow("pcb", "UL"), "route.tune");
  assert.equal(follow("pcb", "MM"), "edit.move");
  assert.equal(follow("pcb", "TP"), "tools.preferences");
});

test("key presses get Altium's names", () => {
  assert.equal(press({ key: "v", code: "KeyV" }), "V");
  assert.equal(press({ key: "S", code: "KeyS", shiftKey: true }), "Shift+S");
  assert.equal(press({ key: "f", code: "KeyF", ctrlKey: true }), "Ctrl+F");
  assert.equal(press({ key: "PageUp", ctrlKey: true }), "Ctrl+PgUp");
  // Cmd works like Ctrl, except where macOS needs it.
  assert.equal(press({ key: "f", code: "KeyF", metaKey: true }), "Ctrl+F");
  assert.equal(press({ key: "q", code: "KeyQ", metaKey: true }), null);
  // Option changes the letter, but not the key.
  assert.equal(press({ key: "\u0192", code: "KeyF", altKey: true }), "Alt+F");
  // The numeric keypad and the main keys both change layers.
  assert.equal(press({ key: "+", code: "NumpadAdd" }), "+");
  assert.equal(press({ key: "+", code: "Equal", shiftKey: true }), "+");
  assert.equal(press({ key: "=", code: "Equal" }), "+");
  assert.equal(press({ key: "*", code: "Digit8", shiftKey: true }), "*");
  assert.equal(press({ key: "*", code: "NumpadMultiply", shiftKey: true }), "Shift+*");
  // What Shift makes of a comma depends on the keyboard.
  assert.equal(press({ key: "<", code: "Comma", shiftKey: true }), "Shift+,");
  assert.equal(press({ key: ":", code: "Period", shiftKey: true }), "Shift+.");
  assert.equal(press({ key: ",", code: "Comma" }), ",");
  assert.equal(press({ key: "Shift" }), null);
});

test("shortcuts depend on the editor", () => {
  assert.equal(shortcut(press({ key: "w", ctrlKey: true })!, "pcb"), "route.interactive");
  assert.equal(shortcut("Ctrl+W", "sch"), "place.wire");
  assert.equal(keysFor("route.interactive", "pcb"), "Ctrl+W");
  assert.equal(keysFor("place.wire", "sch"), "Ctrl+W");
  assert.equal(shortcut("Shift+F12", "sch"), "panel.list");
  assert.equal(shortcut("Shift+F12", "pcb"), "panel.list");
  assert.equal(shortcut("Ctrl+F", "sch"), "edit.find");
  assert.equal(shortcut("Ctrl+F", "pcb"), "view.flip");
  assert.equal(shortcut("Q", "sch"), undefined);
  assert.equal(keysFor("view.flip", "pcb"), "Ctrl+F");
  assert.equal(keysFor("view.flip", "sch"), undefined);
});

test("lengths are read and written in either unit", () => {
  assert.equal(length(100, "mil"), "100mil");
  assert.equal(length(100, "mm"), "2.54mm");
  assert.equal(length(-0.00001, "mil"), "0mil");
  assert.equal(length(0, "mm"), "0mm");
  assert.equal(parseLength("2.54mm", "mil"), 100);
  assert.equal(parseLength("100", "mil"), 100);
  assert.equal(parseLength("0.1in", "mm"), 100);
  assert.equal(parseLength("ten", "mm"), null);
});

test("the keypad turns a board, and other digits choose a view", () => {
  assert.equal(press({ key: "4", code: "Numpad4" }), "Num4");
  assert.equal(press({ key: "8", code: "Digit8" }), "8");
  assert.equal(press({ key: "8", code: "Numpad8", ctrlKey: true }), "Ctrl+Num8");
  // Without Num Lock they are arrows.
  assert.equal(press({ key: "ArrowLeft", code: "Numpad4" }), "Left");
  for (const [digit, view] of [["1", "zeroRotation"], ["9", "90Rotation"], ["0", "orthogonal"]]) {
    const key = press({ key: digit, code: `Numpad${digit}` })!;
    assert.equal(shortcut(key, "pcb"), `view.${view}`);
    assert.equal(shortcut(key, "sch"), undefined);
  }
  assert.equal(shortcut("3", "pcb"), "view.3d");
  assert.equal(shortcut("3", "sch"), undefined);
});

test("Preferences can be reached whatever is open, and with nothing open", () => {
  const has = (items: Entry[]): boolean =>
    items.some((i) => i !== "-" && (i.command === "tools.preferences" || has(i.items ?? [])));
  for (const [name, bar] of Object.entries(bars)) assert.ok(has(bar), name);
});
