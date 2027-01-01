// Design rule violations in the design space: found while the user works, and shown where they are.

import { api, type Point, type Rect, type RuleSets, type Violation } from "./api";
import { play } from "./sounds";
import type { Item } from "./menus";
import type { Lines } from "./renderer";
import { settings } from "./settings";
import type { Space } from "./space";
import { inUnits, length, type Units } from "./units";
import { told } from "./language.ts";

/** What files say in general, for those that don't say anything. */
const DEFAULT: RuleSets = {
  online: ["Clearance", "ShortCircuit", "Width", "SilkToSilkClearance", "ComponentClearance"],
  batch: [],
};

/** The kinds whose objects are covered by a pattern. All others only have a marker, as in Altium. */
const COVERED = new Set(["Clearance", "Width", "ComponentClearance"]);

const COLOR = [0, 255, 0, 255];
/** Everything that was wrong with each board the last time, so that it's clear what is new. */
const known = new Map<string, Set<string>>();
/** Boards that are being checked, and whether they have changed since that began. */
const busy = new Map<string, boolean>();

const texts = (found: Violation[]) => new Set(found.map((v) => v.text));

/**
 * Checks a board that was opened or changed. What wasn't wrong before is shown, and what was shown
 * goes away once it is right.
 */
export async function watch(space: Space) {
  const { path } = space.place;
  if (space.kind !== "board" || !settings.value.onlineCheck) return;
  if (busy.has(path)) {
    busy.set(path, true);
    return;
  }
  try {
    let found: Violation[];
    let sets: RuleSets | null;
    do {
      busy.set(path, false);
      [found, sets] = await Promise.all([api.checkRules(path, "any"), api.ruleSets(path)]);
    } while (busy.get(path));
    const before = known.get(path);
    known.set(path, texts(found));
    if (!before) return;
    const shown = texts(space.violations.value);
    const kinds = new Set((sets ?? DEFAULT).online);
    const isNew = (v: Violation) => kinds.has(v.rule) && !before.has(v.text);
    space.showViolations(found.filter((v) => v.level !== "Warning" && (shown.has(v.text) || isNew(v))));
    if (found.some((v) => v.level !== "Warning" && isNew(v) && !shown.has(v.text))) play("alarm");
  } finally {
    busy.delete(path);
  }
}

/** Shows what a check on demand found. Planes have no objects, only a place. */
export function showFound(space: Space, found: Violation[]) {
  space.showViolations(found.filter((v) => v.objects.length > 0 || v.mark));
}

export function forgetViolations(path: string) {
  known.delete(path);
}

/** The objects to cover with the pattern. */
export function covered(violations: Violation[]): number[] {
  return violations.filter((v) => COVERED.has(v.rule)).flatMap((v) => v.objects);
}

/** The area to show for a violation. */
export function areaOf({ mark }: Violation): Rect | null {
  if (!mark) return null;
  const { from, to } = mark;
  const across = [Math.min(from[0], to[0]), Math.max(from[0], to[0])];
  const up = [Math.min(from[1], to[1]), Math.max(from[1], to[1])];
  return [across[0], up[0], across[1], up[1]];
}

/** Selects the objects of a violation and goes there. */
export async function showViolation(space: Space, violation: Violation) {
  const description = await space.select(violation.objects);
  const area = areaOf(violation) ?? description?.bounds;
  if (area) space.show(area);
}

/** Violations at the pointer, as items of a menu that lead to them. */
export function violationsHere(space: Space): Item[] {
  const at = space.pointer.value;
  const under = new Set(space.hover.value.map((o) => o.object));
  const near = 8 * space.pixel;
  const isHere = (v: Violation) => {
    const area = areaOf(v);
    const [left, bottom, right, top] = area ?? [Infinity, Infinity, -Infinity, -Infinity];
    const inside =
      at[0] >= left - near && at[0] <= right + near && at[1] >= bottom - near && at[1] <= top + near;
    return inside || (COVERED.has(v.rule) && v.objects.some((o) => under.has(o)));
  };
  const found = space.violations.value.filter(isHere).slice(0, 20);
  return found.map((v) => ({ label: told(inUnits(v.text, space.units.value)).replaceAll("&", ""), act: () => showViolation(space, v) }));
}

