// What new objects start with. Altium's Preferences have a page Defaults for each editor.

import type { ItemKind, Value } from "./api";

/** Fields by kind of object, as in `NewItem`. */
export type Defaults = Readonly<Record<string, readonly (readonly [string, Value])[]>>;

export const NO_DEFAULTS: Defaults = {};

/** What the pages list. Kinds without anything to choose aren't here, such as junctions. */
export const SHEET_KINDS: readonly ItemKind[] = [
  "arc",
  "bezier",
  "blanket",
  "ellipse",
  "harnessConnector",
  "line",
  "netLabel",
  "note",
  "offSheetConnector",
  "pin",
  "polygon",
  "port",
  "powerPort",
  "rectangle",
  "roundRectangle",
  "sheetSymbol",
  "signalHarness",
  "text",
  "textFrame",
  "wire",
];
export const BOARD_KINDS: readonly ItemKind[] = ["arc", "fill", "pad", "pcbText", "region", "track", "via"];

/** Fields that follow from where an object is placed. */
const PLACED = new Set([
  "Location",
  "Corner",
  "Orientation",
  "Rotation",
  "Start",
  "End",
  "Radius",
  "SecondaryRadius",
  "StartAngle",
  "EndAngle",
  "Vertex",
]);

export const isPlaced = (key: string) => PLACED.has(key.replace(/\d+$/, ""));

/** What an object is called, what it is connected to, and its layer are decided when it is placed. */
const ITS_OWN = new Set(["Net", "Designator", "Layer", "Keepout"]);

/** Whether the next objects can start with this. */
export const canBeDefault = (key: string) => !isPlaced(key) && !ITS_OWN.has(key);

/** The defaults with one field changed. */
export function withDefault(all: Defaults, what: string, key: string, value: Value): Defaults {
  const others = (all[what] ?? []).filter(([own]) => own !== key);
  return { ...all, [what]: [...others, [key, value]] };
}

/** The defaults without those of one kind. */
export const withoutDefaults = (all: Defaults, what: string): Defaults =>
  Object.fromEntries(Object.entries(all).filter(([own]) => own !== what));

const TYPES = ["text", "length", "angle", "flag", "choice", "color"];

const isField = (field: unknown) =>
  Array.isArray(field) &&
  field.length === 2 &&
  typeof field[0] === "string" &&
  canBeDefault(field[0]) &&
  TYPES.includes(field[1]?.type) &&
  field[1].value !== undefined &&
  field[1].value !== null;

/** Whether something that was kept can be used. */
export const isDefaults = (kept: unknown): kept is Defaults =>
  typeof kept === "object" &&
  kept !== null &&
  !Array.isArray(kept) &&
  Object.values(kept).every((fields) => Array.isArray(fields) && fields.every(isField));
