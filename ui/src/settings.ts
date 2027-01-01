// What the user set in Preferences. It belongs to the program, not to a document.

import type { Conflicts } from "./api";
import { FINISHES, MASK_COLORS, type Finish, type MaskColor } from "./looks.ts";
import { DEFAULT_ORDER, isOrder, type LayerOrder } from "./layerorder.ts";
import { Signal } from "./signal.ts";
import type { Units } from "./units";
import { isHeld, isPinchSpeed, type Held } from "./wheel.ts";
import { isLanguage, PREFERENCES, t, type Language } from "./language.ts";

/** The cross at the pointer while a tool is in use on boards: small, across the window, or small and slanted. */
export type Cursor = "small90" | "large90" | "small45";

/** The cross at the pointer while a tool is in use on schematics. */
export type SheetCursor = "small90" | "large90" | "small45" | "tiny45";

/** How dragging a component on a board treats connected tracks. */
export type CompDrag = "none" | "connectedTracks";

/** Visible grid drawing style on schematics. */
export type SheetGridStyle = "lines" | "dots";

/** Single Layer Mode display styles on boards, cycled with Shift+S. */
export type SingleLayer = "off" | "gray" | "mono" | "hide";

const SINGLE_LAYER_ORDER: readonly SingleLayer[] = ["off", "gray", "mono", "hide"];

export interface Settings {
  /** The language of the program, or an empty text for that of the system. Counts from the next start. */
  language: Language | "";
  /** Whether boards are checked after each change. */
  onlineCheck: boolean;
  /** Whether dragging to the left selects what the area touches, and not only what is inside. */
  leftRightSelection: boolean;
  /** Whether routing makes sounds. */
  sounds: boolean;
  /** Whether Nyan Cat occasionally flies across the window. */
  nyanCat: boolean;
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
  /** Whether a moved component snaps to its nearest pad rather than its reference point. */
  smartComponentSnap: boolean;
  /** Whether polygons are poured again after a change near them. */
  repour: boolean;
  /** Whether what is locked stays where it is when it is moved with others, instead of asking. */
  protectLocked: boolean;
  /** On boards and in footprints. */
  cursor: Cursor;
  /** On schematics and in symbol libraries. */
  sheetCursor: SheetCursor;
  /** Whether dragging objects on a schematic keeps attached wires connected. */
  alwaysDrag: boolean;
  /** Whether pasting schematic components resets their designators to unassigned (e.g. R1 -> R?). */
  resetDesignatorsOnPaste: boolean;
  /** Whether unconnected schematic wires draw cross-over hops where they cross. */
  displayCrossOvers: boolean;
  /** Primary step used to auto-increment designators, pins, and net labels during placement. */
  autoIncrement: number;
  /** Whether dragging a component on a board keeps connected tracks attached. */
  compDrag: CompDrag;
  /** How far Space turns things on boards and in footprints, in degrees. */
  rotationStep: number;
  /** Which layers of a board are drawn over which. */
  layerOrder: LayerOrder;
  /** What boards look like in 3D. */
  maskColor: MaskColor;
  finish: Finish;
  /** Whether what is nearer looks larger in 3D. */
  perspective: boolean;
  /** Whether the net under the pointer lights up on boards, and whether only while Shift is held. */
  liveHighlight: boolean;
  liveWithShift: boolean;
  /** How wide its outline is, from 1 to 5 pixels. */
  liveOutline: number;
  /** Which Single Layer Modes Shift+S cycles through on boards (Board Insight Display). */
  singleLayerHide: boolean;
  singleLayerGray: boolean;
  singleLayerMono: boolean;
  /** How dark a board gets around a net that is highlighted, up to 1. */
  dimming: number;
  /** Whether what is selected on a sheet is selected on the board as well, and the other way around. */
  crossSelect: boolean;
  /** Whether nets are shown in their own colors, on sheets and on boards. */
  sheetNetColors: boolean;
  boardNetColors: boolean;
  /** The snap grids of documents that are opened, in mils. */
  sheetSnap: number;
  /** Visible grid spacing on schematics, in mils. */
  sheetVisibleGrid: number;
  /** Visible grid style on schematics (Line Grid or Dot Grid). */
  sheetGridStyle: SheetGridStyle;
  /** Visible grid color on schematics as `#rrggbb`. */
  sheetGridColor: string;
  boardSnap: number;
  /** The units of documents that are opened, or their own. */
  units: Units | "document";
  /** Which keys go with the mouse wheel: see wheel.ts. */
  wheelZoom: Held;
  wheelVertical: Held;
  wheelHorizontal: Held;
  wheelInsight: Held;
  wheelLayer: Held;
  wheelChannel: Held;
  /** Whether two fingers on a trackpad move the page, whatever the wheel does. */
  trackpad: boolean;
  /** Whether the list before ordering is shown before Gerber files are written. */
  checkBeforeOrder: boolean;
  /** Whether a pinch on a trackpad zooms, and how quickly, from 1 to 5. */
  pinch: boolean;
  pinchSpeed: number;
  /** A folder whose libraries can be placed from, besides those of the project. */
  libraryFolder: string;
}

/** With the names that Altium has for them. */
export const CURSORS: [Cursor, string][] = [
  ["small90", t("Small 90")],
  ["large90", t("Large 90")],
  ["small45", t("Small 45")],
];

