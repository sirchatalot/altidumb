import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { DEFAULTS, read, write } from "../src/settings.ts";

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
