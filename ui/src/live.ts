// Live highlighting: which net lights up while the pointer moves over a board.

import type { Summary } from "./api";
import type { Settings } from "./settings";

/** Copper that covers most of many boards. Its net would flash wherever the pointer goes. */
const POURED = new Set(["Region", "Polygon"]);

/** The net of what is under the pointer, the top object first, if it should light up. */
export function netToLight(
  under: readonly Pick<Summary, "kind" | "net">[],
  isShift: boolean,
  { liveHighlight, liveWithShift }: Pick<Settings, "liveHighlight" | "liveWithShift">,
): string | null {
  if (!liveHighlight || (liveWithShift && !isShift)) return null;
  return under.find((o) => o.net && (isShift || !POURED.has(o.kind)))?.net ?? null;
}