/** Schematic cursor styles, with Altium's names. */
export const SHEET_CURSORS: [SheetCursor, string][] = [
  ["small90", t("Small Cursor 90")],
  ["large90", t("Large Cursor 90")],
  ["small45", t("Small Cursor 45")],
  ["tiny45", t("Tiny Cursor 45")],
];

/** Component drag modes on boards, with Altium's names. */
export const COMP_DRAGS: [CompDrag, string][] = [
  ["none", t("None")],
  ["connectedTracks", t("Connected Tracks")],
];

/** Schematic grid display styles, with Altium's names. */
export const SHEET_GRID_STYLES: [SheetGridStyle, string][] = [
  ["lines", t("Line Grid")],
  ["dots", t("Dot Grid")],
];

export const DEFAULTS: Readonly<Settings> = {
  language: "",
  onlineCheck: true,
  leftRightSelection: true,
  sounds: false,
  nyanCat: true,
  clickClears: true,
  conflicts: "walkAround",
  removeLoops: true,
  pickUpWidth: true,
  snapToCenter: true,
  smartComponentSnap: true,
  repour: false,
  protectLocked: false,
  cursor: "small90",
  sheetCursor: "small90",
  alwaysDrag: true,
  resetDesignatorsOnPaste: false,
  displayCrossOvers: false,
  autoIncrement: 1,
  compDrag: "none",
  rotationStep: 90,
  layerOrder: DEFAULT_ORDER,
  maskColor: "green",
  finish: "gold",
  perspective: false,
  liveHighlight: true,
  liveWithShift: false,
  liveOutline: 2,
  singleLayerHide: true,
  singleLayerGray: true,
  singleLayerMono: true,
  dimming: 0.8,
  crossSelect: false,
  sheetNetColors: true,
  boardNetColors: true,
  sheetSnap: 100,
  sheetVisibleGrid: 100,
  sheetGridStyle: "lines",
  sheetGridColor: "#8c8c99",
  boardSnap: 5,
  units: "document",
  wheelZoom: "",
  wheelVertical: "ctrl",
  wheelHorizontal: "shift",
  wheelInsight: "ctrl",
  wheelLayer: "ctrl+shift",
  wheelChannel: "ctrl+shift",
  trackpad: true,
  checkBeforeOrder: true,
  pinch: true,
  pinchSpeed: 3,
  libraryFolder: "",
};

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
    const isKnown =
      (key !== "language" || value === "" || isLanguage(value)) &&
      (key !== "cursor" || CURSORS.some(([cursor]) => cursor === value)) &&
      (key !== "sheetCursor" || SHEET_CURSORS.some(([cursor]) => cursor === value)) &&
      (key !== "compDrag" || COMP_DRAGS.some(([drag]) => drag === value)) &&
      (key !== "sheetGridStyle" || SHEET_GRID_STYLES.some(([style]) => style === value)) &&
      (key !== "sheetGridColor" || (typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value))) &&
      (key !== "autoIncrement" || (Number.isInteger(value) && (value as number) >= 1 && (value as number) <= 100)) &&
      (key !== "maskColor" || MASK_COLORS.some(([color]) => color === value)) &&
      (key !== "finish" || FINISHES.some(([finish]) => finish === value)) &&
      (key !== "liveOutline" || [1, 2, 3, 4, 5].includes(value as number)) &&
      (key !== "pinchSpeed" || isPinchSpeed(value)) &&
      (key !== "dimming" || (value as number) <= 1) &&
      (key !== "layerOrder" || isOrder(value)) &&
      (!key.startsWith("wheel") || isHeld(value));
    if (typeof value === typeof usual && isSize && isKnown) found[key] = value;
  }
  return found as unknown as Settings;
}

/** Only what differs from the defaults is kept, so that better defaults reach everybody. */
export function write(settings: Settings): string {
  const isOwn = ([key, value]: [string, unknown]) => value !== DEFAULTS[key as keyof Settings];
  return JSON.stringify(Object.fromEntries(Object.entries(settings).filter(isOwn)));
}

const storage = typeof localStorage === "undefined" ? null : localStorage;

export const settings = new Signal<Settings>(read(storage?.getItem(PREFERENCES) ?? null));

export function set(changed: Partial<Settings>) {
  settings.value = { ...settings.value, ...changed };
  storage?.setItem(PREFERENCES, write(settings.value));
}

type SingleLayerPrefs = Pick<Settings, "singleLayerHide" | "singleLayerGray" | "singleLayerMono">;

/** Whether a Single Layer Mode is enabled in Board Insight Display preferences. */
export function isSingleLayerEnabled(mode: SingleLayer, prefs: SingleLayerPrefs): boolean {
  if (mode === "off") return true;
  if (mode === "gray") return prefs.singleLayerGray;
  if (mode === "mono") return prefs.singleLayerMono;
  return prefs.singleLayerHide;
}

/** Next enabled Single Layer Mode when pressing Shift+S. */
export function nextSingleLayerMode(current: SingleLayer, prefs: SingleLayerPrefs): SingleLayer {
  const start = Math.max(0, SINGLE_LAYER_ORDER.indexOf(current));
  for (let step = 1; step <= SINGLE_LAYER_ORDER.length; step++) {
    const candidate = SINGLE_LAYER_ORDER[(start + step) % SINGLE_LAYER_ORDER.length];
    if (isSingleLayerEnabled(candidate, prefs)) return candidate;
  }
  return "off";
}
