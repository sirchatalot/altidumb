// Variants of the open project: which one is current, and what it leaves out on the sheet in front.

import { api, type Rect, type Variant } from "./api";
import { Signal } from "./signal";
import { t } from "./language.ts";
import type { Space } from "./space";

export const variants = new Signal<Variant[]>([]);
/** The name of the current variant, or null for the design without variations. */
export const variant = new Signal<string | null>(null);
/** What Altium calls that. */
export const NO_VARIATIONS = t("[No Variations]");

let path: string | null = null;
const remembered = (project: string) => `variant ${project}`;

// Closing or switching projects can happen while a previous read is still in flight.
let request = 0;

export function clearVariants() {
  request++;
  path = null;
  variants.value = [];
  variant.value = null;
}

/** Reads the variants of a project that was opened or changed. The last one used is current again. */
export async function loadVariants(project: string) {
  const reading = ++request;
  const found = await api.projectVariants(project);
  if (reading !== request) return;
  path = project;
  const last = localStorage.getItem(remembered(project));
  variants.value = found;
  variant.value = found.some((v) => v.name === last) ? last : null;
}

export function chooseVariant(name: string | null) {
  variant.value = name;
  if (path === null) return;
  if (name === null) localStorage.removeItem(remembered(path));
  else localStorage.setItem(remembered(path), name);
}

/** The current variant, if a list is about the project and not about a sheet alone. */
export const variantFor = (what: string | null) => (what !== null && what === path ? variant.value : null);

/**
 * Shows what the current variant leaves out: parts on a sheet get a cross, and those on a board are gone
 * in 3D.
 */
export async function markLeftOut(space: Space) {
  if (space.kind !== "schematic" && space.kind !== "board") return;
  const wanted = variant.value;
  const version = space.version.value;
  const isStill = () => variant.value === wanted && space.version.value === version;
  const objects =
    path !== null && wanted !== null ? await api.notFitted(path, wanted, space.place.path) : [];
  if (space.kind === "board") {
    if (isStill()) space.leaveOut(objects);
    return;
  }
  const found: Rect[][] = [];
  // Only so many boxes come at once.
  for (let i = 0; i < objects.length; i += 50) {
    found.push((await api.describe(space.place, objects.slice(i, i + 50))).boxes);
  }
  if (isStill()) space.crossOut(found.flat());
}
