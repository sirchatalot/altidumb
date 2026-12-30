// What the Layer Stack Manager does with the layers of a board, from the top down.

import type { StackLayer } from "./api.ts";
import { t } from "./language.ts";

type Added = "signal" | "plane";

const isCopper = (layer: StackLayer) => layer.kind === "signal" || layer.kind === "plane";
const isDielectric = (layer: StackLayer) => ["dielectric", "core", "prepreg"].includes(layer.kind);

/** Where the top and bottom layers are. */
function ends(stack: StackLayer[]): [number, number] {
  return [stack.findIndex(isCopper), stack.findLastIndex(isCopper)];
}

/** The place of the layer that is as far from the bottom as this one is from the top. */
function mirrored(stack: StackLayer[], at: number): number {
  const [top, bottom] = ends(stack);
  return top + bottom - at;
}

/** Whether the lower half of a stack is like the upper one. Names don't count. */
export function isSymmetric(stack: StackLayer[]): boolean {
  const [top, bottom] = ends(stack);
  const like = (a: StackLayer, b: StackLayer) =>
    isCopper(a) === isCopper(b) &&
    (isCopper(a) || a.kind === b.kind) &&
    a.thickness === b.thickness &&
    a.material === b.material &&
    a.constant === b.constant;
  return stack.every((l, i) => i < top || i > bottom || like(l, stack[top + bottom - i]));
}

/** A name with the lowest number that isn't taken. */
function numbered(stack: StackLayer[], name: string): string {
  const taken = new Set(stack.map((l) => l.name.toLowerCase()));
  let n = 1;
  while (taken.has(`${name} ${n}`.toLowerCase())) n++;
  return `${name} ${n}`;
}

function insert(stack: StackLayer[], at: number, kind: Added, above: boolean): StackLayer[] {
  const [top, bottom] = ends(stack);
  const copper: StackLayer = {
    id: null,
    kind,
    name: numbered(stack, kind === "plane" ? "Plane" : "Layer"),
    thickness: stack[top].thickness,
    material: null,
    constant: null,
    loss: null,
    net: null,
    // What Altium starts with isn't documented.
    pullback: kind === "plane" ? 20 : null,
  };
  // The same as the presets of Altium have.
  const dielectric: StackLayer = {
    id: null,
    kind: "prepreg",
    name: numbered(stack, "Dielectric"),
    thickness: 2.8,
    material: "PP-006",
    constant: 4.1,
    loss: 0.02,
    net: null,
    pullback: null,
  };
  // Nothing goes outside of the top and bottom layers.
  const place = Math.min(Math.max(at, top), bottom);
  const over = place === bottom || (above && place !== top);
  // Next to copper the dielectric comes first, seen from there, and next to a dielectric last.
  const copperFirst = isCopper(stack[place]) === over;
  const added = copperFirst ? [copper, dielectric] : [dielectric, copper];
  return stack.toSpliced(over ? place : place + 1, 0, ...added);
}

/**
 * Adds a copper layer next to another layer, and a dielectric with it. In a symmetric stack, the same
 * comes on the other side. Gives the new stack and where the new layer is.
 */
export function addLayer(
  stack: StackLayer[],
  at: number,
  kind: Added,
  above: boolean,
  symmetric: boolean,
): [StackLayer[], number] {
  const find = (all: StackLayer[]) => all.findIndex((l) => isCopper(l) && !stack.includes(l));
  if (!symmetric) {
    const all = insert(stack, at, kind, above);
    return [all, find(all)];
  }
  const [top, bottom] = ends(stack);
  const place = Math.min(Math.max(at, top), bottom);
  // First the one that is lower, so that the other place stays the same.
  const other = mirrored(stack, place);
  const isUpper = place < other || (place === other && above);
  const [upper, lower] = [Math.min(place, other), Math.max(place, other)];
  const upperAbove = isUpper ? above : !above;
  const both = insert(insert(stack, lower, kind, !upperAbove), upper, kind, upperAbove);
  // The upper ones get the lower numbers.
  const names = (sort: (l: StackLayer) => boolean) =>
    both.filter((l) => sort(l) && !stack.includes(l)).map((l) => l.name).reverse();
  const [coppers, dielectrics] = [names(isCopper), names(isDielectric)];
  const all = both.map((l) =>
    stack.includes(l) ? l : { ...l, name: (isCopper(l) ? coppers : dielectrics).shift()! },
  );
  const news = all.flatMap((l, i) => (isCopper(l) && !stack.includes(l) ? [i] : []));
  return [all, isUpper ? news[0] : news.at(-1)!];
}

