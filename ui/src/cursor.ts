// Crosshair lines drawn at the pointer while a tool is active.

import type { Point } from "./api";
import type { Cursor, SheetCursor } from "./settings";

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
