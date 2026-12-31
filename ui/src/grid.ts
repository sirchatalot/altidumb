// Cartesian grid configuration and color helpers for boards and footprints.

export type GridStyle = "dots" | "lines" | "none";
export type GridMultiplier = 2 | 5 | 10;

export interface BoardGrid {
  /** Horizontal snap/grid step in mils. */
  stepX: number;
  /** Vertical snap/grid step in mils. */
  stepY: number;
  /** Whether Step Y tracks Step X automatically. */
  linked: boolean;
  /** Fine grid display style. */
  fine: GridStyle;
  /** Coarse grid display style. */
  coarse: GridStyle;
  /** Coarse grid interval as a multiple of the fine grid step. */
  multiplier: GridMultiplier;
  /** Fine grid color as `#rrggbb`. */
  fineColor: string;
  /** Coarse grid color as `#rrggbb`. */
  coarseColor: string;
}

export const DEFAULT_FINE_COLOR = "#6f7486";
export const DEFAULT_COARSE_COLOR = "#8c92a6";

export const GRID_PRESETS_MIL = [1, 2.5, 5, 10, 25, 50, 100] as const;
export const GRID_PRESETS_MM = [0.025, 0.05, 0.1, 0.25, 0.5, 1, 2.5] as const;

export function defaultBoardGrid(step: number): BoardGrid {
  return {
    stepX: step,
    stepY: step,
    linked: true,
    fine: "dots",
    coarse: "lines",
    multiplier: 10,
    fineColor: DEFAULT_FINE_COLOR,
    coarseColor: DEFAULT_COARSE_COLOR,
  };
}

/** Lightens (`delta > 0`) or darkens (`delta < 0`) a `#rrggbb` color by a fixed RGB step. */
export function adjustHex(hex: string, delta: number): string {
  const clean = /^#?[0-9a-f]{6}$/i.test(hex) ? hex.replace("#", "") : "888888";
  const channel = (at: number) =>
    Math.max(0, Math.min(255, parseInt(clean.slice(at, at + 2), 16) + delta))
      .toString(16)
      .padStart(2, "0");
  return `#${channel(0)}${channel(2)}${channel(4)}`;
}

/** Converts `#rrggbb` plus alpha (0..1) into normalized WebGL RGBA. */
export function hexToRgba(hex: string, alpha: number): [number, number, number, number] {
  const clean = /^#?[0-9a-f]{6}$/i.test(hex) ? hex.replace("#", "") : "8c92a6";
  return [
    parseInt(clean.slice(0, 2), 16) / 255,
    parseInt(clean.slice(2, 4), 16) / 255,
    parseInt(clean.slice(4, 6), 16) / 255,
    alpha,
  ];
}
