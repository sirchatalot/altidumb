// Shapes to draw while the user places something.

import type { Point } from "./api";

export type Line = [Point, Point];

/** `A9` becomes `A10` (or advances by `step`). Text without a number at the end stays the same. */
export function increment(text: string, step = 1): string {
  const by = Number.isFinite(step) ? Math.trunc(step) : 1;
  return text.replace(/\d+$/, (digits) =>
    String(Math.max(0, Number(digits) + by)).padStart(digits.length, "0"),
  );
}

/** How lines turn corners, in the order Shift+Space goes through. */
export const CORNERS = ["90", "45", "any"] as const;
export type Corner = (typeof CORNERS)[number];

/** The points between two others, for corners that have to be 90 or 45 degrees. */
export function corner(from: Point, to: Point, mode: Corner, late: boolean): Point[] {
  const [dx, dy] = [to[0] - from[0], to[1] - from[1]];
  if (mode === "any" || dx === 0 || dy === 0) return [];
  if (mode === "90") return [late ? [from[0], to[1]] : [to[0], from[1]]];
  const diagonal = Math.min(Math.abs(dx), Math.abs(dy));
  if (diagonal === Math.max(Math.abs(dx), Math.abs(dy))) return [];
  const step: Point = [Math.sign(dx) * diagonal, Math.sign(dy) * diagonal];
  return [late ? [from[0] + step[0], from[1] + step[1]] : [to[0] - step[0], to[1] - step[1]]];
}

export const joined = (points: Point[]): Line[] => points.slice(1).map((to, i) => [points[i], to]);

/** The outline of part of an ellipse, from one angle to another, counterclockwise. */
export function outline(center: Point, rx: number, ry: number, start = 0, end = 360): Line[] {
  const sweep = ((end - start) % 360 + 360) % 360 || 360;
  const steps = Math.max(4, Math.ceil(sweep / 6));
  const points = Array.from({ length: steps + 1 }, (_, i): Point => {
    const angle = ((start + (sweep * i) / steps) * Math.PI) / 180;
    return [center[0] + rx * Math.cos(angle), center[1] + ry * Math.sin(angle)];
  });
  return joined(points);
}

export const distance = (a: Point, b: Point) => Math.hypot(b[0] - a[0], b[1] - a[1]);
export const angle = (a: Point, b: Point) => (Math.atan2(b[1] - a[1], b[0] - a[0]) * 180) / Math.PI;

export const box = ([x1, y1]: Point, [x2, y2]: Point): Line[] =>
  joined([[x1, y1], [x2, y1], [x2, y2], [x1, y2], [x1, y1]]);

/**
 * The center of a quarter of a circle that goes counterclockwise from one point to another, as Altium's
 * Arc (Edge) places them.
 */
export function quarterCenter([ax, ay]: Point, [bx, by]: Point): Point {
  return [(ax + bx - (by - ay)) / 2, (ay + by + (bx - ax)) / 2];
}
