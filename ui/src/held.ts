// What moves along with the pointer, and stays where it was let go until the change has been made.
// Without that, objects would be back in their old place for a moment.

import type { Point } from "./api";

export interface Shown<Shapes> {
  shapes: Shapes;
  /** How far from where they were made the shapes are drawn. */
  by: Point;
}

export class Held<Shapes> {
  /** What was drawn last at the pointer. */
  private drawn: Shown<Shapes> | null = null;
  /** What was let go, and the objects of the page that it stands for. */
  private left: (Shown<Shapes> & { hide: readonly number[] }) | null = null;

  /** Notes what is to be drawn with the pointer at a point, and gives it back. */
  draw(ghost: { shapes: Shapes; from: Point } | null | undefined, at: Point): Shown<Shapes> | null {
    const by: Point = ghost ? [at[0] - ghost.from[0], at[1] - ghost.from[1]] : [0, 0];
    this.drawn = ghost ? { shapes: ghost.shapes, by } : null;
    return this.drawn;
  }

  /** The user chose a place, so what was drawn stays there. */
  letGo(hide: readonly number[] = []) {
    this.left = this.drawn && { ...this.drawn, hide };
    this.drawn = null;
  }

  /** The page shows the change now, or there is none. Returns whether something was left. */
  clear(): boolean {
    const { left } = this;
    this.drawn = null;
    this.left = null;
    return left !== null;
  }

  get waiting(): Shown<Shapes> | null {
    return this.left;
  }

  /** Objects not to draw, because what was let go stands for them. */
  get hidden(): readonly number[] {
    return this.left?.hide ?? [];
  }
}
