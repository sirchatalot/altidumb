// Live highlighting: what lights up while the pointer moves over a board.

import type { Summary } from "./api";
import type { Settings } from "./settings";

/** Copper that covers most of many boards. Its net would flash wherever the pointer goes. */
const POURED = new Set(["Region", "Polygon"]);

export type Light = { net: string };

const isPoured = (kind: string, owner?: string | null) =>
  POURED.has(kind) && !(kind === "Region" && owner != null);

/**
 * What lights up while the pointer is there: the net of a track, pad, via, custom-shape pad
 * region, or ratsnest connection line (or poured copper when Shift is held). As in Altium,
 * live highlighting only highlights nets, not components or unconnected pins.
 */
export function toLight(
  under: readonly (Pick<Summary, "object" | "kind" | "net"> & { owner?: string | null })[],
  isShift: boolean,
  { liveHighlight, liveWithShift }: Pick<Settings, "liveHighlight" | "liveWithShift">,
): Light | null {
  if (!liveHighlight || (liveWithShift && !isShift)) return null;
  for (const { kind, net, owner } of under) {
    if (net && !isPoured(kind, owner)) return { net };
  }
  if (isShift) {
    for (const { net } of under) {
      if (net) return { net };
    }
  }
  return null;
}
