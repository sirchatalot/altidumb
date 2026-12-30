import assert from "node:assert/strict";
import { test } from "node:test";
import type { Listing, Listed } from "../src/api";
import {
  available, cell, editCell, editTargets, forEditing, pageOf, selectRows, sortedRows, visible,
} from "../src/objectList.ts";

const width = { record: null, key: "Width", choices: [] };
const table: Listing = {
  columns: [
    ["Width", width],
    ["Net", null],
    ["Width", { ...width, record: 8 }],
    ["Width", { ...width, key: "HatchWidth" }],
  ],
  objects: Array.from({ length: 2021 }, (_, object): Listed => ({
    object, kind: "Track",
    cells: [[0, { type: "length", value: 2021 - object }]],
  })),
};
table.objects[2].cells.push([1, { type: "net", value: "GND" }]);

test("sort the whole List before taking a page, including rows past 2000", () => {
  const rows = sortedRows(table, table.objects, { column: "Width", down: false });
  assert.equal(rows[0].object, 2020);
  assert.equal(rows[2020].object, 0);
  const shown = rows.flatMap((_, i) => i % 100 === 0 ? pageOf(rows, i / 100).rows : []);
  assert.deepEqual(shown, rows);
  assert.equal(pageOf(rows, 1000).rows.length, 21);
  assert.equal(pageOf([], 12).page, 0);
  const byNet = sortedRows(table, table.objects, { column: "Net", down: false });
  assert.equal(byNet.at(-1)?.object, 2);
});

test("automatic columns, hidden columns and columns with gaps", () => {
  const columns = available(table, table.objects);
  assert.deepEqual(visible(columns, new Map()), ["Width"]);
  const layout = new Map([["Net", "show"], ["Width", "auto"]] as const);
  assert.deepEqual(visible(columns, layout), ["Net", "Width"]);
  assert.deepEqual(visible(columns, new Map([["Width", "hide"]])), []);
  assert.equal(cell(table, table.objects[0], "Net"), undefined);
  assert.deepEqual(visible(available(table, [table.objects[2]]), new Map()), ["Width", "Net"]);
});

test("Shift follows the sorted, filtered order and Ctrl toggles", () => {
  const rows = [9, 4, 7, 1].map((i) => table.objects[i]);
  assert.deepEqual(selectRows(rows, [1], 1, 4, true, false), [4, 7, 1]);
  assert.deepEqual(selectRows(rows, [9], 1, 4, true, true), [9, 4, 7, 1]);
  assert.deepEqual(selectRows(rows, [9, 4], 9, 4, false, true), [9]);
  assert.deepEqual(selectRows(rows, [99], 99, 7, true, false), [7]);
});

test("edits include other pages but leave out filtered and unselected rows", () => {
  const rows = table.objects.slice(1);
  const selected = [0, 1, 2020];
  assert.deepEqual(editTargets(rows, selected, rows[0]).map((o) => o.object), [1, 2020]);
  assert.deepEqual(editTargets(rows, selected, rows[1]), [rows[1]]);
});

test("one edit for compatible cells only, even when the field names match", () => {
  const rows = table.objects.slice(0, 2);
  const value = { type: "length" as const, value: 42 };
  assert.deepEqual(editCell(table, rows, "Width", value), {
    type: "set", key: "Width", record: null, objects: [0, 1], value,
  });
  const other = (index: number): Listed => ({
    object: 7, kind: "Arc", cells: [[index, value]],
  });
  assert.equal(editCell(table, [...rows, other(0)], "Width", value)?.objects.length, 3);
  assert.equal(editCell(table, [other(2)], "Width", value)?.record, 8);
  assert.equal(editCell(table, [other(2), other(2)], "Width", value), null);
  assert.equal(editCell(table, [...rows, other(3)], "Width", value), null);
  assert.equal(editCell(table, rows, "Net", value), null);
  assert.equal(editCell(table, [table.objects[2]], "Net", { type: "net", value: "N" }), null);
  assert.equal(editCell(table, rows, "Width", { type: "text", value: "42" }), null);
});

test("nets sort by name and a mixed selection can take either net", () => {
  const nets: Listing = {
    columns: [["Net", { record: null, key: "Net", choices: [[0, "N10"], [1, "N2"]] }]],
    objects: [0, 1].map((object) => ({
      object, kind: "Track", cells: [[0, { type: "choice", value: object }]],
    })),
  };
  const rows = sortedRows(nets, nets.objects, { column: "Net", down: false });
  assert.deepEqual(rows.map((o) => o.object), [1, 0]);
  const focus = cell(nets, rows[0], "Net")!;
  assert.equal(forEditing(nets, rows, focus).value.type, "mixed");
  assert.deepEqual(forEditing(nets, [rows[0]], focus).value, { type: "choice", value: 1 });
  assert.equal(editCell(nets, rows, "Net", focus.value)?.objects.length, 2);
});
