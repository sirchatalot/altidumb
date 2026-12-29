import type { BoardArray, Motion, Point } from "./api";

/** The corners of a whole array of boards, which turns around the first. */
export function arrayCorners({ at, size, count, spacing, rotation }: BoardArray): Point[] {
  const [width, height] = [0, 1].map((i) => (count[i] - 1) * spacing[i] + size[i]);
  const angle = (rotation * Math.PI) / 180;
  const [sin, cos] = [Math.sin(angle), Math.cos(angle)];
  const corners: Point[] = [
    [0, 0],
    [width, 0],
    [width, height],
    [0, height],
  ];
  return corners.map(([x, y]) => [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]);
}

/** Where the copies of a Paste Array go. */
export type ArrayLayout =
  | { type: "linear"; count: number; spacing: Point }
  | { type: "circular"; count: number; degrees: number; rotate: boolean };

/** How each copy moves from where the original was held. The first one goes to the start. */
export function motionsOf(layout: ArrayLayout, held: Point, start: Point, center: Point | null): Motion[][] {
  const copies = Array.from({ length: layout.count }, (_, i) => i);
  if (layout.type === "linear") {
    const [x, y] = layout.spacing;
    return copies.map((i) => [{ type: "move", by: [start[0] - held[0] + i * x, start[1] - held[1] + i * y] }]);
  }
  const around = center ?? start;
  return copies.map((i) => {
    const degrees = i * layout.degrees;
    const [sin, cos] = [Math.sin((degrees * Math.PI) / 180), Math.cos((degrees * Math.PI) / 180)];
    const [x, y] = [start[0] - around[0], start[1] - around[1]];
    const to: Point = [around[0] + x * cos - y * sin, around[1] + x * sin + y * cos];
    const turn: Motion[] = layout.rotate && i > 0 ? [{ type: "rotate", degrees, around: held }] : [];
    return [...turn, { type: "move", by: [to[0] - held[0], to[1] - held[1]] }];
  });
}
