// Boards in space: what is drawn, how it is looked at, and what is at a point on the screen.
//
// Positions are in mils. X and Y are as on the board, and Z points from the bottom side to the top,
// with 0 in the middle of the board.

import type { Flat, Hole, Point, Rect, Solid } from "./api";

export type Vector = [number, number, number];

/** Numbers for each corner of a triangle: where it is, and which way its surface faces. */
export const CORNER = 6;

export interface Part {
  object: number;
  /** Red, green and blue from 0 to 1, and opacity. */
  color: [number, number, number, number];
  /** Its corners in the mesh: the first, and how many. */
  first: number;
  count: number;
  /** Its 3D model, which is drawn instead of a block once it is there. */
  model: { id: string; frame: Vector[] } | null;
}

/** The shape of a part. */
export interface Model {
  /** As in a mesh. */
  corners: Float32Array;
  /** Which corners have which color. Those without one have the color of the part. */
  patches: { color: Vector | null; opacity: number; first: number; count: number }[];
}

export type Models = ReadonlyMap<string, Model>;

/** Takes apart what the command `board_models` says. */
export function unpack(bytes: ArrayBuffer): Map<string, Model> {
  const data = new DataView(bytes);
  const models = new Map<string, Model>();
  let at = 0;
  const word = () => data.getInt32((at += 4) - 4, true);
  while (at < bytes.byteLength) {
    const length = word();
    const id = new TextDecoder().decode(new Uint8Array(bytes, at, length));
    at += Math.ceil(length / 4) * 4;
    const parts: Float32Array[] = [];
    const patches: Model["patches"] = [];
    let first = 0;
    for (let left = word(); left > 0; left--) {
      const argb = word();
      const count = word();
      const color = [16, 8, 0].map((shift) => ((argb >> shift) & 255) / 255) as Vector;
      const opacity = argb === 0 ? 1 : (argb >>> 24) / 255;
      patches.push({ color: argb === 0 ? null : color, opacity, first, count });
      parts.push(new Float32Array(bytes, at, count * CORNER));
      at += count * CORNER * 4;
      first += count;
    }
    const corners = new Float32Array(first * CORNER);
    parts.reduce((offset, part) => {
      corners.set(part, offset);
      return offset + part.length;
    }, 0);
    models.set(id, { corners, patches });
  }
  return models;
}

/**
 * Numbers for each hole: where its middle is, half its length and which way that points, half its width,
 * the radius of its corners, whether it is plated, and the heights where it begins, on the side that it is
 * seen from, and where it ends.
 */
export const HOLE = 10;

/** The holes that are open on a side. */
function openings(holes: readonly Hole[], thickness: number, isBelow: boolean): Float32Array {
  const half = thickness / 2;
  const numbers = holes.flatMap(({ at, size, angle, corner, plated, from, to }) => {
    const isOpen = isBelow ? to === null : from <= 0;
    if (!isOpen) return [];
    // Those that go through have no floor, which is how they are told from the others.
    const end = isBelow ? half - from : half - (to ?? thickness);
    const [length, width] = [size[0] / 2, size[1] / 2];
    const way = [Math.cos(angle), Math.sin(angle)];
    return [...at, ...way, length, width, corner, plated ? 1 : 0, isBelow ? -half : half, end];
  });
  return new Float32Array(numbers);
}

export interface Mesh {
  corners: Float32Array;
  /** What is open on each side, with `HOLE` numbers for each. */
  holes: { top: Float32Array; bottom: Float32Array };
  /** The board's faces, seen from above and from below, and its sides. */
  top: Pick<Part, "first" | "count">;
  bottom: Pick<Part, "first" | "count">;
  sides: Pick<Part, "first" | "count">;
  parts: Part[];
  thickness: number;
}

const dot = (a: Vector, b: Vector) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a: Vector, b: Vector): Vector => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];
const minus = (a: Vector, b: Vector): Vector => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];

class Builder {
  numbers: number[] = [];

  get corners() {
    return this.numbers.length / CORNER;
  }

