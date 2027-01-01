import assert from "node:assert/strict";
import { test } from "node:test";
import { toLight } from "../src/live.ts";
import { DEFAULTS } from "../src/settings.ts";

const track = { object: 1, kind: "Track", net: "USB_N" };
const poured = { object: 2, kind: "Region", net: "GND" };
const text = { object: 3, kind: "Text", net: null };
const pad = { object: 4, kind: "Pad", net: "GND" };
const component = { object: 5, kind: "Component", net: null };

test("the net under the pointer lights up without any key", () => {
  assert.deepEqual(toLight([text, track, poured], false, DEFAULTS), { net: "USB_N" });
  assert.deepEqual(toLight([poured, track], false, DEFAULTS), { net: "USB_N" });
  assert.deepEqual(toLight([], false, DEFAULTS), null);
});

test("poured copper only lights up with Shift", () => {
  assert.deepEqual(toLight([poured], false, DEFAULTS), null);
  assert.deepEqual(toLight([poured], true, DEFAULTS), { net: "GND" });
});

test("both preferences are heeded", () => {
  const withShift = { liveHighlight: true, liveWithShift: true };
  assert.deepEqual(toLight([track], false, withShift), null);
  assert.deepEqual(toLight([track], true, withShift), { net: "USB_N" });
  assert.deepEqual(toLight([track], true, { liveHighlight: false, liveWithShift: false }), null);
});

test("only nets light up; components and unconnected pads do not (#36)", () => {
  assert.deepEqual(toLight([pad, component, poured], false, DEFAULTS), { net: "GND" });
  assert.deepEqual(toLight([component, poured], false, DEFAULTS), null);
  assert.deepEqual(toLight([poured, component], false, DEFAULTS), null);
  assert.deepEqual(toLight([component, poured], true, DEFAULTS), { net: "GND" });
  assert.deepEqual(toLight([component], false, DEFAULTS), null);
  // A track that runs under a component still highlights its net.
  assert.deepEqual(toLight([track, component], false, DEFAULTS), { net: "USB_N" });
  // Unconnected pads (net == null) do not trigger component highlighting (#36).
  assert.deepEqual(toLight([{ ...pad, net: null }, component], false, DEFAULTS), null);
  // A pad overlapped by its component's 3D body or silkscreen still highlights its net (#36).
  assert.deepEqual(toLight([component, pad], false, DEFAULTS), { net: "GND" });
  // A custom-shape component pad (Region owned by a component) highlights its net without Shift (#36).
  const customPad = { object: 7, kind: "Region", net: "DC_12V", owner: "U1" };
  assert.deepEqual(toLight([component, customPad], false, DEFAULTS), { net: "DC_12V" });
  // Passing over a ratsnest connection line highlights its net (#36).
  const ratsnest = { object: 6, kind: "Connection", net: "DC_12V" };
  assert.deepEqual(toLight([ratsnest], false, DEFAULTS), { net: "DC_12V" });
  assert.deepEqual(toLight([component, ratsnest], false, DEFAULTS), { net: "DC_12V" });
});
