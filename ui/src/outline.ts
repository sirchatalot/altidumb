// What dragging a corner or a side of an outline can do, for the board's border and for polygons.

import type { BorderChange, Point } from "./api";
import { distance } from "./geometry.ts";
import { t } from "./language.ts";
import type { Units } from "./units";

/** In the order that Shift+Space goes through. The names are Altium's. */
const CORNER_WAYS = ["move", "segment", "arc"] as const;
const SIDE_WAYS = ["move", "break", "incurvate"] as const;
export type CornerWay = (typeof CORNER_WAYS)[number];
export type SideWay = (typeof SIDE_WAYS)[number];

export const CORNER_PROMPTS: Record<CornerWay, string> = {
  move: t("Moving Vertex: Shift+Space changes the mode, Delete removes the vertex"),
  segment: t("Miter to Segment: Shift+Space changes the mode, comma and period the size"),
  arc: t("Miter to Arc: Shift+Space changes the mode, comma and period the radius"),
};
export const SIDE_PROMPTS: Record<SideWay, string> = {
  move: t("Move: Shift+Space changes the mode"),
  break: t("Break: Shift+Space changes the mode"),
  incurvate: t("Incurvate: Shift+Space changes the mode"),
};

const after = <T>(ways: readonly T[], way: T): T => ways[(ways.indexOf(way) + 1) % ways.length];
export const nextCornerWay = (way: CornerWay): CornerWay => after(CORNER_WAYS, way);
export const nextSideWay = (way: SideWay): SideWay => after(SIDE_WAYS, way);

/** The change to a corner. `size` is the radius of its arc, or where its slanted side begins. */
export function cornerChange(way: CornerWay, handle: number, to: Point, size: number): BorderChange {
  if (way === "move") return { type: "reshape", handle, to };
  return { type: "cut", handle, to, size, round: way === "arc" };
}

export function sideChange(way: SideWay, handle: number, to: Point): BorderChange {
  if (way === "move") return { type: "reshape", handle, to };
  return { type: way === "break" ? "split" : "bow", handle, to };
}

/** A size after a press of comma or period: steps of 1 mil or 0.025 mm, and with Shift of 10 mil or 0.254 mm. */
export function stepped(size: number, way: 1 | -1, fast: boolean, units: Units): number {
  const metric = fast ? 0.254 : 0.025;
  const step = units === "mm" ? metric / 0.0254 : fast ? 10 : 1;
  return Math.max(step, Math.round((size + way * step) * 1e4) / 1e4);
}

/** The point of a closed line that is nearest to another. */
export function nearestOn(ring: Point[], at: Point): Point | null {
  return nearestSide(ring, at, true)?.point ?? null;
}

/** Open wires have no closing side between their last and first handles. */
export function nearestSide(points: Point[], at: Point, closed = false) {
  let found: { from: Point; to: Point; point: Point } | null = null;
  for (let i = 0; i < points.length - (closed ? 0 : 1); i++) {
    const from = points[i];
    const to = points[(i + 1) % points.length];
    const [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    const square = dx * dx + dy * dy;
    const part = square > 0 ? ((at[0] - from[0]) * dx + (at[1] - from[1]) * dy) / square : 0;
    const share = Math.min(1, Math.max(0, part));
    const point: Point = [from[0] + dx * share, from[1] + dy * share];
    if (!found || distance(point, at) < distance(found.point, at)) found = { from, to, point };
  }
  return found;
}
