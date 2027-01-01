// Editing the next piece of an interactive route while the pointer stays put.
import type { Conflicts, RouteSizes, ViaSize } from "./api";
import { length, parseLength, type Units } from "./units.ts";

export interface RoutingOptions {
  width: number;
  gap?: number;
  via: ViaSize;
  conflicts: Conflicts;
}

export interface PausedRoute extends RoutingOptions {
  sizes: RouteSizes;
  isPair?: boolean;
  resume: (options?: RoutingOptions) => void;
}

/**
 * What was changed of the sizes on show. Only that stays the same on other layers. For the rest, each layer has what its
 * own rule prefers.
 */
export const chosenSizes = (
  shown: { width: number; via: ViaSize },
  options: RoutingOptions,
): { width: number | null; via: ViaSize | null } => ({
  width: options.width === shown.width ? null : options.width,
  via: options.via.diameter === shown.via.diameter && options.via.hole === shown.via.hole ? null : options.via,
});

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
