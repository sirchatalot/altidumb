import assert from "node:assert/strict";
import { test } from "node:test";
import { COMMON, complete, FAMILIES, starting, type Family } from "../src/packages.ts";
import { electricalOf, pinsFrom, resized, sidesOf } from "../src/pins.ts";

const short = (text: string) => pinsFrom(text).map((p) => [p.designator, p.name, p.electrical]);

test("a table with headings is read, whatever their order", () => {
  const text = "Pin Name\tType\tPin No.\tDescription\nVDD\tP\t1\tSupply\nPA0\tI/O\t2\tPort A, bit 0\nRST\tI\t3\tReset";
  assert.deepEqual(short(text), [["1", "VDD", 7], ["2", "PA0", 1], ["3", "RST", 0]]);
  assert.equal(pinsFrom(text)[1].description, "Port A, bit 0");
});

test("a table without headings is understood by what is in it", () => {
  assert.deepEqual(short("1;GND\n2;OUT\n3;IN"), [["1", "GND", 7], ["2", "OUT", 4], ["3", "IN", 4]]);
  assert.deepEqual(short("A1  SDA  I/O\nB2  SCL  Input"), [["A1", "SDA", 1], ["B2", "SCL", 0]]);
  assert.deepEqual(short("1 VCC\n2 EN\n3 GND"), [["1", "VCC", 7], ["2", "EN", 4], ["3", "GND", 7]]);
  // Names alone get numbers.
  assert.deepEqual(short("CLK\nDATA"), [["1", "CLK", 4], ["2", "DATA", 4]]);
});

test("several numbers in a row are several pins", () => {
  const pins = short("Pin\tName\n4, 9, 12\tGND\n5\tVOUT");
  assert.deepEqual(pins, [["4", "GND", 7], ["9", "GND", 7], ["12", "GND", 7], ["5", "VOUT", 4]]);
  assert.deepEqual(pinsFrom("  \n "), []);
});

test("types have many names", () => {
  assert.deepEqual(["Power", "od", "AI", "Bidirectional", "3-state", "nc"].map(electricalOf), [7, 3, 0, 1, 5, 4]);
  assert.equal(electricalOf("whatever"), null);
});

test("layouts put pins on their sides", () => {
  const pins = resized([], 8);
  assert.equal(pins[7].designator, "8");
  const count = (layout: Parameters<typeof sidesOf>[0]) => {
    const sides = sidesOf(layout, pins);
    return ["left", "bottom", "right", "top"].map((s) => sides.filter((own) => own === s).length);
  };
  assert.deepEqual(count("dualInLine"), [4, 0, 4, 0]);
  assert.deepEqual(count("quadSide"), [2, 2, 2, 2]);
  assert.deepEqual(count("singleInLine"), [8, 0, 0, 0]);
});

test("every package has what the engine asks for", () => {
  for (const family of Object.keys(FAMILIES) as Family[]) {
    for (const [name, sizes] of COMMON[family]) {
      const own = complete({ ...starting(family), ...sizes });
      for (const key of ["span", "bodyX", "bodyY", "leadWidth"] as const) {
        assert.ok(own[key].min > 0 && own[key].min <= own[key].max, `${name}: ${key}`);
      }
      assert.ok(own.height > 0, name);
    }
  }
});
