import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const read = (name: string) =>
  JSON.parse(readFileSync(new URL(`../../src-tauri/${name}`, import.meta.url), "utf8")).app.windows;

test("the window is the same on Windows, where it also has to let pinches through", () => {
  // Tauri replaces the whole list, so it's there twice.
  const [usual] = read("tauri.conf.json");
  assert.deepEqual(read("tauri.windows.conf.json"), [{ ...usual, zoomHotkeysEnabled: true }]);
});

test("macOS is only offered where the web view can run the interface", () => {
  const file = (name: string) => readFileSync(new URL(`../../${name}`, import.meta.url), "utf8");
  // The web view comes with the system: that of macOS 13 is Safari 16.
  assert.match(file("vite.config.js"), /target: "safari16"/);
  assert.equal(JSON.parse(file("src-tauri/tauri.conf.json")).bundle.macOS.minimumSystemVersion, "13.0");
  // Vite can't translate these. Safari knows them from 16.4 on, and before that doesn't load a file that has one.
  const sources = readdirSync(new URL("../src", import.meta.url), { recursive: true, encoding: "utf8" });
  const code = sources.filter((name) => /\.tsx?$/.test(name));
  assert.ok(code.length > 100, String(code.length));
  for (const name of code) assert.doesNotMatch(file(`ui/src/${name}`), /\(\?<[!=]/, name);
});
