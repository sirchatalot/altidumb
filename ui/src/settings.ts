// What the user set in Preferences. It belongs to the program, not to a document.

import type { Conflicts, SheetDisplay } from "./api";
import type { Panning, PanStyle } from "./autopan.ts";
import { FINISHES, MASK_COLORS, type Finish, type MaskColor } from "./looks.ts";
import { DEFAULT_ORDER, isOrder, type LayerOrder } from "./layerorder.ts";
import { Signal } from "./signal.ts";
import { isDefaults, NO_DEFAULTS, type Defaults } from "./defaults.ts";
import { setMetricDigits, type Units } from "./units.ts";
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
  /** Whether the Active Bar is at the top of the design space. */
  activeBar: boolean;
  /** Whether the Projects panel shows what Git says about files. */
  vcsStatus: boolean;
  /** What the user lets repositories start, with the folder of each. */
  allowedPrograms: readonly string[];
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
  /** On schematics and in symbols: whether what is seen moves on when the pointer is at the edge, and how. */
  sheetAutoPan: boolean;
  sheetPanStyle: PanStyle;
  /** How quickly the steps follow each other, from 1 to 10. */
  sheetPanSpeed: number;
  /** How far a step goes, in mils, and while Shift is held. */
  sheetPanStep: number;
  sheetPanShiftStep: number;
  /** The same on boards and in footprints. The speed is in pixels per second. */
  boardAutoPan: boolean;
  boardPanStyle: PanStyle;
  boardPanSpeed: number;
  boardPanStep: number;
  boardPanShiftStep: number;
  /** On boards and in footprints. */
  cursor: Cursor;
  /** The color of that cross, as `#rrggbb`. */
  cursorColor: string;
  /** How many digits lengths in millimeters have after the point, from 1 to 6. */
  metricDigits: number;
  /** What new objects start with, and whether that only changes in Preferences. */
  sheetDefaults: Defaults;
  sheetPermanent: boolean;
  boardDefaults: Defaults;
  boardPermanent: boolean;
  /** On schematics and in symbol libraries. */
  sheetCursor: SheetCursor;
  /** Whether dragging objects on a schematic keeps attached wires connected. */
  alwaysDrag: boolean;
  /** Whether pasting schematic components resets their designators to unassigned (e.g. R1 -> R?). */
  resetDesignatorsOnPaste: boolean;
  /** Whether unconnected schematic wires draw cross-over hops where they cross. */
  displayCrossOvers: boolean;
  /** Whether wires that connect nothing new are left out. */
  optimizeWires: boolean;
  /** Whether the shapes of pins, sheet entries and ports show their direction. */
  pinDirection: boolean;
  sheetEntryDirection: boolean;
  portDirection: boolean;
  /** Whether ports that aren't connected point to the right. */
  unconnectedLeftToRight: boolean;
  /** Whether sheet entries and ports have the color of their harness. */
  useHarnessColor: boolean;
  showPinDesignators: boolean;
  /** How far designators and names of pins are from the end of the symbol, along and across the pin, in mils. */
  designatorMarginX: number;
  designatorMarginY: number;
  nameMarginX: number;
  nameMarginY: number;
  /** What is copied from sheets with the rest. */
  copyNoErc: boolean;
  copyParameterSets: boolean;
  copyNotes: boolean;
  /** How far designators, net labels and the like count on during placement. Less than 0 counts back. */
  autoIncrement: number;
  /** The same for the names of pins. */
  secondaryIncrement: number;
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
  activeBar: true,
  vcsStatus: true,
  allowedPrograms: [],
  clickClears: true,
  conflicts: "walkAround",
  removeLoops: true,
  pickUpWidth: true,
  snapToCenter: true,
  smartComponentSnap: true,
  repour: false,
  protectLocked: false,
  sheetAutoPan: true,
  sheetPanStyle: "jump",
  sheetPanSpeed: 7,
  sheetPanStep: 300,
  sheetPanShiftStep: 1000,
  boardAutoPan: true,
  boardPanStyle: "adaptive",
  boardPanSpeed: 1200,
  boardPanStep: 50,
  boardPanShiftStep: 200,
  cursor: "small90",
  cursorColor: "#00e664",
  metricDigits: 4,
  sheetDefaults: NO_DEFAULTS,
  sheetPermanent: false,
  boardDefaults: NO_DEFAULTS,
  boardPermanent: false,
  sheetCursor: "small90",
  alwaysDrag: true,
  resetDesignatorsOnPaste: true,
  displayCrossOvers: false,
  optimizeWires: true,
  pinDirection: true,
  sheetEntryDirection: true,
  portDirection: true,
  unconnectedLeftToRight: true,
  useHarnessColor: true,
  showPinDesignators: true,
  designatorMarginX: 80,
  designatorMarginY: 0,
  nameMarginX: 50,
  nameMarginY: 0,
  copyNoErc: true,
  copyParameterSets: true,
  copyNotes: true,
  autoIncrement: 1,
  secondaryIncrement: 1,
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

