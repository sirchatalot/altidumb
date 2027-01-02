import assert from "node:assert/strict";
import { test } from "node:test";
import type { BackChange, Change, Comparison } from "../src/api.ts";
import { boardOrder, canGo, ordersOf, problemsOf, rowsOf, type Direction } from "../src/differences.ts";

const target = (component: number, designator: string) => ({ component, designator });
const changes: Change[] = [
  { type: "comment", target: target(0, "R1_A"), from: "2k", to: "1k" },
  { type: "comment", target: target(1, "R1_B"), from: "2k", to: "1k" },
  { type: "addNet", name: "CLK" },
  { type: "addPin", pad: "1", net: "A", from: "B", name: "U1" },
  { type: "addPin", pad: "2", net: "B", from: "A", name: "U1" },
];
const update = { designator: null, comment: null, footprint: null, part: null, pins: [], label: null };
const back = (kind: BackChange["kind"], settles: number[], problem: string | null): BackChange => ({
  kind,
  designator: "U1",
  from: "1, 2",
  to: "2, 1",
  parts: [["/a/Top.SchDoc", { ...update, record: 4 }]],
  problem,
  settles,
});
const found: Comparison = {
  differences: changes.map((change) => ({ change, problem: null })),
  back: [back("comment", [0, 1], null), back("pins", [3, 4], null)],
};

test("what can only change together is one row", () => {
  const rows = rowsOf(found);
  assert.deepEqual(rows.map((row) => row.changes.length), [2, 2, 1]);
  assert.equal(rows[0].schematic, "R1_A: 1k, R1_B: 1k");
  assert.equal(rows[1].board, "U1-1: B, U1-2: A");
  assert.equal(rows.flatMap((row) => row.changes).length, changes.length);
});

test("each difference goes one way only, and the board's keep their order", () => {
  const rows = rowsOf(found);
  const go = (...decided: Direction[]) =>
    ordersOf("/a/Main.PcbDoc", found, rows, decided).map((o) => `${o.document} ${o.affected}`);
  assert.deepEqual(go("none", "none", "none"), []);
  assert.deepEqual(go("schematic", "board", "board"), [
    "Top.SchDoc U1: 1, 2 -> 2, 1",
    "Main.PcbDoc CLK",
    "Main.PcbDoc U1-1 to A",
    "Main.PcbDoc U1-2 to B",
  ]);
});

test("only what a sheet can take over goes there", () => {
  const rows = rowsOf({ ...found, back: [back("comment", [0, 1], "No"), back("pins", [3, 4], null)] });
  assert.deepEqual(rows.map((row) => canGo(row, "schematic")), [false, true, false]);
  assert.ok(rows.every((row) => canGo(row, "board") && canGo(row, "none")));
});

test("a change that needs one that is switched off has a problem, and so has what needs that (#71)", async () => {
  const orders = changes.map((change) => boardOrder("/a/Main.PcbDoc", { change, problem: null }));
  orders[0].problem = "Footprint not found";
  // The third needs the second, and the fourth the third.
  const check = (asked: Change[]) =>
    Promise.resolve(
      asked.map((change) => {
        const at = changes.indexOf(change);
        return at >= 2 && at <= 3 && !asked.includes(changes[at - 1]) ? `needs ${at - 1}` : null;
      }),
    );
  const of = (off: number[]) => problemsOf(orders, (index) => !off.includes(index) && !orders[index].problem, check);
  assert.deepEqual(await of([]), ["Footprint not found", null, null, null, null]);
  assert.deepEqual(await of([1]), ["Footprint not found", null, "needs 1", "needs 2", null]);
  assert.deepEqual(await of([0, 1, 2, 3, 4]), ["Footprint not found", null, null, null, null]);
});