/** Why a layer can't be removed, or null. */
export function keeps(stack: StackLayer[], at: number): string | null {
  const layer = stack[at];
  const [top, bottom] = ends(stack);
  if (at === top || at === bottom) return t("The top and bottom layers can't be removed");
  if (isCopper(layer)) return null;
  if (!isDielectric(layer)) return t("Overlays and masks can't be removed");
  const alone = [stack[at - 1], stack[at + 1]].every(isCopper);
  return alone ? t("Copper layers need a dielectric between them") : null;
}

function removeOne(stack: StackLayer[], at: number): StackLayer[] {
  if (keeps(stack, at)) return stack;
  if (!isCopper(stack[at])) return stack.toSpliced(at, 1);
  // The dielectric on the outside goes with it, so that the core stays.
  const [top, bottom] = ends(stack);
  let [first, last] = [at, at];
  if (at - top <= bottom - at) while (isDielectric(stack[first - 1])) first--;
  else while (isDielectric(stack[last + 1])) last++;
  return stack.toSpliced(first, last - first + 1);
}

/** Removes a layer, and the one on the other side of a symmetric stack. */
export function removeLayer(stack: StackLayer[], at: number, symmetric: boolean): StackLayer[] {
  const other = mirrored(stack, at);
  if (!symmetric || other === at || keeps(stack, at)) return removeOne(stack, at);
  return removeOne(removeOne(stack, Math.max(at, other)), Math.min(at, other));
}

/** Swaps a layer with the next one of its sort, up (-1) or down. Gives the new stack and its place. */
export function moveLayer(stack: StackLayer[], at: number, by: 1 | -1): [StackLayer[], number] {
  const [top, bottom] = ends(stack);
  const like = isCopper(stack[at]) ? isCopper : isDielectric;
  let to = at + by;
  while (to > top && to < bottom && !like(stack[to])) to += by;
  if (at <= top || at >= bottom || to <= top || to >= bottom) return [stack, at];
  return [stack.with(at, stack[to]).with(to, stack[at]), to];
}

/** Changes a layer, and what isn't its own on the other side of a symmetric stack. */
export function changeLayer(
  stack: StackLayer[],
  at: number,
  change: Partial<StackLayer>,
  symmetric: boolean,
): StackLayer[] {
  const { name: _, net: __, pullback: ___, ...shared } = change;
  const [top, bottom] = ends(stack);
  // Masks are around the copper, in the same order.
  const other = mirrored(stack, at);
  const isPair = symmetric && other !== at && (at < top || at > bottom ? !!stack[other] : true);
  const both = stack.with(at, { ...stack[at], ...change });
  return isPair ? both.with(other, { ...both[other], ...shared }) : both;
}

/** All of the board, or only its copper or its dielectrics. */
export function totalThickness(stack: StackLayer[], part?: "copper" | "dielectric"): number {
  const counts = part === "copper" ? isCopper : part === "dielectric" ? isDielectric : () => true;
  return stack.filter(counts).reduce((sum, layer) => sum + (layer.thickness ?? 0), 0);
}

/** Copper by its weight on a square foot, with how thick it is in mils. */
export const WEIGHTS: [string, number][] = [
  ["1/3oz", 0.47],
  ["1/2oz", 0.7],
  ["1oz", 1.4],
  ["2oz", 2.8],
  ["3oz", 4.2],
  ["4oz", 5.6],
];

/** The weight that goes with a thickness, or null if it is none of the usual ones. */
export function weightOf(thickness: number): string | null {
  const own = WEIGHTS.find(([, mils]) => Math.abs(mils - thickness) < 0.03 * mils);
  return own?.[0] ?? null;
}

/** Stacks to start from: the copper layers between the top one and the middle, from the top. */
export const PRESETS: [string, Added[]][] = [
  [t("Two Layer"), []],
  [t("Four Layer (2 x Signal, 2 x Plane)"), ["plane"]],
  [t("Four Layer (4 x Signal)"), ["signal"]],
  [t("Six Layer (4 x Signal, 2 x Plane)"), ["plane", "signal"]],
  [t("Six Layer (6 x Signal)"), ["signal", "signal"]],
  [t("Eight Layer (4 x Signal, 4 x Plane)"), ["plane", "signal", "plane"]],
  [t("Ten Layer (6 x Signal, 4 x Plane)"), ["plane", "signal", "signal", "plane"]],
];

/** Makes a stack like a preset. The outer layers, the masks and the innermost dielectric stay. */
export function preset(stack: StackLayer[], half: Added[]): StackLayer[] {
  const [top, bottom] = ends(stack);
  const inner = stack.slice(top + 1, bottom);
  const core = inner[Math.floor(inner.length / 2)];
  const kept = isDielectric(core) ? core : inner.find(isDielectric)!;
  let all = [...stack.slice(0, top + 1), kept, ...stack.slice(bottom)];
  let at = top;
  for (const kind of half) [all, at] = addLayer(all, at, kind, false, true);
  return all;
}
