import assert from "node:assert/strict";
import { test } from "node:test";
import { changesOf, namesOf, rowsOf, shown, type } from "../src/partvalues.ts";

const part = (record: number, designator: string, parameters: [string, string][], footprint: string | null = "R0603") => ({
  ...{ record, designator, libraryRef: "RES", description: "", comment: "10k", footprint, parameters },
});
const sheets: [string, ReturnType<typeof part>[]][] = [
  ["a.SchDoc", [part(1, "R1", [["Tolerance", "1%"]]), part(9, "U1", [["Maker", "X"]]), part(20, "R?", [])]],
  ["b.SchDoc", [part(1, "U1", [["Maker", "Y"]]), part(5, "R?", [["tolerance", "5%"], ["Maker", "Z"]])]],
];

test("gates of a component are one row, and parts without a number are not", () => {
  const rows = rowsOf(sheets);
  assert.deepEqual(rows.map((r) => [r.designator, r.parts.length]), [["R1", 1], ["U1", 2], ["R?", 1], ["R?", 1]]);
  assert.equal(shown(rows[1], "Maker", new Map()), null, "they differ");
  assert.equal(shown(rows[0], "TOLERANCE", new Map()), "1%");
  assert.equal(shown(rows[0], "Maker", new Map()), undefined);
  assert.deepEqual(namesOf(sheets), ["Maker", "Tolerance"]);
});

test("what is typed becomes changes for each sheet", () => {
  const rows = rowsOf(sheets);
  let typed = type(new Map(), rows.slice(0, 2), "Maker", "New");
  typed = type(typed, [rows[0]], "Tolerance", "2%");
  typed = type(typed, [rows[0]], "Tolerance", "1%"); // as it was
  typed = type(typed, [rows[2]], "Maker", ""); // nothing, where nothing was
  const changes = changesOf(rows, ["Comment", "Maker", "Tolerance"], typed);
  assert.deepEqual([...changes], [
    ["a.SchDoc", [{ record: 1, name: "Maker", value: "New" }, { record: 9, name: "Maker", value: "New" }]],
    ["b.SchDoc", [{ record: 1, name: "Maker", value: "New" }]],
  ]);
  assert.equal(shown(rows[1], "maker", typed), "New");
});
