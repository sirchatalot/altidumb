// Colors, and those that Altium offers for nets.

import type { Rgb } from "./api";

/** What Altium's menu has. */
export const NET_COLORS: [string, Rgb][] = [
  ["&Blue", [0x6e, 0x6e, 0xff]],
  ["&Light Blue", [0x6e, 0xff, 0xff]],
  ["&Green", [0x00, 0xbe, 0x00]],
  ["&Dark Green", [0x38, 0x76, 0x1d]],
  ["&Red", [0xff, 0x6e, 0x6e]],
  ["&Fuchsia", [0xff, 0x6e, 0xff]],
  ["&Yellow", [0xff, 0xd9, 0x00]],
];

export const hex = (color: Rgb) => `#${color.map((c) => c.toString(16).padStart(2, "0")).join("")}`;

export const fromHex = (text: string): Rgb => {
  const number = Number.parseInt(text.slice(1), 16);
  return [number >> 16, (number >> 8) & 255, number & 255];
};
