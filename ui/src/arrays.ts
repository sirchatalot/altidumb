import type { BoardArray, Point } from "./api";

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
