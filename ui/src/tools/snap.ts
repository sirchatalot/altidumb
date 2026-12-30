// Pure snap and drag decisions shared by tools and tests.

import type { Listing, Point, Summary } from "../api";
import type { CompDrag } from "../settings";

const TEXT_KINDS = new Set(["Designator", "Comment", "Text"]);

/** Whether a board object stands for a component (or a non-text primitive owned by one). */
export const isComponentObject = (object: Pick<Summary, "kind" | "owner">): boolean =>
  object.kind === "Component" || (object.owner !== null && !TEXT_KINDS.has(object.kind));

/**
 * The pad center of a component nearest to `at`, in scene coordinates (shifted by `origin`).
 * Used for PCB Editor's Smart Component Snap preference.
 */
export function nearestPad(table: Listing, origin: Point, at: Point): Point | null {
  const column = table.columns.findIndex(([name]) => name === "Location");
  if (column < 0) return null;
  let best: Point | null = null;
  let closest = Infinity;
  for (const object of table.objects) {
    if (object.kind !== "Pad") continue;
    const cell = object.cells.find(([index]) => index === column);
    if (!cell || cell[1].type !== "point") continue;
    const place: Point = [cell[1].value[0] - origin[0], cell[1].value[1] - origin[1]];
    const away = Math.hypot(place[0] - at[0], place[1] - at[1]);
    if (away < closest) {
      closest = away;
      best = place;
    }
  }
  return best;
}

/** Whether a board drag keeps connected tracks attached to components. */
export function shouldDragComponent(
  compDrag: CompDrag,
  grabbed: boolean,
  keepWires: boolean,
  objects: readonly Pick<Summary, "kind" | "owner">[],
): boolean {
  if (keepWires) return true;
  return grabbed && compDrag === "connectedTracks" && objects.some(isComponentObject);
}

/**
 * Whether dragging on a schematic keeps wires connected.
 * With Always Drag enabled, wires stay attached by default and Ctrl temporarily detaches them;
 * with Always Drag disabled, Ctrl drags wires along.
 */
export const sheetKeepWires = (alwaysDrag: boolean, ctrlHeld: boolean): boolean =>
  alwaysDrag !== ctrlHeld;
