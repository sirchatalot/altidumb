// The order in which polygons are poured: only that of polygons on one layer matters.

import type { PolygonEntry } from "./api.ts";

/** By layer, and on each layer from the first to be poured to the last. */
export function reordered(polygons: PolygonEntry[]): PolygonEntry[] {
  return polygons.toSorted((a, b) => a.layer - b.layer || a.order - b.order || a.index - b.index);
}

/** Gives polygons on the layers of `now` the numbers that go with their places in a new list. */
function numbered(now: PolygonEntry[], wanted: PolygonEntry[]): PolygonEntry[] {
  return wanted.map((polygon, at) => {
    // The numbers of a layer stay the same, and only go to others. Some files have one twice.
    const own = now.filter((p) => p.layer === polygon.layer).map((p) => p.order);
    own.sort((a, b) => a - b);
    for (let i = 1; i < own.length; i++) own[i] = Math.max(own[i], own[i - 1] + 1);
    const place = wanted.slice(0, at).filter((p) => p.layer === polygon.layer).length;
    return own[place] === polygon.order ? polygon : { ...polygon, order: own[place] };
  });
}

/** Moves a polygon up (-1) or down among those of its layer. The same list if it can't go there. */
export function moved(polygons: PolygonEntry[], index: number, by: 1 | -1): PolygonEntry[] {
  const at = polygons.findIndex((p) => p.index === index);
  const other = polygons[at + by];
  if (other?.layer !== polygons[at].layer) return polygons;
  return numbered(polygons, polygons.with(at, other).with(at + by, polygons[at]));
}

/** The smallest first on each layer. */
export function byArea(polygons: PolygonEntry[]): PolygonEntry[] {
  const sorted = polygons.toSorted((a, b) => a.layer - b.layer || a.area - b.area);
  return numbered(polygons, sorted);
}
