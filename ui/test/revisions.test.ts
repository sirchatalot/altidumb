import assert from "node:assert/strict";
import test from "node:test";
import type { RevisionDifference } from "../src/api.ts";
import { pathOf, placesOf } from "../src/revisions.ts";
import { DEFAULTS, read } from "../src/settings.ts";

test("a file of the repository is found in the project, whatever its folder is called here", () => {
  const paths = ["/work/radio/boards/main.PcbDoc", "/work/radio/main.SchDoc", "C:\\radio\\parts\\a.SchLib"];
  assert.equal(pathOf("boards/main.PcbDoc", paths), paths[0]);
  assert.equal(pathOf("main.SchDoc", paths), paths[1]);
  assert.equal(pathOf("parts/a.SchLib", paths), paths[2]);
  assert.equal(pathOf("ain.SchDoc", paths), null, "only whole names count");
  assert.equal(pathOf("other.SchDoc", paths), null);
  // Two could be meant, and reverting the wrong one would be bad.
  assert.equal(pathOf("a.SchDoc", ["/one/a.SchDoc", "/two/a.SchDoc"]), null);
});

test("only some of very many objects are selected", () => {
  const objects = Array.from({ length: 50_000 }, (_, i) => i);
  assert.equal(placesOf({ objects } as RevisionDifference).length, 2000);
  assert.deepEqual(placesOf({ objects: [4, 2] } as RevisionDifference), [4, 2]);
});

test("what repositories may start is only kept if it can be read", () => {
  const kept = ["/work/radio\nhooks/pre-commit (00000000)"];
  assert.deepEqual(read(JSON.stringify({ allowedPrograms: kept })).allowedPrograms, kept);
  for (const allowedPrograms of ["all", [1], null, { length: 1 }]) {
    assert.deepEqual(read(JSON.stringify({ allowedPrograms })).allowedPrograms, DEFAULTS.allowedPrograms);
  }
});
