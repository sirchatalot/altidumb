// Editing the next piece of an interactive route while the pointer stays put.
import type { Conflicts, RouteSizes, ViaSize } from "./api";
import { length, parseLength, type Units } from "./units.ts";

export interface RoutingOptions {
  width: number;
  via: ViaSize;
  conflicts: Conflicts;
}

export interface PausedRoute extends RoutingOptions {
  sizes: RouteSizes;
  resume: (options?: RoutingOptions) => void;
}

export function routingLengths(
  input: { width: string; diameter: string; hole: string },
  units: Units,
  sizes: RouteSizes,
) {
  const read = (text: string, [min, max]: RouteSizes["limits"], original: number) => {
    // The displayed value may have been rounded past a rule boundary.
    const n = text === length(original, units) ? original : parseLength(text, units);
    if (n === null || !Number.isFinite(n) || n <= 0) return null;
    if (min !== null && n < min) return null;
    if (max !== null && n > max) return null;
    return n;
  };
  const width = read(input.width, sizes.limits, sizes.width);
  const diameter = read(input.diameter, sizes.diameter_limits, sizes.via.diameter);
  const hole = read(input.hole, sizes.hole_limits, sizes.via.hole);
  return { width, diameter, hole: diameter !== null && hole !== null && hole >= diameter ? null : hole };
}