  /** The triangles of a shape at a height, counterclockwise as seen from where they face. */
  face({ triangles }: Flat, z: number, up: boolean) {
    for (let i = 0; i + 5 < triangles.length; i += 6) {
      const [ax, ay, bx, by, cx, cy] = triangles.slice(i, i + 6);
      const isLeft = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay) > 0;
      const order = isLeft === up ? [ax, ay, bx, by, cx, cy] : [ax, ay, cx, cy, bx, by];
      for (let c = 0; c < 6; c += 2) this.numbers.push(order[c], order[c + 1], z, 0, 0, up ? 1 : -1);
    }
  }

  /** What is between the edges of a shape at two heights. */
  walls({ rings }: Flat, low: number, high: number) {
    rings.forEach((ring, index) => {
      const count = ring.length / 2;
      let area = 0;
      for (let i = 0; i < count; i++) {
        const j = (i + 1) % count;
        area += ring[2 * i] * ring[2 * j + 1] - ring[2 * j] * ring[2 * i + 1];
      }
      // The inside is on the left of an outline that goes counterclockwise. That of a hole is outside.
      const forward = area > 0 === (index === 0);
      for (let i = 0; i < count; i++) {
        const [from, to] = forward ? [i, (i + 1) % count] : [(i + 1) % count, i];
        const [ax, ay, bx, by] = [ring[2 * from], ring[2 * from + 1], ring[2 * to], ring[2 * to + 1]];
        const length = Math.hypot(bx - ax, by - ay);
        if (length === 0) continue;
        const [nx, ny] = [(by - ay) / length, (ax - bx) / length];
        const corners: Vector[] = [
          [ax, ay, low],
          [bx, by, low],
          [bx, by, high],
          [ax, ay, low],
          [bx, by, high],
          [ax, ay, high],
        ];
        for (const corner of corners) this.numbers.push(...corner, nx, ny, 0);
      }
    });
  }
}

function box([left, bottom, right, top]: Rect): Flat {
  return {
    rings: [[left, bottom, right, bottom, right, top, left, top]],
    triangles: [left, bottom, right, bottom, right, top, left, bottom, right, top, left, top],
  };
}

/** Everything to draw. A footprint has no board, so it gets one that covers `area`. */
export function mesh([solid, thickness]: Solid, area: Rect): Mesh {
  const builder = new Builder();
  const section = (build: () => void) => {
    const first = builder.corners;
    build();
    return { first, count: builder.corners - first };
  };
  const half = thickness / 2;
  const board = solid.board.triangles.length > 0 ? solid.board : box(area);
  const top = section(() => builder.face(board, half, true));
  const bottom = section(() => builder.face(board, -half, false));
  const sides = section(() => builder.walls(board, -half, half));
  const parts = solid.bodies.map((body): Part => {
    const [low, high] = body.is_bottom
      ? [-half - body.high, -half - body.low]
      : [half + body.low, half + body.high];
    const [r, g, b] = body.color.map((c) => c / 255);
    const corners = section(() => {
      builder.face(body.shape, high, true);
      builder.face(body.shape, low, false);
      builder.walls(body.shape, low, high);
    });
    const model = body.model && { id: body.model.id, frame: body.model.frame.map((v) => [...v] as Vector) };
    // Its heights are from the side of the board that it is on.
    if (model) model.frame[3][2] += body.is_bottom ? -half : half;
    return { object: body.object, color: [r, g, b, body.opacity], ...corners, model };
  });
  const holes = {
    top: openings(solid.holes, thickness, false),
    bottom: openings(solid.holes, thickness, true),
  };
  return { corners: new Float32Array(builder.numbers), holes, top, bottom, sides, parts, thickness };
}

/** How a board is looked at. Without perspective, what is parallel stays so. */
export class Camera {
  /** What is in the middle of the screen. */
  at: Vector = [0, 0, 0];
  /** Device pixels per mil. */
  scale = 1;
  /** Which way on the board is to the right on the screen, up, and towards the viewer. */
  right: Vector = [1, 0, 0];
  up: Vector = [0, 1, 0];
  toward: Vector = [0, 0, 1];
  /** How far away the eye is, in device pixels. With infinity there is no perspective. */
  distance = Infinity;

