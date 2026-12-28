import assert from "node:assert/strict";
import { test } from "node:test";
import { pairsByName } from "../src/pairs.ts";

test("pairs are found by the names of their nets", () => {
  const nets = ["USB_D_P", "USB_D_N", "GND", "CLK+", "CLK-", "can_h", "CAN_L", "RFP", "RFN", "VCC_P", "N", "P"];
  const names = pairsByName(nets, []).map((p) => [p.name, p.positive, p.negative]);
  assert.deepEqual(names, [
    ["USB_D", "USB_D_P", "USB_D_N"],
    ["CLK", "CLK+", "CLK-"],
    ["can", "can_h", "CAN_L"],
    ["RF", "RFP", "RFN"],
  ]);
  // Nets and names that are in a pair already don't count.
  const pairs = [
    { name: "RF", positive: "A", negative: "B" },
    { name: "X", positive: "CLK+", negative: "C" },
  ];
  assert.deepEqual(pairsByName(nets, pairs).map((p) => p.name), ["USB_D", "can"]);
});
