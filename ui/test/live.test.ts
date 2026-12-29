import assert from "node:assert/strict";
import { test } from "node:test";
import { netToLight } from "../src/live.ts";
import { DEFAULTS } from "../src/settings.ts";

const track = { kind: "Track", net: "USB_N" };
const poured = { kind: "Region", net: "GND" };
const text = { kind: "Text", net: null };

test("the net under the pointer lights up without any key", () => {
  assert.equal(netToLight([text, track, poured], false, DEFAULTS), "USB_N");
  assert.equal(netToLight([poured, track], false, DEFAULTS), "USB_N");
  assert.equal(netToLight([], false, DEFAULTS), null);
});

test("poured copper only lights up with Shift", () => {
  assert.equal(netToLight([poured], false, DEFAULTS), null);
  assert.equal(netToLight([poured], true, DEFAULTS), "GND");
});

test("both preferences are heeded", () => {
  const withShift = { liveHighlight: true, liveWithShift: true };
  assert.equal(netToLight([track], false, withShift), null);
  assert.equal(netToLight([track], true, withShift), "USB_N");
  assert.equal(netToLight([track], true, { liveHighlight: false, liveWithShift: false }), null);
});