  /** Looks from above, turned counterclockwise and then tilted back by some degrees. */
  look(turn: number, tilt = 0) {
    this.right = [1, 0, 0];
    this.up = [0, 1, 0];
    this.toward = [0, 0, 1];
    this.rotate(0, 0, turn);
    this.rotate(-tilt, 0, 0);
  }

  /** Turns the board around the screen's own axes, by degrees counterclockwise, around a point. */
  rotate(x: number, y: number, z: number, around: Vector = this.at) {
    const before = this.toScreen(around);
    const turn = (a: "right" | "up" | "toward", b: "right" | "up" | "toward", degrees: number) => {
      const [sin, cos] = [Math.sin((degrees * Math.PI) / 180), Math.cos((degrees * Math.PI) / 180)];
      const [from, to] = [this[a], this[b]];
      this[a] = [0, 1, 2].map((i) => from[i] * cos - to[i] * sin) as Vector;
      this[b] = [0, 1, 2].map((i) => from[i] * sin + to[i] * cos) as Vector;
    };
    turn("up", "toward", x);
    turn("toward", "right", y);
    turn("right", "up", z);
    this.straighten();
    this.putBack(around, before);
  }

  /** Moves what is seen until a point is at a place on the screen. */
  private putBack(point: Vector, [x, y]: Point) {
    const now = this.toScreen(point);
    const nearer = this.nearer(point);
    this.pan((now[0] - x) / nearer, (now[1] - y) / nearer);
  }

  /** How much larger something is than in the middle of the screen, because it is nearer to the eye. */
  private nearer(point: Vector): number {
    if (this.distance === Infinity) return 1;
    const depth = dot(this.toward, minus(point, this.at)) * this.scale;
    return this.distance / Math.max(this.distance - depth, this.distance * 0.01);
  }

  /** Takes out what rounding does after many small turns. */
  private straighten() {
    const unit = (v: Vector): Vector => {
      const length = Math.hypot(...v);
      return [v[0] / length, v[1] / length, v[2] / length];
    };
    this.toward = unit(this.toward);
    this.right = unit(cross(this.up, this.toward));
    this.up = cross(this.toward, this.right);
  }

  /** Whether the bottom side of the board is the one that is seen. */
  get isBelow(): boolean {
    if (this.distance === Infinity) return this.toward[2] < 0;
    // The eye may be above the board, although it looks up.
    return this.at[2] + (this.toward[2] * this.distance) / this.scale < 0;
  }

  /** Where a point is on the screen, in device pixels from its middle to the right and up. */
  toScreen(point: Vector): Point {
    const away = minus(point, this.at);
    const by = this.scale * this.nearer(point);
    return [dot(this.right, away) * by, dot(this.up, away) * by];
  }

  /** The point in the plane through the middle of the screen that is at a place on the screen. */
  private inPlane([x, y]: Point): Vector {
    const [a, b] = [x / this.scale, y / this.scale];
    return [0, 1, 2].map((i) => this.at[i] + this.right[i] * a + this.up[i] * b) as Vector;
  }

  /** From a point in that plane towards the eye. */
  private toEye(point: Vector): Vector {
    if (this.distance === Infinity) return this.toward;
    const away = this.distance / this.scale;
    const way = [0, 1, 2].map((i) => this.at[i] + this.toward[i] * away - point[i]);
    const length = Math.hypot(...way);
    return way.map((v) => v / length) as Vector;
  }

  /** The point at a height that is seen at a place on the screen. */
  toBoard(screen: Point, height: number): Vector {
    const from = this.inPlane(screen);
    // From the side, the board is a line, and any point behind another is as good.
    const way = this.toEye(from);
    const along = Math.abs(way[2]) < 0.02 ? 0 : (height - from[2]) / way[2];
    return [0, 1, 2].map((i) => from[i] + way[i] * along) as Vector;
  }

  /** Moves what is seen, by device pixels on the screen, to the left and down. */
  pan(x: number, y: number) {
    this.at = this.inPlane([x, y]);
  }

  /** Changes the scale while a point stays where it is on the screen. */
  zoom(scale: number, around: Vector = this.at) {
    const before = this.toScreen(around);
    this.scale = scale;
    this.putBack(around, before);
  }

