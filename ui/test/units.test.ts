import assert from "node:assert/strict";
import { test } from "node:test";
import { inUnits, parseLength } from "../src/units.ts";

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
