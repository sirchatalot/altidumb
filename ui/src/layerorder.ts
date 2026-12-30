// In which order the layers of a board are drawn, as in Altium's Layer Drawing Order. The default is the
// list that Altium 21 has.

import { t } from "./language.ts";

/** Kinds of layers, or single ones, from the front to the back. */
export const LAYER_KINDS = {
  multi: t("Multi Layer"),
  topOverlay: t("Top Overlay"),
  bottomOverlay: t("Bottom Overlay"),
  connect: t("Connect Layer"),
  current: t("Current Layer"),
  signal: t("Signal Layers"),
  topPaste: t("Top Paste"),
  bottomPaste: t("Bottom Paste"),
  topSolder: t("Top Solder Mask"),
  bottomSolder: t("Bottom Solder Mask"),
  planes: t("Internal Plane Layers"),
  drillGuide: t("Drill Guide"),
  keepOut: t("Keep Out Layer"),
  mechanical: t("Mechanical Layers"),
  drillDrawing: t("Drill Drawing"),
};

export type LayerKind = keyof typeof LAYER_KINDS;

/** Kinds with commas between them, from the front to the back. That way it can be kept with the settings. */
export type LayerOrder = string;

export const DEFAULT_ORDER: LayerOrder = Object.keys(LAYER_KINDS).join();

const BOARD = 0;
const BOTTOM = 32;
/** Numbers of pads, and names of nets. */
const LABELS = 83;
const BOTTOM_LABELS = 84;

const SINGLE: Record<number, LayerKind> = {
  33: "topOverlay",
  34: "bottomOverlay",
  35: "topPaste",
  36: "bottomPaste",
  37: "topSolder",
  38: "bottomSolder",
  55: "drillGuide",
  56: "keepOut",
  73: "drillDrawing",
  // Holes go with what they are in.
  74: "multi",
  81: "multi",
  82: "multi",
  85: "connect",
};

const OTHER_SIDE: Partial<Record<LayerKind, LayerKind>> = {
  topOverlay: "bottomOverlay",
  bottomOverlay: "topOverlay",
  topPaste: "bottomPaste",
  bottomPaste: "topPaste",
  topSolder: "bottomSolder",
  bottomSolder: "topSolder",
};

function kindOf(layer: number): LayerKind {
  if (layer >= 1 && layer <= BOTTOM) return "signal";
  if (layer >= 39 && layer <= 54) return "planes";
  return SINGLE[layer] ?? "mechanical";
}

export function isOrder(value: unknown): value is LayerOrder {
  if (typeof value !== "string") return false;
  return value.split(",").sort().join() === Object.keys(LAYER_KINDS).sort().join();
}

/** Moves a kind towards the front (-1) or the back (1). */
export function moved(order: LayerOrder, kind: LayerKind, by: -1 | 1): LayerOrder {
  const kinds = order.split(",");
  const from = kinds.indexOf(kind);
  const to = from + by;
  if (from < 0 || to < 0 || to >= kinds.length) return order;
  [kinds[from], kinds[to]] = [kinds[to], kinds[from]];
  return kinds.join();
}

/**
 * Sorts layers from the back to the front. They come from the bottom of the board to its top. On a board
 * that is flipped, the two sides change places.
 */
export function inOrder(
  layers: readonly number[],
  { order, current, flipped }: { order: LayerOrder; current: number; flipped: boolean },
): number[] {
  const kinds = order.split(",");
  const height = (kind: LayerKind) => kinds.length - kinds.indexOf(kind);
  const heightOf = (layer: number): number => {
    if (layer === BOARD) return 0;
    if (layer === LABELS) return kinds.length + 1;
    // These lie on their pads, which can be under other copper.
    if (layer === BOTTOM_LABELS) return heightOf(BOTTOM);
    const kind = kindOf(layer);
    const own = height((flipped && OTHER_SIDE[kind]) || kind);
    return layer === current ? Math.max(own, height("current")) : own;
  };
  const place = (layer: number, index: number): number => {
    if (layer === BOTTOM_LABELS) {
      const bottom = layers.indexOf(BOTTOM);
      return bottom < 0 ? index : place(BOTTOM, bottom) + 0.5;
    }
    const isStacked = kindOf(layer) === "signal" || kindOf(layer) === "planes";
    return flipped && isStacked ? layers.length - index : index;
  };
  return layers
    .map((layer, index) => ({ layer, height: heightOf(layer), place: place(layer, index) }))
    .sort((a, b) => a.height - b.height || a.place - b.place)
    .map(({ layer }) => layer);
}