// Strokes on a grid of 4 by 6, for the few characters that markers need.
const GLYPHS: Record<string, number[][]> = {
  "0": [[0, 1, 0, 5, 1, 6, 3, 6, 4, 5, 4, 1, 3, 0, 1, 0, 0, 1]],
  "1": [[1, 5, 2, 6, 2, 0], [1, 0, 3, 0]],
  "2": [[0, 5, 1, 6, 3, 6, 4, 5, 4, 4, 0, 0, 4, 0]],
  "3": [[0, 6, 4, 6, 2, 4, 3, 4, 4, 3, 4, 1, 3, 0, 1, 0, 0, 1]],
  "4": [[3, 0, 3, 6, 0, 2, 4, 2]],
  "5": [[4, 6, 0, 6, 0, 3, 3, 3, 4, 2, 4, 1, 3, 0, 0, 0]],
  "6": [[4, 6, 2, 6, 0, 4, 0, 1, 1, 0, 3, 0, 4, 1, 4, 2, 3, 3, 0, 3]],
  "7": [[0, 6, 4, 6, 1, 0]],
  "8": [[1, 3, 0, 4, 0, 5, 1, 6, 3, 6, 4, 5, 4, 4, 3, 3, 1, 3, 0, 2, 0, 1, 1, 0, 3, 0, 4, 1, 4, 2, 3, 3]],
  "9": [[0, 0, 2, 0, 4, 2, 4, 5, 3, 6, 1, 6, 0, 5, 0, 4, 1, 3, 4, 3]],
  ".": [[2, 0, 2, 0.4]],
  "-": [[0, 3, 4, 3]],
  "<": [[4, 5, 0, 3, 4, 1]],
  ">": [[0, 5, 4, 3, 0, 1]],
  m: [[0, 0, 0, 4, 1.5, 4, 2, 3.5, 2, 0], [2, 3.5, 2.5, 4, 3.5, 4, 4, 3.5, 4, 0]],
  i: [[2, 0, 2, 4], [2, 5.5, 2, 5.8]],
  l: [[1.5, 6, 1.5, 1, 2.5, 0]],
};
const ADVANCE = 5.5;

/** Draws text of a fixed size on the screen. `pixel` is how many mils one takes. */
function write(lines: Lines, text: string, at: Point, pixel: number, mirrored: boolean) {
  const unit = 1.7 * pixel;
  const way = mirrored ? -1 : 1;
  [...text].forEach((character, n) => {
    for (const stroke of GLYPHS[character] ?? []) {
      const point = (i: number): Point => [
        at[0] + way * (n * ADVANCE + stroke[i]) * unit,
        at[1] + stroke[i + 1] * unit,
      ];
      for (let i = 0; i + 3 < stroke.length; i += 2) {
        lines.line(point(i), point(i + 2), 1.3 * pixel, COLOR);
      }
    }
  });
}

/** Where to draw, and how. */
interface Screen {
  /** How many mils one pixel takes. */
  pixel: number;
  mirrored: boolean;
  units: Units;
  /** What can be seen. */
  area: Rect;
  isShown: (layer: number) => boolean;
}

/** Draws a marker for each violation. Returns whether there was anything to draw. */
export function drawMarks(lines: Lines, violations: Violation[], screen: Screen): boolean {
  const { pixel, area } = screen;
  let any = false;
  for (const violation of violations) {
    const { mark } = violation;
    const box = areaOf(violation);
    if (!mark || !box || !screen.isShown(mark.layer)) continue;
    if (box[0] > area[2] || box[2] < area[0] || box[1] > area[3] || box[3] < area[1]) continue;
    any = true;
    const { from, to } = mark;
    const [dx, dy] = [to[0] - from[0], to[1] - from[1]];
    const size = Math.hypot(dx, dy);
    if (size > 0) {
      lines.line(from, to, 1.5 * pixel, COLOR);
      // A bar at both ends.
      const bar = [(-dy / size) * 4 * pixel, (dx / size) * 4 * pixel];
      for (const [x, y] of [from, to]) {
        lines.line([x - bar[0], y - bar[1]], [x + bar[0], y + bar[1]], 1.5 * pixel, COLOR);
      }
    }
    // Something that can be seen from far away.
    if (size < 12 * pixel) {
      const [x, y] = [(from[0] + to[0]) / 2, (from[1] + to[1]) / 2];
      const corner = (i: number): Point => {
        const angle = (i * Math.PI) / 6;
        return [x + 9 * pixel * Math.cos(angle), y + 9 * pixel * Math.sin(angle)];
      };
      for (let i = 0; i < 12; i++) lines.line(corner(i), corner(i + 1), 1.5 * pixel, COLOR);
    }
    // Texts would only cover each other from further away.
    if (mark.limit && pixel < 2) {
      const [limit, isMost] = mark.limit;
      const text = `${isMost ? ">" : "<"}${length(limit, screen.units)}`;
      const side = screen.mirrored ? -1 : 1;
      const [right, top] = [screen.mirrored ? box[0] : box[2], box[3]];
      write(lines, text, [right + side * 10 * pixel, top + 8 * pixel], pixel, screen.mirrored);
    }
  }
  return any;
}
