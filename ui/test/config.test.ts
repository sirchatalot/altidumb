import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (name: string) =>
  JSON.parse(readFileSync(new URL(`../../src-tauri/${name}`, import.meta.url), "utf8")).app.windows;

test("the window is the same on Windows, where it also has to let pinches through", () => {
  // Tauri replaces the whole list, so it's there twice.
  const [usual] = read("tauri.conf.json");
  assert.deepEqual(read("tauri.windows.conf.json"), [{ ...usual, zoomHotkeysEnabled: true }]);
});