  /** The scale at which an area of a board fits into a window, and goes to the middle of it. */
  fit([left, bottom, right, top]: Rect, thickness: number, width: number, height: number): number {
    this.at = [(left + right) / 2, (bottom + top) / 2, 0];
    const size: Vector = [Math.max(right - left, 1), Math.max(top - bottom, 1), thickness];
    const extent = (axis: Vector) => axis.reduce((sum, a, i) => sum + Math.abs(a) * size[i], 0);
    const scale = Math.min(width / extent(this.right), height / extent(this.up));
    if (this.distance === Infinity) return scale;
    // Corners that are nearer look larger, by how much depends on the scale.
    const before = this.scale;
    this.scale = scale;
    for (let i = 0; i < 6; i++) {
      const corners = [left, right].flatMap((x) =>
        [bottom, top].flatMap((y) => [-1, 1].map((z) => this.toScreen([x, y, (z * thickness) / 2]))),
      );
      const over = corners.map(([x, y]) => Math.max((2 * Math.abs(x)) / width, (2 * Math.abs(y)) / height));
      this.scale /= Math.max(...over);
    }
    const found = this.scale;
    this.scale = before;
    return found;
  }

  /** From points to what WebGL draws, for a window and with everything within `reach` of its middle. */
  matrix(width: number, height: number, reach: number): Float32Array {
    // Everything is divided by the last row, which is smaller for what is nearer to the eye.
    const nearer = this.distance === Infinity ? 0 : this.scale / this.distance;
    // Nothing is drawn that is as near as the eye.
    const front = nearer === 0 ? reach : Math.min(reach, 0.95 / nearer);
    const depth = (-2 + (front - reach) * nearer) / (front + reach);
    const rows = [
      [this.right, (2 * this.scale) / width, 0],
      [this.up, (2 * this.scale) / height, 0],
      [this.toward, depth, 1 + reach * nearer + depth * reach],
      [this.toward, -nearer, 1],
    ] as const;
    const columns = [0, 1, 2].flatMap((i) => rows.map(([axis, by]) => axis[i] * by));
    const moved = rows.map(([axis, by, start]) => start - dot(axis, this.at) * by);
    return new Float32Array([...columns, ...moved]);
  }

  /**
   * The part that is seen at a place on the screen, unless the board is in front of it. The board has to
   * be there: what is seen through a cutout is in front of nothing.
   */
  partAt({ corners, parts, top, bottom }: Mesh, screen: Point, models?: Models): Part | null {
    const eye = this.inPlane(screen);
    const way = this.toEye(eye);
    const nearest = (
      part: Pick<Part, "first" | "count">,
      corners: Float32Array,
      from = eye,
      toward = way,
    ): number => {
      let best = -Infinity;
      for (let i = part.first; i < part.first + part.count; i += 3) {
        const [a, b, c] = [i, i + 1, i + 2].map((corner): Vector => {
          const n = corner * CORNER;
          return [corners[n], corners[n + 1], corners[n + 2]];
        });
        const [ab, ac] = [minus(b, a), minus(c, a)];
        const across = cross(toward, ac);
        const size = dot(ab, across);
        if (Math.abs(size) < 1e-6) continue;
        const start = minus(from, a);
        const u = dot(start, across) / size;
        const around = cross(start, ab);
        const v = dot(toward, around) / size;
        if (u < 0 || v < 0 || u + v > 1) continue;
        best = Math.max(best, dot(ac, around) / size);
      }
      return best;
    };
    const board = nearest(this.isBelow ? bottom : top, corners);
    let found: Part | null = null;
    let front = board;
    for (const part of parts) {
      let at = nearest(part, corners);
      if (at <= front) continue;
      const model = part.model && models?.get(part.model.id);
      if (model && part.model) {
        // Its block is around it. What counts is the part itself, looked at from where it is.
        const [x, y, z, middle] = part.model.frame;
        const away = minus(eye, middle);
        const own = (v: Vector): Vector => [dot(v, x), dot(v, y), dot(v, z)];
        const all = { first: 0, count: model.corners.length / CORNER };
        at = nearest(all, model.corners, own(away), own(way));
      }
      if (at > front) [found, front] = [part, at];
    }
    return found;
  }
}
