import assert from "node:assert/strict";
import { test } from "node:test";
import { coordinate, inUnits, parseLength, parseNumber, parsePosition } from "../src/units.ts";

test("pointer coordinates keep a decimal place at whole units (#35)", () => {
  assert.equal(coordinate(51 / 0.0254, "mm"), "51.0mm");
  assert.equal(coordinate(51.1 / 0.0254, "mm"), "51.1mm");
  assert.equal(coordinate(-0.00001, "mil"), "0.0mil");
  assert.equal(coordinate(10.125, "mil"), "10.125mil");
});

test("messages have the user's units", () => {
  const text = "Clearance Constraint: (5mil < 10mil) Between Track (-100mil,20.5mil)(0mil,1000mil) on Top Layer";
  assert.equal(inUnits(text, "mil"), text);
  const said = "Clearance Constraint: (0.127mm < 0.254mm) Between Track (-2.54mm,0.5207mm)(0mm,25.4mm) on Top Layer";
  assert.equal(inUnits(text, "mm"), said);
  // Names that look like lengths stay.
  assert.equal(inUnits("Pad TP_5mil-1(10mil,0mil)", "mm"), "Pad TP_5mil-1(0.254mm,0mm)");
  assert.equal(inUnits("Component R10mils", "mm"), "Component R10mils");
});

test("length fields accept decimal commas as well as points", () => {
  assert.equal(parseLength("0,6 mm", "mil"), parseLength("0.6 mm", "mil"));
  assert.equal(parseLength("-,5", "mil"), -0.5);
  assert.equal(parseLength("1,5in", "mm"), 1500);
  for (const invalid of ["1.2,3", "1,2,3", "1, 2", ","]) assert.equal(parseLength(invalid, "mm"), null);
});

test("a position is only read if there is one way to read it", () => {
  const read = (text: string) => parsePosition(text, "mil");
  for (const [text, at] of [
    ["12, 7", [12, 7]],
    ["12mil,7mil", [12, 7]],
    ["-12,-7", [-12, -7]],
    ["12.5,7", [12.5, 7]],
    ["12,5, 7,25", [12.5, 7.25]],
    ["12,5,7,25", [12.5, 7.25]],
    ["12,5; 7", [12.5, 7]],
    ["1in, 2,54mm", [1000, 100]],
  ] as const) assert.deepEqual(read(text), at, text);
  // The first is a number, and the second could be 12 and 7.5, or 12.7 and 5.
  for (const text of ["12,7", "12,7,5", "12", "", ",", "1; 2; 3", "a, b"]) assert.equal(read(text), null, text);
});

test("numbers can have a decimal comma", () => {
  assert.deepEqual(["4,5", "4.5", " 0,02 ", "3,", ",5", "-90"].map(parseNumber), [4.5, 4.5, 0.02, 3, 0.5, -90]);
  for (const wrong of ["", " ", "4,5,6", "1.2,3", "4x", "Infinity"]) assert.ok(Number.isNaN(parseNumber(wrong)), wrong);
});
