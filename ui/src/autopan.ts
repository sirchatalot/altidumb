// Auto Pan: what is seen moves on while something is drawn or dragged and the pointer is at the edge of the window.

import type { Point } from "./api";

/** With Altium's names: at a constant speed, in steps, or once so that the place at the pointer comes to the middle. */
export type PanStyle = "adaptive" | "jump" | "recenter";

export interface Panning {
  style: PanStyle;
  /** For a constant speed, in pixels per second. */
  speed: number;
  /** The time between two steps, in milliseconds. */
  pause: number;
  /** How far a step goes, in mils, and while Shift is held. */
  step: number;
  shiftStep: number;
}

/** How near to the edge counts as at it, in pixels. */
const EDGE = 16;
/** The pointer has to stay there for a moment, so that nothing moves when it goes on to a panel. In milliseconds. */
const PATIENCE = 250;

/** Which edges the pointer is at, or past: -1 for left and top, and 1 for right and bottom. */
export function edgesAt([x, y]: Point, [width, height]: Point): Point {
  const side = (at: number, size: number) => (at < EDGE ? -1 : at > size - EDGE ? 1 : 0);
  return [side(x, width), side(y, height)];
}

/** Where the middle of the window may go: on the sheet or board, or back towards it. `area` has its corners. */
export function within(from: Point, to: Point, area: readonly number[]): Point {
  const along = (axis: 0 | 1) => {
    const [low, high] = [Math.min(area[axis], from[axis]), Math.max(area[axis + 2], from[axis])];
    return Math.min(Math.max(to[axis], low), high);
  };
  return [along(0), along(1)];
}

/** One stay at an edge. */
export class EdgeStay {
  private steps = 0;
  private before: number;
  private readonly since: number;

  constructor(now: number) {
    this.since = now;
    this.before = now + PATIENCE;
  }

  /** How many pixels to move by now. `scale` is how many pixels a mil has. */
  pan(now: number, at: Point, size: Point, how: Panning, scale: number, shift: boolean): Point {
    const edges = edgesAt(at, size);
    if (now < this.since + PATIENCE) return [0, 0];
    if (how.style === "recenter") {
      // A window can't put the pointer back in the middle, so this waits until the pointer leaves the edge.
      return this.steps++ === 0 ? [at[0] - size[0] / 2, at[1] - size[1] / 2] : [0, 0];
    }
    if (how.style === "adaptive") {
      const far = (how.speed * (now - this.before)) / 1000;
      this.before = now;
      return [edges[0] * far, edges[1] * far];
    }
    if (this.steps > 0 && now < this.before + how.pause) return [0, 0];
    this.steps++;
    this.before = now;
    const far = (shift ? how.shiftStep : how.step) * scale;
    return [edges[0] * far, edges[1] * far];
  }
}
