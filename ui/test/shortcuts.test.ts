import assert from "node:assert/strict";
import { test } from "node:test";
import { matching, shortcuts } from "../src/shortcuts.ts";

const all = shortcuts();
const find = (name: string, where?: string) => all.find((s) => s.name === name && (!where || s.where === where));

test("commands are listed with their keys and the letters of the menus", () => {
  assert.ok(all.length > 150, String(all.length));
  assert.deepEqual(find("Edit » Undo")?.keys, ["Ctrl+Z", "E, U"]);
  assert.equal(find("Edit » Undo")?.where, "Everywhere");
  assert.deepEqual(find("Place » Wire")?.keys, ["Ctrl+W", "P, W"]);
  assert.deepEqual(find("Route » Interactive Routing")?.keys, ["Ctrl+W", "U, T"]);
  assert.deepEqual(find("Place » Notes » Note")?.keys, ["P, E, N"]);
  assert.equal(find("Place » Wire")?.where, "Schematic");
  // Nothing is there twice.
  const names = all.map((s) => `${s.where} ${s.name}`);
  assert.equal(new Set(names).size, names.length);
});

test("any words find a command", () => {
  const names = (text: string) => matching(all, text).map((s) => s.name);
  assert.ok(names("undo").includes("Edit » Undo"));
  assert.ok(names("ctrl+z").includes("Edit » Undo"));
  assert.ok(names("pcb flip").includes("View » Flip Board"));
  assert.equal(names("").length, all.length);
  assert.deepEqual(names("no such command"), []);
});
