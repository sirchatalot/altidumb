import assert from "node:assert/strict";
import { test } from "node:test";
import { search, textOf } from "../src/find.ts";

const component = (name: string, description = "", parameters: [string, string][] = []) => ({
  library: "/libraries/Passives.SchLib",
  name,
  description,
  parts: 1,
  parameters,
});
const all = [
  component("CAP", "Capacitor for RES networks"),
  component("NTC_RES", "Thermistor"),
  component("RES", "Resistor", [["Value", "10k"], ["Footprint", "R0603"]]),
  component("RES", "Resistor", [["Value", "4k7"]]),
];
const found = (typed: string) => search(all, all.map(textOf), typed).map((c) => all.indexOf(c));

test("names come before descriptions, and otherwise the order stays", () => {
  assert.deepEqual(found("res"), [2, 3, 1, 0]);
  assert.deepEqual(found(""), [0, 1, 2, 3]);
});

test("every word has to be somewhere", () => {
  assert.deepEqual(found("resistor 10K"), [2]);
  assert.deepEqual(found("value=4k7"), [3]);
  assert.deepEqual(found("0603"), [2]);
  assert.deepEqual(found("passives thermistor"), [1]);
  assert.deepEqual(found("libraries"), []);
  assert.deepEqual(found("res diode"), []);
});
