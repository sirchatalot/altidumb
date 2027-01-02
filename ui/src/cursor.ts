// Mode-specific snap cursor drawn at the snapped target point while the OS pointer stays free.

import type { Point } from "./api";
import type { Cursor, SheetCursor } from "./settings";

export interface CursorSegment {
  from: Point;
  to: Point;
  width: number;
  color: [number, number, number, number];
}

export interface CursorRing {
  at: Point;
  radius: number;
  width: number;
  color: [number, number, number, number];
}

export interface SnapCursor {
  lines: CursorSegment[];
  rings: CursorRing[];
}

const SCH_CROSS: [number, number, number, number] = [90, 90, 90, 255];
const SCH_SNAP_X: [number, number, number, number] = [100, 100, 100, 255];
const SCH_HOTSPOT: [number, number, number, number] = [220, 0, 0, 255];
const PCB_SNAP: [number, number, number, number] = [0, 230, 100, 255];

/** A color such as `#00e664`. */
export const fromHex = (hex: string): CursorSegment["color"] => {
  const part = (at: number) => parseInt(hex.slice(at, at + 2), 16);
  return [part(1), part(3), part(5), 255];
};

/** Line segments of the action cursor at `at`, scaled by one screen pixel in scene units. */
export function cursorLines(
  cursor: Cursor | SheetCursor,
  at: Point,
  pixel: number,
): [Point, Point][] {
  const far = cursor === "large90" ? 1e6 : (cursor === "tiny45" ? 6 : 12) * pixel;
  const [x, y] = at;
  if (cursor === "small45" || cursor === "tiny45") {
    return [
      [
        [x - far, y - far],
        [x + far, y + far],
      ],
      [
        [x - far, y + far],
        [x + far, y - far],
      ],
    ];
  }
  return [
    [
      [x - far, y],
      [x + far, y],
    ],
    [
      [x, y - far],
      [x, y + far],
    ],
  ];
}

function xMark(
  at: Point,
  size: number,
  width: number,
  color: [number, number, number, number],
): CursorSegment[] {
  const [x, y] = at;
  return [
    { from: [x - size, y - size], to: [x + size, y + size], width, color },
    { from: [x - size, y + size], to: [x + size, y - size], width, color },
  ];
}

/**
 * Builds the mode-specific snap cursor at `at` while leaving the OS mouse pointer free:
 * - Schematic: crosshair + small gray X on grid snap, turning into a bold red X on an electrical hotspot.
 * - PCB: crosshair in the color of Preferences that adds a snap circle around it when locked onto an object hotspot.
 */
export function snapCursor(
  editor: "sch" | "pcb",
  cursor: Cursor | SheetCursor,
  at: Point,
  pixel: number,
  {
    snapping = false,
    hotspot = false,
    color = PCB_SNAP,
  }: { snapping?: boolean; hotspot?: boolean; color?: CursorSegment["color"] } = {},
): SnapCursor {
  const lines: CursorSegment[] = [];
  const rings: CursorRing[] = [];
  if (editor === "sch") {
    for (const [from, to] of cursorLines(cursor, at, pixel)) {
      lines.push({ from, to, width: pixel, color: SCH_CROSS });
    }
    if (hotspot) {
      lines.push(...xMark(at, 6 * pixel, 2 * pixel, SCH_HOTSPOT));
    } else if (snapping && cursor !== "small45" && cursor !== "tiny45") {
      lines.push(...xMark(at, 4.5 * pixel, 1.5 * pixel, SCH_SNAP_X));
    }
    return { lines, rings };
  }
  for (const [from, to] of cursorLines(cursor, at, pixel)) {
    lines.push({ from, to, width: 1.25 * pixel, color });
  }
  if (hotspot) {
    rings.push({ at, radius: 7 * pixel, width: 1.5 * pixel, color });
  }
  return { lines, rings };
}