export const SHEET_PAN_STYLES: [PanStyle, string][] = [
  ["jump", t("Auto Pan Fixed Jump")],
  ["recenter", t("Auto Pan ReCenter")],
];

export const BOARD_PAN_STYLES: [PanStyle, string][] = [
  ["recenter", t("Re-Center")],
  ["jump", t("Fixed Size Jump")],
  ["adaptive", t("Adaptive")],
];

/** How Auto Pan works in an editor, or null if it is off. */
export function panning(from: Settings, editor: "sch" | "pcb"): Panning | null {
  if (editor === "sch") {
    if (!from.sheetAutoPan) return null;
    const pause = 840 / from.sheetPanSpeed;
    return { style: from.sheetPanStyle, speed: 0, pause, step: from.sheetPanStep, shiftStep: from.sheetPanShiftStep };
  }
  if (!from.boardAutoPan) return null;
  const { boardPanStyle: style, boardPanSpeed: speed, boardPanStep: step, boardPanShiftStep: shiftStep } = from;
  return { style, speed, pause: 120, step, shiftStep };
}

/** Steps that count up or down. */
export const isIncrement = (value: unknown): value is number =>
  Number.isInteger(value) && value !== 0 && Math.abs(value as number) <= 100;

/** How many digits a length can have after the point. */
export const isDigits = (value: unknown): value is number =>
  Number.isInteger(value) && (value as number) >= 1 && (value as number) <= 6;

const isIncrementKey = (key: string) => key === "autoIncrement" || key === "secondaryIncrement";

/** Lengths that can be 0. */
export const isMargin = (key: string) => /Margin[XY]$/.test(key);

/** The kinds of objects that aren't copied from sheets. */
export const notCopied = (from: Settings): string[] => [
  ...(from.copyNoErc ? [] : ["No ERC"]),
  ...(from.copyParameterSets ? [] : ["Parameter Set"]),
  ...(from.copyNotes ? [] : ["Note"]),
];

/** What the engine needs to draw sheets and symbols. */
export const sheetDisplay = (from: Settings): SheetDisplay => ({
  crossOvers: from.displayCrossOvers,
  pinDirection: from.pinDirection,
  sheetEntryDirection: from.sheetEntryDirection,
  portDirection: from.portDirection,
  unconnectedLeftToRight: from.unconnectedLeftToRight,
  harnessColor: from.useHarnessColor,
  pinDesignators: from.showPinDesignators,
  designatorMargin: [from.designatorMarginX, from.designatorMarginY],
  nameMargin: [from.nameMarginX, from.nameMarginY],
});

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
    const isSize =
      typeof value !== "number" ||
      (Number.isFinite(value) && (value > 0 || isIncrementKey(key) || (isMargin(key) && value === 0)));
    const isKnown =
      (key !== "language" || value === "" || isLanguage(value)) &&
      (key !== "cursor" || CURSORS.some(([cursor]) => cursor === value)) &&
      (key !== "sheetCursor" || SHEET_CURSORS.some(([cursor]) => cursor === value)) &&
      (key !== "sheetPanStyle" || SHEET_PAN_STYLES.some(([style]) => style === value)) &&
      (key !== "boardPanStyle" || BOARD_PAN_STYLES.some(([style]) => style === value)) &&
      (key !== "sheetPanSpeed" || (Number.isInteger(value) && (value as number) <= 10)) &&
      (key !== "boardPanSpeed" || (value as number) <= 10_000) &&
      (key !== "compDrag" || COMP_DRAGS.some(([drag]) => drag === value)) &&
      (key !== "sheetGridStyle" || SHEET_GRID_STYLES.some(([style]) => style === value)) &&
      ((key !== "sheetGridColor" && key !== "cursorColor") ||
        (typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value))) &&
      (key !== "allowedPrograms" || (Array.isArray(value) && value.every((v) => typeof v === "string"))) &&
      (key !== "metricDigits" || isDigits(value)) &&
      ((key !== "sheetDefaults" && key !== "boardDefaults") || isDefaults(value)) &&
      (!isIncrementKey(key) || isIncrement(value)) &&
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

setMetricDigits(settings.value.metricDigits);

export function set(changed: Partial<Settings>) {
  settings.value = { ...settings.value, ...changed };
  setMetricDigits(settings.value.metricDigits);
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
