// What the user set in Preferences. It belongs to the program, not to a document.

import type { Conflicts } from "./api";
import { Signal } from "./signal.ts";
import type { Units } from "./units";

export interface Settings {
  /** Whether boards are checked after each change. */
  onlineCheck: boolean;
  /** Whether dragging to the left selects what the area touches, and not only what is inside. */
  leftRightSelection: boolean;
  /** Whether a click on nothing deselects everything. */
  clickClears: boolean;
  /** How routes get past what is in their way. Shift+R changes it, too. */
  conflicts: Conflicts;
  /** Whether a new route takes the old one away. */
  removeLoops: boolean;
  /** Whether a route goes on with the width of the track that it starts from. */
  pickUpWidth: boolean;
  /** Whether what is moved is held where it is known to be, so that it lands on the grid. */
  snapToCenter: boolean;
  /** How far Space turns things on boards and in footprints, in degrees. */
  rotationStep: number;
  /** The snap grids of documents that are opened, in mils. */
  sheetSnap: number;
  boardSnap: number;
  /** The units of documents that are opened, or their own. */
  units: Units | "document";
}

export const DEFAULTS: Readonly<Settings> = {
  onlineCheck: true,
  leftRightSelection: true,
  clickClears: true,
  conflicts: "walkAround",
  removeLoops: true,
  pickUpWidth: true,
  snapToCenter: true,
  rotationStep: 90,
  sheetSnap: 100,
  boardSnap: 5,
  units: "document",
};

const REMEMBERED = "preferences";

/** Reads settings that were kept. What is missing or makes no sense has its default. */
export function read(text: string | null): Settings {
  let kept: unknown;
  try {
    kept = JSON.parse(text ?? "{}");
  } catch {
    kept = {};
  }
  const found: Record<string, unknown> = { ...DEFAULTS };
  for (const [key, value] of Object.entries(kept ?? {})) {
    const usual = found[key];
    const isSize = typeof value !== "number" || (Number.isFinite(value) && value > 0);
    if (typeof value === typeof usual && isSize) found[key] = value;
  }
  return found as unknown as Settings;
}

/** Only what differs from the defaults is kept, so that better defaults reach everybody. */
export function write(settings: Settings): string {
  const isOwn = ([key, value]: [string, unknown]) => value !== DEFAULTS[key as keyof Settings];
  return JSON.stringify(Object.fromEntries(Object.entries(settings).filter(isOwn)));
}

const storage = typeof localStorage === "undefined" ? null : localStorage;

export const settings = new Signal<Settings>(read(storage?.getItem(REMEMBERED) ?? null));

export function set(changed: Partial<Settings>) {
  settings.value = { ...settings.value, ...changed };
  storage?.setItem(REMEMBERED, write(settings.value));
}
