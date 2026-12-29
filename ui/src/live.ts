// Live highlighting: what lights up while the pointer moves over a board.

import type { Summary } from "./api";
import type { Settings } from "./settings";

/** Copper that covers most of many boards. Its net would flash wherever the pointer goes. */
const POURED = new Set(["Region", "Polygon"]);

export type Light = { net: string } | { component: number };

/**
 * What lights up while the pointer is there: the net of a track, pad or via, or else the component. The top object
 * comes first.
 */
export function toLight(
  under: readonly Pick<Summary, "object" | "kind" | "net">[],
  isShift: boolean,
  { liveHighlight, liveWithShift }: Pick<Settings, "liveHighlight" | "liveWithShift">,
): Light | null {
  if (!liveHighlight || (liveWithShift && !isShift)) return null;
  for (const { object, kind, net } of under) {
    if (kind === "Component") return { component: object };
    if (net && (isShift || !POURED.has(kind))) return { net };
  }
  return null;
}
