// The commands of src-tauri/src/commands/. Positions are in mils.

import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";
import type { Goals, Package } from "./packages";
import type { SymbolPlan } from "./pins";
import type { Corner } from "./geometry";
import { t } from "./language.ts";
import { type Scene, updateScene } from "./scene.ts";

export type Kind =
  | "schematic"
  | "symbolLibrary"
  | "board"
  | "footprintLibrary"
  | "integratedLibrary"
  | "drawing";

export type Point = [number, number];
/** Left, bottom, right, top. */
export type Rect = [number, number, number, number];

export interface Place {
  path: string;
  page: number;
}

export interface ProjectFile {
  name: string;
  path: string;
  exists: boolean;
  kind: Kind | null;
}

export interface Project {
  path: string;
  documents: ProjectFile[];
  parameters: [string, string][];
}

/** How to report something, in the order that a click goes through. */
export const LEVELS = ["No Report", "Warning", "Error", "Fatal Error"] as const;
export type Level = (typeof LEVELS)[number];

/** Project, Project Options: see crates/engine/src/project_options.rs. */
export interface ProjectSettings {
  scope: number;
  portNames: boolean;
  entryNames: boolean;
  singlePinNets: boolean;
  numberLocalNets: boolean;
  powerFirst: boolean;
  swapByLabels: boolean;
  swapByPins: boolean;
  levels: { number: number; group: string; name: string; level: Level }[];
  matrix: Level[][];
  parameters: [string, string][];
}

export type Fitting = "fitted" | "notFitted" | "alternate";

/** A variant of a project: see crates/engine/src/variants.rs. */
export interface Variant {
  /** The number of its section in the file, or null for a new one. */
  number: number | null;
  name: string;
  /** Parts that aren't fitted, or replaced. */
  variations: { designator: string; id: string; fitting: Fitting; rest: string }[];
  /** Parameters that have other values. */
  parameters: { designator: string; name: string; value: string }[];
}

/** A part of a project, for choosing what variants do with it. */
export interface ProjectPart {
  designator: string;
  id: string;
  comment: string;
  document: string;
  parameters: [string, string][];
}

export interface DocumentInfo {
  path: string;
  kind: Kind;
  warnings: string[];
  /** Fonts of a board that are neither in the file nor on this computer. */
  missing_fonts: string[];
  pages: { name: string; description: string; board: boolean }[];
  /** Null if the document can only be viewed. */
  state: EditState | null;
}

/** How sheets and symbols are drawn. Margins are along and across a pin, in mils. */
export interface SheetDisplay {
  crossOvers: boolean;
  pinDirection: boolean;
  sheetEntryDirection: boolean;
  portDirection: boolean;
  unconnectedLeftToRight: boolean;
  harnessColor: boolean;
  pinDesignators: boolean;
  designatorMargin: [number, number];
  nameMargin: [number, number];
}

export interface EditState {
  modified: boolean;
  /** Whether it has never been saved, so that saving has to ask where. */
  is_new: boolean;
  /** What undo and redo would change. */
  undo: string | null;
  redo: string | null;
  /** Whether symbols show their designator and comment. */
  /** What is drawn of symbols in a library beyond the usual. */
  shown: Shown;
}

export interface LayerInfo {
  id: number;
  name: string;
  group: "signal" | "plane" | "componentPair" | "mechanical" | "labels" | "other";
  color: [number, number, number];
  shown: boolean;
  used: boolean;
}

/** What tracks and arcs along the shape of a board are like. */
export interface OutlineTracks {
  layer: number;
  width: number;
  /** Whether to go around the cutouts as well. */
  cutouts: boolean;
  /** Whether they are beside the edge and touch it. */
  outside: boolean;
  /** Whether tracks and arcs go that are on the layer, and belong to nothing. */
  replace: boolean;
}

/** A line along which a flexible board is bent. */
export interface BendingLine {
  name: string;
  /** In degrees. The sign says to which side. */
  angle: number;
  radius: number;
  /** Altium calls it the fold index. */
  order: number;
  from: Point;
  to: Point;
  /** How wide the strip is that bends. */
  width: number;
}

/** A part of a board with a layer stack of its own. Most boards have only one. */
export interface BoardRegion {
  name: string;
  stack: string | null;
  is_flexible: boolean;
  outline: Point[];
  bends: BendingLine[];
}

export interface PageInfo {
  origin: Point;
  datum: Point;
  area: Rect;
  metric: boolean;
  layers: LayerInfo[];
  components: { object: number; name: string }[];
  /** On boards, nets can have a color other than the usual one, and their copper may be shown in it. */
  nets: { name: string; nodes: number; color: Rgb | null; shown: boolean }[];
  /** Designators of the pins or pads, in a library. */
  pins: string[];
  /** The pads of a footprint, and how many objects there are. */
  pads: { object: number; name: string }[];
  objects: number;
  /** The component's name, in a library. */
  component: string;
  /** What the Properties panel shows when nothing is selected. */
  sections: Section[];
}

/** How to change the border of a board. Handles are its corners, and then the middles of its sides. */
export type BorderChange =
  | { type: "reshape" | "split"; handle: number; to: Point }
  | { type: "remove"; handle: number }
  /** Moves a corner and cuts it off, by an arc with a radius of `size` or by a side that begins so far from it. */
  | { type: "cut"; handle: number; to: Point; size: number; round: boolean }
  /** Makes a side an arc that goes as far as a point. */
  | { type: "bow"; handle: number; to: Point }
  /** Puts a path that begins and ends on the border in place of a part of it. */
  | { type: "replace"; points: Point[] }
  | { type: "transform"; motions: Motion[] };

/** A flat shape: x and y of the points of its outline and of its holes, and of triangles that fill it. */
export interface Flat {
  rings: number[][];
  triangles: number[];
}

/** Red, green and blue, up to 255. */
export type Rgb = [number, number, number];

/** How a STEP model stands. */
export interface Stance {
  /** Degrees around X, Y and Z. */
  rotation: [number, number, number];
  /** How far above the board its lowest point is, in mils. `null` leaves it as it is in the file. */
  standoff: number | null;
}

/** A part on a sheet, for the Parameter Manager and the Footprint Manager. */
export interface PartRow {
  record: number;
  designator: string;
  libraryRef: string;
  description: string;
  comment: string;
  footprint: string | null;
  parameters: [name: string, value: string][];
}

/** A new value of a parameter, or of `Comment` or `Footprint`. Null takes the parameter away. */
export interface PartValue {
  record: number;
  name: string;
  value: string | null;
}

/** What connects a sheet with the one above it. */
export interface SheetPort {
  name: string;
  io: number;
  harness: string | null;
}

/** What to look for in the texts of sheets, and what to put there. */
export interface Replacement {
  find: string;
  replace: string;
  identifiers: "all" | "nets" | "designators";
  caseSensitive: boolean;
  wholeWords: boolean;
}

/** A text that would change. */
export interface Replaced {
  record: number;
  kind: string;
  before: string;
  after: string;
}

/** A pin in the Component Pin Editor. */
export interface PinEntry {
  /** New ones have none. */
  record: number | null;
  /** Those of part 0 are in every part. */
  part: number;
  designator: string;
  name: string;
  description: string;
  electrical: number;
  hidden: boolean;
  showDesignator: boolean;
  showName: boolean;
  length: number;
}

/** A component that a wizard would make. */
export interface Designed {
  design: { name: string; description: string; edits: Edit[]; warnings: string[] };
  /** A data URL. */
  picture: string;
  /** For footprints: what solder needs by the standard. */
  goals: Goals | null;
}

/** Something that a file says about a person or a computer. */
export interface Finding {
  kind: "name" | "email" | "folder" | "server" | "workspace" | "position" | "time" | "program";
  value: string;
  /** Parts of the file and fields that it is in, at most a few. */
  places: string[];
  count: number;
  /** Whether it is only in parts of the file that are no longer in use. */
  leftover: boolean;
}

export interface Privacy {
  findings: Finding[];
  /** Bytes from earlier versions that are still in the file. */
  leftover: number;
}

/** What has the color of its net. */
export interface Colored {
  color: Rgb;
  /** On boards, copper that is drawn in it. */
  objects: number[];
  /** On sheets, where a band of it is behind the wires. */
  lines: Rect[];
}

/** What stands on a board. */
export interface Body {
  /** Its component, or itself if it belongs to none. */
  object: number;
  shape: Flat;
  /** How far from the board it begins and ends. */
  low: number;
  high: number;
  color: [number, number, number];
  opacity: number;
  is_bottom: boolean;
  /** Its 3D model, and where that is: which way its X, Y and Z point, and its middle. */
  model: { id: string; frame: [Triple, Triple, Triple, Triple] } | null;
}

type Triple = [number, number, number];

/** What was drilled or milled for a pad or a via. */
export interface Hole {
  object: number;
  at: Point;
  /** Its length and width, how far it is turned, in radians, and the radius of its corners. */
  size: Point;
  angle: number;
  corner: number;
  plated: boolean;
  /** How far below the top side it begins and ends. Without an end it goes through. */
  from: number;
  to: number | null;
}

/** A board, its parts and its holes, and how thick the board is. */
export type Solid = [{ board: Flat; bodies: Body[]; holes: Hole[] }, number];

export interface Summary {
  object: number;
  kind: string;
  name: string;
  net: string | null;
  owner: string | null;
  polygon?: boolean;
}

export type Value =
  | { type: "text"; value: string }
  | { type: "length"; value: number }
  | { type: "point"; value: Point }
  | { type: "angle"; value: number }
  | { type: "flag"; value: boolean }
  | { type: "color"; value: [number, number, number] }
  | { type: "net"; value: string }
  /** One of the choices of the row's field. */
  | { type: "choice"; value: number }
  /** Several objects with different values. */
  | { type: "mixed" };

export interface Row {
  name: string;
  value: Value;
  /** How to change the value, if that is possible. */
  field: Field | null;
  /** The record to remove along with the row, if that is possible. */
  remove: number | null;
}

export interface Field {
  /** The record to change, if it isn't that of the selected objects. */
  record: number | null;
  key: string;
  choices: [number, string][];
}

export interface Section {
  title: string;
  rows: Row[];
}

export type Motion =
  | { type: "move"; by: Point }
  /** Quarter turns counterclockwise. */
  | { type: "turn"; quarters: number; around: Point }
  /** Any angle, counterclockwise. Only for boards and footprints. */
  | { type: "rotate"; degrees: number; around: Point }
  | { type: "flipX"; around: Point }
  | { type: "flipY"; around: Point };

export type ItemKind =
  | "pin"
  | "line"
  | "polygon"
  | "rectangle"
  | "roundRectangle"
  | "arc"
  | "fullCircle"
  | "ellipse"
  | "pie"
  | "bezier"
  | "text"
  | "textFrame"
  | "note"
  // In footprints, along with arcs and full circles.
  | "pad"
  | "via"
  | "track"
  | "fill"
  | "region"
  | "body"
  | "polygonPour"
  | "polygonCutout"
  | "boardCutout"
  | "pcbText"
  // On sheets, along with lines, shapes and texts.
  | "wire"
  | "bus"
  | "busEntry"
  | "junction"
  | "netLabel"
  | "powerPort"
  | "port"
  | "noErc"
  | "sheetSymbol"
  | "sheetEntry"
  | "offSheetConnector"
  | "parameterSet"
  | "differentialPair"
  | "blanket"
  | "harnessConnector"
  | "harnessEntry"
  | "signalHarness"
  // In drawings of a board, along with lines, rectangles, texts and notes.
  | "assemblyView"
  | "fabricationView"
  | "drillView"
  | "drillTable"
  | "layerStackLegend"
  | "billOfMaterials"
  | "callout"
  | "linearDimension"
  | "radialDimension"
  | "diametralDimension"
  | "angularDimension"
  | "ordinateDimension"
  | "centerMark"
  | "surfaceFinish"
  | "detailView"
  | "componentView"
  | "realisticView"
  | "isometricView"
  | "regionView"
  | "viaTypeView"
  | "transmissionLineTable"
  | "table";

export interface NewItem {
  kind: ItemKind;
  points: Point[];
  motions?: Motion[];
  fields?: [string, Value][];
}

/** Where objects go along one direction. Low is left or bottom. */
export type Along = "low" | "center" | "high" | "distribute";

/** How to line up objects: see crates/engine/src/align.rs. */
export interface Arrangement {
  horizontal: Along | null;
  vertical: Along | null;
  /** The object to line the others up with, instead of the outermost ones. */
  reference?: number;
  /** Puts objects on a grid with this many mils between its points. */
  grid?: number;
}

/** What a new drawing of a board begins with. */
export type DrawingStart = "blank" | "fabrication" | "assembly";

/** A change to a page: see crates/engine/src/edit.rs. */
/** A linear dimension: what it measures, and where its line goes. */
export interface NewDimension {
  from: Point;
  to: Point;
  line: Point;
  layer: number;
  metric: boolean;
}

export type Edit =
  | { type: "set"; objects: number[]; record: number | null; key: string; value: Value }
  | {
      type: "transform";
      objects: number[];
      motions: Motion[];
      keep?: boolean;
      /** Whether it goes to the other side of the board. */
      side?: boolean;
    }
  /** Lines objects up, in one step. */
  | { type: "arrange"; objects: number[]; how: Arrangement }
  | { type: "route"; request: RouteRequest }
  /** Sheets of a drawing. */
  | { type: "addSheet" }
  | { type: "removeSheet" }
  /** Moves a track sideways, while it stays connected. */
  | { type: "drag"; dragged: { object: number; from: Point; to: Point; conflicts: Conflicts } }
  /** Fills the polygons of some objects again, or all of them. */
  | { type: "repour"; objects: number[] | null }
  | { type: "teardrops"; options: TeardropOptions }
  | { type: "classes"; classes: ObjectClass[] }
  /** New texts for parts on a sheet. */
  | { type: "updateParts"; parts: PartUpdate[] }
  /** A room with an outline, and a class for its components if there are any. */
  | { type: "room"; points: Point[]; objects: number[] }
  /** Adds an array of other boards. */
  | { type: "boardArray"; array: BoardArray }
  /** Puts the first object in front of all others or behind them, or next to the second one. */
  | { type: "restack"; objects: number[]; front: boolean }
  | { type: "smartPaste"; how: SmartPaste; motions: Motion[] }
  /** Makes a board's design rules what they are here. */
  | { type: "rules"; rules: DesignRule[] }
  | { type: "checks"; checks: RuleSets }
  | { type: "layerStack"; layers: StackLayer[] }
  | { type: "netColors"; nets: string[]; color?: Rgb | null; recolor?: boolean; shown?: boolean }
  | { type: "pairs"; pairs: Pair[] }
  | { type: "routePair"; request: PairRequest }
  | { type: "tune"; request: TuneRequest }
  | { type: "polygons"; polygons: PolygonEntry[] }
  | { type: "planeNet"; layer: number; at: Point; net: string | null }
  /** Puts a corner into the side of a polygon that a handle is on. */
  | { type: "splitSide"; object: number; handle: number; to: Point }
  | { type: "removeCorner"; object: number; handle: number }
  /** Changes the outline of a polygon in any way that a board's border can change. */
  | { type: "outline"; object: number; change: BorderChange }
  /** Gives a board the shape of tracks and arcs, or one with corners at some points. */
  | { type: "boardShape"; objects: number[]; points: Point[] }
  | { type: "boardCutout"; objects: number[] }
  | { type: "border"; change: BorderChange }
  /** Adds tracks and arcs along the shape of a board. */
  | { type: "traceShape"; how: OutlineTracks }
  /** Moves or turns a board with everything on it. */
  | { type: "moveBoard"; motions: Motion[] }
  | { type: "annotate"; designators: [number, string][] }
  | { type: "placePart"; part: number; motions: Motion[]; fields?: [string, Value][] }
  | { type: "reshape"; object: number; handle: number; to: Point }
  | { type: "delete"; objects: number[] }
  | { type: "place"; item: NewItem }
  | { type: "placeAsDrawn"; item: NewItem }
  | { type: "paste"; motions: Motion[]; resetDesignators?: boolean }
  | { type: "pasteSpecial"; motions: Motion[]; how: PasteOptions }
  | { type: "placeComponent"; designator: string; comment: string; motions: Motion[]; side: boolean }
  | { type: "addParameter"; name: string; value: string; object?: number }
  | { type: "addFootprint"; name: string }
  | { type: "removeRecord"; record: number }
  | { type: "pasteArray"; each: Motion[][]; how: PasteOptions; step: number }
  | { type: "breakWire"; object: number; at: Point }
  | { type: "placeDimension"; dimension: NewDimension }
  | { type: "breakTrack"; object: number; to: Point }
  | { type: "slice"; from: Point; to: Point; layer: number | null }
  | { type: "partValues"; values: PartValue[] }
  | { type: "placeSheetSymbol"; file: string; name: string; ports: SheetPort[]; motions: Motion[] }
  | { type: "replaceText"; how: Replacement; records: number[] }
  | { type: "placePicture"; corners: [Point, Point] }
  | { type: "origin"; at: Point | null }
  | { type: "placeModel"; stance: Stance; motions: Motion[] }
  | { type: "pins"; pins: PinEntry[] }
  | { type: "addDesigned"; name: string; edits: Edit[] }
  | { type: "addPart" | "removePart" | "removeComponent" | "pasteComponent" }
  | { type: "addComponent" | "rename" | "duplicateComponent"; name: string };

/** Which parts get other designators: new ones, all of them, or all of them back to "R?". */
export type Annotation = "new" | "all" | "reset";

/** Something that a project's rules don't allow. */
export interface Violation {
  level: "Warning" | "Error" | "Fatal Error";
  text: string;
  path: string | null;
  objects: number[];
  /** The kind of design rule, for boards. */
  rule: string;
  mark: Mark | null;
}

/** Where on a board something is wrong. */
export interface Mark {
  from: Point;
  to: Point;
  layer: number;
  /** The length that the rule asks for, and whether it is the most instead of the least. */
  limit: [number, boolean] | null;
}

/** A layer of a board's stack. Lengths are in mils. */
export interface StackLayer {
  /** Its number in the file. Null for a new one. */
  id: number | null;
  kind: "signal" | "plane" | "dielectric" | "core" | "prepreg" | "solderMask" | "overlay" | "paste";
  name: string;
  thickness: number | null;
  material: string | null;
  constant: number | null;
  loss: number | null;
  /** The net of an internal plane. */
  net: string | null;
  /** How far a plane ends from the board's edge. */
  pullback: number | null;
}

/** A polygon, as the list of them has it. */
export interface PolygonEntry {
  index: number;
  name: string;
  layer: number;
  net: string | null;
  /** Lower numbers are poured first. */
  order: number;
  shelved: boolean;
  locked: boolean;
  ignoreViolations: boolean;
  modified: boolean;
  /** In square mils. */
  area: number;
}

/** An internal plane, or a part that lines split off. */
export interface PlanePart {
  layer: number;
  net: string | null;
  outline: Point[];
  isSplit: boolean;
  polygon: number | null;
  /** Pads and vias that are connected to it. */
  objects: number[];
}

/** The kinds of rule that are checked while the user works, and on demand. */
export interface RuleSets {
  online: string[];
  batch: string[];
}

/** One difference between a schematic and its board: see crates/engine/src/pcb/sync.rs. */
interface Target {
  component: number;
  designator: string;
}
export type Change =
  | { type: "addComponent"; wanted: { designator: string } }
  | { type: "removeComponent"; target: Target }
  | { type: "designator" | "link"; target: Target; to: string }
  | { type: "comment" | "footprint"; target: Target; from: string; to: string }
  | { type: "addNet"; name: string }
  | { type: "removeNet"; net: number; name: string }
  | { type: "renameNet"; net: number; from: string; to: string }
  | { type: "netColor"; net: string; to: Rgb }
  | { type: "addPin"; pad: string; net: string; from: string; name: string }
  | { type: "removePin"; pad: string; net: string; name: string };

export interface Difference {
  change: Change;
  /** Why it can't be made. */
  problem: string | null;
}

/** What to make for manufacturers. */
export type OutputKind = "gerbers" | "drills" | "positions" | "soldering";

/** A design rule: see crates/engine/src/pcb/rule.rs. */
export interface DesignRule {
  /** Its place in the file. Null for a new one. */
  position: number | null;
  kind: string;
  name: string;
  comment: string;
  uniqueId: string;
  enabled: boolean;
  /** 1 comes first among rules of the kind. */
  priority: number;
  scopes: [string, string];
  fields: [key: string, value: Value][];
}

/** What files say instead of a plane's net if its parts have different ones. */
export const MULTIPLE_NETS = t("(Multiple Nets)");

/** Copies of another board in a panel: see crates/engine/src/pcb/array.rs. */
export interface BoardArray {
  /** The file, as the panel names it. */
  document: string;
  size: Point;
  /** The lower left corner, which the array turns around. */
  at: Point;
  rotation: number;
  /** Columns and rows. */
  count: Point;
  /** From each column to the next, and from each row. */
  spacing: Point;
}

export type BoardFile = Pick<BoardArray, "document" | "size">;

/** Index into the List panel's shared columns and the value in that cell. */
export interface Listed {
  object: number;
  kind: string;
  cells: [column: number, value: Value][];
}

export interface Listing {
  columns: [name: string, field: Field | null][];
  objects: Listed[];
}

/** See crates/engine/src/schematic.rs. */
export interface Shown {
  texts: boolean;
  hiddenPins: boolean;
}

/** What changes about a part on a sheet, or a net label: see crates/engine/src/back.rs. */
export interface PartUpdate {
  record: number;
  designator: string | null;
  comment: string | null;
  footprint: string | null;
  part: number | null;
  pins: [number, number][];
  label: string | null;
}

/** A difference that the schematic can take over from the board. */
export interface BackChange {
  kind: "designator" | "comment" | "footprint" | "pins" | "nets" | "part";
  /** Several, for a part of a sheet that repeats. */
  designator: string;
  from: string;
  to: string;
  /** What to change on which sheets. */
  parts: [string, PartUpdate][];
  problem: string | null;
  /** Which of the differences this settles, by position. */
  settles: number[];
}

/** How a board differs from its schematic. */
export interface Comparison {
  differences: Difference[];
  /** What the schematic can take over. */
  back: BackChange[];
}

/** A line of the list before ordering: see crates/engine/src/board/ready.rs. */
export interface Advice {
  verdict: "fine" | "look" | "wrong";
  what: string;
  text: string;
  objects: number[];
}

export interface Readiness {
  advice: Advice[];
  /** What the form of a manufacturer asks for. */
  order: [string, Value][];
}

/** A class of objects: see crates/engine/src/pcb/room.rs. */
export interface ObjectClass {
  /** Its place in the file, or null for a new one. */
  position: number | null;
  kind: number;
  name: string;
  members: string[];
  isSystem: boolean;
}

/** What was copied from a sheet. */
export interface Copied {
  kind: string;
  name: string;
  is_signal: boolean;
}

/** Copies in rows and columns. */
export interface PasteArray {
  columns: number;
  rows: number;
  spacing: Point;
  increment: "none" | "horizontalFirst" | "verticalFirst";
  step: number;
  removeZeros: boolean;
}

/** The Smart Paste dialog: see crates/engine/src/sheet/smart.rs. */
export interface SmartPaste {
  kinds: string[];
  lines: string[];
  pasteAs: "themselves" | "netLabels" | "ports" | "portsAndLabels" | "textStrings" | "textFrame";
  sort: "location" | "alphaNumeric";
  names: "keep" | "expandBuses" | "groupLowerFirst" | "groupHigherFirst";
  portWidth: "default" | "widest" | "fit";
  wireLength: number;
  array: PasteArray | null;
}

/** Files that were written. */
export interface Made {
  folder: string;
  files: string[];
  warnings: string[];
}

export type PdfColors = "color" | "greyscale" | "monochrome";

/** A symbol or a footprint in a library. */
export interface ListedComponent {
  library: string;
  name: string;
  description: string;
  parts: number;
  parameters: [string, string][];
}

/** The Smart PDF dialog: see crates/engine/src/print.rs. */
export interface PdfOptions {
  sheetColors: PdfColors;
  boardColors: PdfColors;
  composite: boolean;
  eachLayer: boolean;
  bookmarks: boolean;
  /** Pages are as large as the drawings if there is none. */
  paper: Paper | null;
}

export interface Paper {
  /** In millimeters. */
  width: number;
  height: number;
  /** 1 is the real size. As large as fits on a page if there is none. */
  scale: number | null;
}

/** Length and width in percent. */
export interface TeardropSize {
  length: number;
  width: number;
}

/** What to do about teardrops: see `TeardropOptions` in crates/engine/src/board/teardrops.rs. */
export interface TeardropOptions {
  remove: boolean;
  /** Only for these, or null for all. */
  objects: number[] | null;
  curved: boolean;
  force: boolean;
  adjust: boolean;
  /** Kinds that are null get no teardrops. */
  vias: TeardropSize | null;
  pads: TeardropSize | null;
  tracks: number | null;
  junctions: TeardropSize | null;
}

/** A place where there can't be a teardrop. */
export interface NoTeardrop {
  object: number;
  name: string;
  at: Point;
  reason: string;
}

export interface RuleField {
  key: string;
  label: string;
  /** What the file says and what the user sees, if it is a choice. */
  choices: [string, string][];
  /** What a new rule has. */
  value: Value;
  /** For one kind of object. Only some rules have it, and new ones don't. */
  isSpecial: boolean;
}

export interface RuleKind {
  name: string;
  group: string;
  label: string;
  /** Whether it is about two objects. */
  isPair: boolean;
  /** Whether the rule check knows it. */
  isChecked: boolean;
  fields: RuleField[];
}

/** What to do about things in a track's way. */
export type Conflicts = "ignore" | "stop" | "walkAround" | "push" | "hugAndPush";

/** Edit, Paste Special on a board: see crates/engine/src/pcb/copy.rs. */
export interface PasteOptions {
  /** The layer for what is on one layer and in no component, or null to leave it on its own. */
  layer: number | null;
  keepNets: boolean;
  sameDesignators: boolean;
  joinClasses: boolean;
}

export interface ViaSize {
  diameter: number;
  hole: number;
}

/** What a new track would start from. */
export interface RouteStart {
  net: string | null;
  layers: number[];
  /** The width of the track there. Null at pads and vias. */
  width: number | null;
}

/** What the rules say about new tracks and vias. */
export interface RouteSizes {
  width: number;
  /** The least and the most that a width may be. */
  limits: [number | null, number | null];
  via: ViaSize;
  diameter_limits: [number | null, number | null];
  hole_limits: [number | null, number | null];
}

/** A track to find: see crates/engine/src/board/route.rs. */
export interface RouteRequest {
  from: Point;
  to: Point;
  layer: number;
  net: string | null;
  width: number;
  conflicts: Conflicts;
  slantedFirst: boolean;
  corners: Corner;
  via: ViaSize | null;
  /** The corners this route has already, or null to leave the old tracks. */
  replaces: Point[] | null;
  /** Whether the preview draws clearance boundaries around the route. */
  boundaries?: boolean;
}

/** A differential pair: two nets that belong together. */
export interface Pair {
  name: string;
  positive: string;
  negative: string;
}

/** The ends of both tracks, the positive one first, and which way they went. */
export interface PairEnd {
  ends: [Point, Point];
  heading: Point;
}

/** Both tracks of a pair to find: see crates/engine/src/board/pairs.rs. */
export interface PairRequest {
  /** Either net. */
  net: string;
  from: Point;
  to: Point;
  layer: number;
  conflicts: Conflicts;
  slantedFirst: boolean;
  via: boolean;
  /** Where the last pieces ended. */
  goesOn: PairEnd | null;
  /** The corners both have already, except for their starts. */
  replaces: [Point[], Point[]] | null;
  /** Whether the preview draws clearance boundaries around the pair. */
  boundaries?: boolean;
  /** Optional width, gap, and via overrides edited via Tab during routing (#51). */
  width?: number;
  gap?: number;
  viaSize?: ViaSize;
}

/** How long the tracks of a net are, in mils, and what the rules ask for. */
export interface NetLength {
  net: string;
  length: number;
  least: number | null;
  most: number | null;
}

/** Bends to put into a track: see crates/engine/src/board/length.rs. */
export interface TuneRequest {
  object: number;
  from: Point;
  to: Point;
  amplitude: number;
  space: number;
  /** From 0 to 1. */
  miter: number;
  singleSide: boolean;
  flipped: boolean;
  /** How long the net should be, or null for as long as it gets. */
  target: number | null;
}

export interface Tuned {
  net: string;
  /** How long the net is without and with the bends. */
  before: number;
  length: number;
}

export interface PairRoute {
  nets: [string, string];
  lines: [Point[], Point[]];
  width: number;
  gap: number;
  reached: boolean;
  via: ViaSize | null;
  end: PairEnd | null;
  problem: string | null;
}

export interface Route {
  points: Point[];
  reached: boolean;
  /** Whether there is room for the via at its end. */
  via: boolean;
}

/** Parts that are the same. */
export interface BomLine {
  comment: string;
  value: string;
  description: string;
  designators: string[];
  footprint: string;
  libRef: string;
  quantity: number;
}

/** What similar objects have to have in common, or not. */
export interface Condition {
  section: string;
  row: string;
  same: boolean;
}

/** What the Select menu can find, besides what is in an area. */
export type Group =
  | { type: "outside"; area: Rect }
  | { type: "free" }
  | { type: "locked" }
  | { type: "board" }
  | { type: "connected"; objects: number[]; reach: Reach }
  /** The tracks, arcs and vias of the nets that some objects are on, or of all nets. */
  | { type: "routes"; objects: number[] | null };

/** How far to follow a connection: see `Reach` in crates/engine/src/copper.rs. */
export type Reach =
  | "copper"
  | "physical"
  | "physicalOnLayer"
  | "physicalWithPads"
  | "component"
  | "componentNets";

/** A document after a change, and where to look. */
export interface Changed {
  document: DocumentInfo;
  page: number;
  objects: number[];
}

export interface Description {
  /** The first few. */
  objects: Summary[];
  /** How many there are of each kind, in all. */
  kinds: Record<string, number>;
  sections: Section[];
  members: number[];
  bounds: Rect | null;
  boxes: Rect[];
  /** The points a single object can be reshaped by. */
  handles: Point[];
  /** How many of them, at the end, are the middles of sides, as polygons have them. */
  sides: number;
}

export interface Found {
  place: Place;
  object: number;
  kind: string;
  name: string;
}

/** The states that Altium has for files under version control. */
export type VersionState =
  | "noModification"
  | "scheduledForAddition"
  | "modified"
  | "scheduledForDeletion"
  /** Git doesn't look after it, and isn't told to ignore it. */
  | "unversioned"
  | "conflict"
  | "aheadOfServer"
  | "outOfDate";

export interface VersionStatus {
  branch: string;
  /** How many revisions haven't been pushed, and how many haven't been pulled. */
  ahead: number;
  behind: number;
  /** By path. A file that Git doesn't look after isn't here. */
  files: Partial<Record<string, VersionState>>;
}

export interface Revision {
  id: string;
  short: string;
  author: string;
  date: string;
  comment: string;
  tags: string[];
  /** The number of the one before. Empty for the first one. */
  parent: string;
  /** What it changed, by paths from the top of the repository. */
  files: Touched[];
}

export interface Touched {
  path: string;
  is_deleted: boolean;
  /** What it was called before this revision, unless it is new. */
  before: string | null;
}

/** A file at a revision, by what it was called then. */
export interface Earlier {
  id: string;
  name: string;
}

export interface Repository {
  branch: string;
  isDetached: boolean;
  branches: { name: string; isOnServer: boolean }[];
  hasServer: boolean;
  /** Who commits, if Git knows. */
  author: string | null;
  files: { path: string; name: string; state: VersionState }[];
}

export type Side = "own" | "server";

export type Pulled =
  | { type: "nothing" | "done" }
  /** Somebody has to say which ones to keep. The revisions are for comparing them. */
  | { type: "choose"; files: string[]; own: string; server: string };

export type ChangeKind = "added" | "removed" | "moved" | "modified";

/** What differs between two revisions of a document. */
export interface RevisionDifference {
  heading: string;
  change: ChangeKind;
  page: number;
  kind: string;
  name: string;
  details: { part: [kind: string, name: string] | null; name: string; before: Value | null; after: Value | null }[];
  objects: number[];
  area: Rect | null;
}

export interface Compared {
  /** The name of the document that shows both. */
  path: string;
  differences: RevisionDifference[];
  /** Whether the files differ in something that isn't listed. */
  has_more: boolean;
}

async function invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (import.meta.env.DEV && !isTauri()) {
    // In a browser during development: see src-tauri/examples/bridge.rs.
    const reply = await fetch(`/bridge/${command}`, { method: "POST", body: JSON.stringify(args) });
    if (!reply.ok) throw (await reply.text()) || t("The bridge is not running");
    const binary = reply.headers.get("Content-Type") === "application/octet-stream";
    return (await (binary ? reply.arrayBuffer() : reply.json())) as T;
  }
  return tauriInvoke<T>(command, args);
}

export const api = {
  openProject: (path: string) => invoke<Project>("open_project", { path }),
  closeProject: () => invoke<void>("close_project"),
  /** What Git says about some files, or nothing if the first is in no repository. */
  versionStatus: (paths: string[]) => invoke<VersionStatus | null>("version_status", { paths }),
  /** The revisions of a file, or of everything in its folder, the latest first. */
  revisions: (path: string, wholeFolder: boolean) => invoke<Revision[]>("revisions", { path, wholeFolder }),
  /** Opens a file as it was. `near` is any file of the repository. Returns the name that the document has here. */
  openRevision: (near: string, id: string, name: string) => invoke<string>("open_revision", { near, id, name }),
  /** Shows what changed in a file between two revisions, or up to how it is here now. `path` is where it is, or was. */
  compareRevisions: (path: string, before: Earlier, after: Earlier | null) =>
    invoke<Compared>("compare_revisions", { path, before, after }),
  /** What a repository could start if something is changed in it. The commands below need all of it in `allowed`. */
  repositoryPrograms: (near: string) => invoke<{ root: string; list: string[] }>("repository_programs", { near }),
  repository: (near: string) => invoke<Repository>("repository", { near }),
  commitFiles: (near: string, names: string[], message: string, author: [string, string] | null, allowed: string[]) =>
    invoke<void>("commit_files", { near, names, message, author, allowed }),
  tagRevision: (near: string, id: string, name: string, message: string, allowed: string[]) =>
    invoke<void>("tag_revision", { near, id, name, message, allowed }),
  switchBranch: (near: string, name: string, isNew: boolean, allowed: string[]) =>
    invoke<void>("switch_branch", { near, name, isNew, allowed }),
  fetchRevisions: (near: string, allowed: string[]) => invoke<void>("fetch_revisions", { near, allowed }),
  pullRevisions: (near: string, choices: Record<string, Side>, allowed: string[]) =>
    invoke<Pulled>("pull_revisions", { near, choices, allowed }),
  pushRevisions: (near: string, allowed: string[]) => invoke<void>("push_revisions", { near, allowed }),
  restoreRevision: (path: string, before: Earlier, allowed: string[]) =>
    invoke<void>("restore_revision", { path, before, allowed }),
  /** The open files, and the project, that other programs changed since they were read. */
  changedOutside: () => invoke<{ path: string; is_gone: boolean }[]>("changed_outside"),
  /** Reads a file again, without the changes that aren't saved. */
  reloadDocument: (path: string) => invoke<DocumentInfo>("reload_document", { path }),
  /** The options of a project, and those of a new one. */
  projectSettings: (path: string) =>
    invoke<[ProjectSettings, ProjectSettings]>("project_settings", { path }),
  setProjectSettings: (path: string, settings: ProjectSettings) =>
    invoke<void>("set_project_settings", { path, settings }),
  hierarchy: (paths: string[]) =>
    invoke<{ path: string; children: string[] }[]>("hierarchy", { paths }),
  validate: (path: string) => invoke<Violation[]>("validate", { path }),
  projectVariants: (path: string) => invoke<Variant[]>("project_variants", { path }),
  setProjectVariants: (path: string, variants: Variant[]) =>
    invoke<void>("set_project_variants", { path, variants }),
  projectParts: (path: string) => invoke<ProjectPart[]>("project_parts", { path }),
  /** The parts on a sheet that a variant leaves out. */
  /** What a variant leaves out on a sheet or board. */
  notFitted: (path: string, variant: string, document: string) =>
    invoke<number[]>("not_fitted", { path, variant, document }),
  makeOutput: (path: string, project: string | null, variant: string | null, kind: OutputKind) =>
    invoke<Made>("make_output", { path, project, variant, kind }),
  rules: (path: string) => invoke<[DesignRule[], RuleKind[]]>("rules", { path }),
  /** Which of some objects are locked. */
  locked: (place: Place, objects: number[]) => invoke<number[]>("locked", { place, objects }),
  matching: (place: Place, scope: string) => invoke<number>("matching", { place, scope }),
  route: (place: Place, request: RouteRequest) => invoke<Route>("route", { place, request }),
  pairs: (place: Place) => invoke<Pair[]>("pairs", { place }),
  routePair: (place: Place, request: PairRequest) =>
    invoke<PairRoute>("route_pair", { place, request }),
  /** Null if the object isn't a track that can have bends. */
  tune: (place: Place, request: TuneRequest) => invoke<Tuned | null>("tune", { place, request }),
  /** All polygons, or only those that some objects are or belong to. */
  polygons: (place: Place, objects: number[] | null = null) =>
    invoke<PolygonEntry[]>("polygons", { place, objects }),
  planes: (place: Place) => invoke<PlanePart[]>("planes", { place }),
  planeAt: (place: Place, layer: number, at: Point) =>
    invoke<PlanePart | null>("plane_at", { place, layer, at }),
  netLengths: (place: Place) => invoke<NetLength[]>("net_lengths", { place }),
  routeStart: (place: Place, at: Point) =>
    invoke<RouteStart>("route_start", { place, at }),
  routeSizes: (place: Place, net: string | null, layer: number) =>
    invoke<RouteSizes | null>("route_sizes", { place, net, layer }),
  checkRules: (path: string, which: "batch" | "any") =>
    invoke<Violation[]>("check_rules", { path, which }),
  stack: (path: string) => invoke<StackLayer[]>("stack", { path }),
  ruleSets: (path: string) => invoke<RuleSets | null>("rule_sets", { path }),
  annotate: (path: string, how: Annotation) =>
    invoke<{ path: string; designators: [number, string][] }[]>("annotate", { path, how }),
  billOfMaterials: (path: string, variant: string | null) =>
    invoke<BomLine[]>("bill_of_materials", { path, variant }),
  exportBill: (path: string, variant: string | null, to: string) =>
    invoke<void>("export_bill", { path, variant, to }),
  similar: (place: Place, object: number, conditions: Condition[]) =>
    invoke<number[]>("similar", { place, object, conditions }),
  compareBoard: (path: string, board: string) =>
    invoke<Comparison>("compare_board", { path, board }),
  /** Why each of the changes that were chosen can't be made, or null. Some need others. */
  checkChanges: (path: string, board: string, changes: Change[]) =>
    invoke<(string | null)[]>("check_changes", { path, board, changes }),
  updateBoard: (path: string, board: string, changes: Change[]) =>
    invoke<Changed>("update_board", { path, board, changes }),
  openDocument: (path: string) => invoke<DocumentInfo>("open_document", { path }),
  closeDocument: (path: string) => invoke<void>("close_document", { path }),
  /** Makes a change. With `repour`, polygons near it are poured again. */
  edit: (place: Place, edit: Edit, repour = false) => invoke<Changed>("edit", { place, edit, repour }),
  step: (path: string, back: boolean) => invoke<Changed | null>("step", { path, back }),
  /** What a change would add or alter, and which objects that replaces. */
  preview: async (place: Place, edit: Edit) => {
    const bytes = await invoke<ArrayBuffer>("preview", { place, edit });
    const count = new DataView(bytes).getUint32(0, true);
    const hidden = [...new Uint32Array(bytes.slice(4, 4 + 4 * count))];
    return { scene: bytes.slice(4 + 4 * count), hidden };
  },
  /** The properties that a new object has with some fields, without a document. */
  defaultProperties: (editor: "sch" | "pcb", kind: ItemKind, fields: readonly (readonly [string, Value])[]) =>
    invoke<Section[]>("default_properties", { editor, kind, fields }),
  previewProperties: (place: Place, edit: Edit) =>
    invoke<Section[]>("preview_properties", { place, edit }),
  /** How a panel names a board, and how large that is. */
  boardFile: (panel: string, path: string) => invoke<BoardFile>("board_file", { panel, path }),
  listObjects: (place: Place, objects: number[] | null) =>
    invoke<Listing>("list_objects", { place, objects }),
  show: (place: Place, shown: Shown) => invoke<Changed>("show", { place, shown }),
  setSchematicDisplay: (display: SheetDisplay) => invoke<void>("set_schematic_display", { display }),
  /** `without` has kinds of objects to leave out. If nothing would be left, all are copied. */
  copy: (place: Place, objects: number[], without: string[] = []) =>
    invoke<void>("copy", { place, objects, without }),
  /** Makes a library from the parts of sheets or of a board, and returns its name. */
  makeLibrary: (documents: string[], name: string) => invoke<string>("make_library", { documents, name }),
  importKicad: (from: string, to: string) => invoke<[path: string, notes: string[]]>("import_kicad", { from, to }),
  createProject: (path: string) => invoke<string>("create_project", { path }),
  /** Writes an empty document, unless there is a file. */
  createFile: (path: string) => invoke<void>("create_file", { path }),
  partRows: (paths: string[]) => invoke<[string, PartRow[]][]>("part_rows", { paths }),
  sheetPorts: (path: string) => invoke<SheetPort[]>("sheet_ports", { path }),
  /** The sheet symbol that an object is, or belongs to. */
  sheetSymbol: (place: Place, object: number) =>
    invoke<{ file: string; name: string; entries: SheetPort[] }>("sheet_symbol", { place, object }),
  /** Writes a sheet with these ports, unless there is a file. */
  createSheet: (path: string, ports: SheetPort[]) => invoke<void>("create_sheet", { path, ports }),
  addToProject: (project: string, files: string[]) => invoke<void>("add_to_project", { project, files }),
  removeFromProject: (project: string, file: string) => invoke<void>("remove_from_project", { project, file }),
  /** Starts a drawing of a board. */
  newDrawing: (start: DrawingStart, board: string | null, project: string | null, variant: string | null) =>
    invoke<string>("new_drawing", { start, board, project, variant }),
  /** Tools, Import Changes: brings a drawing up to date with its board. */
  importBoard: (place: Place, board: string, project: string | null, variant: string | null) =>
    invoke<Changed>("import_board", { place, board, project, variant }),
  newDocument: (kind: Kind) => invoke<string>("new_document", { kind }),
  connection: (
    place: Place,
    at: Point,
    reach: number,
    layer: number | null = null,
    kinds: string[] | null = null,
  ) => invoke<Point | null>("connection", { place, at, reach, layer, kinds }),
  followers: (place: Place, objects: number[]) =>
    invoke<number[]>("followers", { place, objects }),
  choosePart: (place: Place) => invoke<void>("choose_part", { place }),
  /** The contents of a file with a picture. */
  readPicture: (path: string) => invoke<ArrayBuffer>("read_picture", { path }),
  /** Chooses a picture to place: a bitmap in base64. */
  choosePicture: (name: string, bitmap: string) => invoke<void>("choose_picture", { name, bitmap }),
  /** Chooses a STEP file to place, and returns its name. */
  chooseModel: (path: string) => invoke<string>("choose_model", { path }),
  /** What some libraries have, and those in a folder, without opening them. */
  availableComponents: (paths: string[], folder: string | null, footprints: boolean) =>
    invoke<{ components: ListedComponent[]; unread: string[] }>("available_components", {
      paths,
      folder,
      footprints,
    }),
  chooseFootprint: (library: string, name: string) =>
    invoke<void>("choose_footprint", { library, name }),
  save: (path: string, to: string | null) => invoke<DocumentInfo>("save", { path, to }),
  /** Says which variant of the open project is chosen, or none. Documents show its name once they are refreshed. */
  setVariant: (name: string | null) => invoke<void>("set_variant", { name }),
  /** Brings what a document shows of others in the project up to date. Says whether it looks different now. */
  refreshDocument: (path: string) => invoke<boolean>("refresh_document", { path }),
  pageInfo: (place: Place) => invoke<PageInfo>("page_info", { place }),
  /** The drawing of a page. Only what changed since the older one is sent, if that is the last one that was. */
  pageScene: async (place: Place, older: Scene | null) =>
    updateScene(older, await invoke<ArrayBuffer>("page_scene", { place, known: older?.number ?? 0 })),
  border: (place: Place) => invoke<Point[]>("border", { place }),
  /** The parts of a board that have layer stacks of their own, with the lines along which they are bent. */
  boardRegions: (place: Place) => invoke<BoardRegion[]>("board_regions", { place }),
  /** Points around the border of a board after a change. */
  borderAfter: (place: Place, change: BorderChange) =>
    invoke<Point[]>("border_after", { place, change }),
  /** What files on the disk say about people. Null for those that can't be read. */
  /** Writes copies without some kinds of information, and says what they still tell. */
  cleanCopies: (paths: string[], folder: string, kinds: Finding["kind"][]) =>
    invoke<[string, Privacy | null][]>("clean_copies", { paths, folder, kinds }),
  personalInformation: (paths: string[]) =>
    invoke<[string, Privacy | null][]>("personal_information", { paths }),
  /** What a Component Rule Check finds, with the page of each component. */
  componentProblems: (path: string) => invoke<[number, string][]>("component_problems", { path }),
  /** Sections, names and values. */
  beforeOrder: (place: Place) => invoke<Readiness>("before_order", { place }),
  boardInformation: (place: Place) => invoke<[string, string, Value][]>("board_information", { place }),
  /** Writes a board as a STEP file, and returns warnings. Lengths are in mils. */
  exportStep: (place: Place, to: string, how: { parts: boolean; smallestHole: number }) =>
    invoke<string[]>("export_step", { place, to, how }),
  /** How long tracks and arcs are together, and how many of the objects are one. */
  lengthOf: (place: Place, objects: readonly number[]) => invoke<[number, number]>("length_of", { place, objects }),
  /** The nearest points of the copper of two objects. */
  nearest: (place: Place, one: number, other: number) => invoke<[Point, Point]>("nearest", { place, one, other }),
  /** The texts of sheets that would change, with the path of each. */
  replaceable: (how: Replacement, paths: string[]) =>
    invoke<[string, Replaced][]>("replaceable", { how, paths }),
  pins: (place: Place) => invoke<[PinEntry[], number]>("pins", { place }),
  designFootprint: (own: Package) => invoke<Designed>("design_footprint", { package: own }),
  designSymbol: (plan: SymbolPlan) => invoke<Designed>("design_symbol", { plan }),
  coloredNets: (place: Place, project: string | null, pending: [string, Rgb | null][]) =>
    invoke<Colored[]>("colored_nets", { place, project, pending }),
  /** What the net of an object on a sheet is called in its project. */
  projectNets: (project: string, path: string, object: number) =>
    invoke<string[]>("project_nets", { project, path, object }),
  setNetColors: (path: string, colors: [string, Rgb | null][]) =>
    invoke<void>("set_net_colors", { path, colors }),
  clearNetColors: (path: string) => invoke<void>("clear_net_colors", { path }),
  boardSolid: (place: Place) => invoke<Solid>("board_solid", { place }),
  /** Packed 3D models. See `unpack` in solid.ts. */
  boardModels: (place: Place, ids: string[]) =>
    invoke<ArrayBuffer>("board_models", { place, ids }),
  hit: (place: Place, at: Point, reach: number, shown: number[]) =>
    invoke<Summary[]>("hit", { place, at, reach, shown }),
  selectArea: (
    place: Place,
    area: Rect,
    touching: boolean,
    shown: number[],
    categories: string[] | null = null,
  ) => invoke<number[]>("select_area", { place, area, touching, shown, categories }),
  /** What a line of two points touches, or what a line of more points goes around. */
  selectByLine: (
    place: Place,
    line: Point[],
    among: number[] | null,
    shown: number[],
    categories: string[] | null = null,
  ) => invoke<number[]>("select_by_line", { place, line, among, shown, categories }),
  selectGroup: (
    place: Place,
    group: Group,
    shown: number[],
    categories: string[] | null = null,
  ) => invoke<number[]>("select_group", { place, group, shown, categories }),
  /** What Smart Paste can choose from. */
  copied: () => invoke<Copied[]>("copied"),
  /** Shows them in the system's program for PDFs, which has the printers. */
  printDocuments: (paths: string[], project: string | null, variant: string | null, options: PdfOptions) =>
    invoke<void>("print_documents", { paths, project, variant, options }),
  exportPdf: (paths: string[], project: string | null, variant: string | null, options: PdfOptions) =>
    invoke<Made>("export_pdf", { paths, project, variant, options }),
classes: (path: string) => invoke<ObjectClass[]>("classes", { path }),
  teardropOptions: (path: string) => invoke<TeardropOptions>("teardrop_options", { path }),
  planTeardrops: (place: Place, options: TeardropOptions) =>
    invoke<[number, NoTeardrop[]]>("plan_teardrops", { place, options }),
  selectAmong: (place: Place, objects: number[], area: Rect, touching: boolean, shown: number[]) =>
    invoke<number[]>("select_among", { place, objects, area, touching, shown }),
  /** Objects of some kinds, with their names. */
  named: (place: Place, kinds: string[]) =>
    invoke<[number, string][]>("named", { place, kinds }),
  describe: (place: Place, objects: number[]) =>
    invoke<Description>("describe", { place, objects }),
  netObjects: (place: Place, net: string) => invoke<number[]>("net_objects", { place, net }),
  findText: (text: string, paths: string[]) => invoke<Found[]>("find_text", { text, paths }),
  /** What stands for some objects on another page. */
  counterparts: (place: Place, objects: number[], to: Place) =>
    invoke<number[]>("counterparts", { place, objects, to }),
  crossProbe: (place: Place, object: number, paths: string[]) =>
    invoke<{ place: Place; objects: number[] } | null>("cross_probe", { place, object, paths }),
  startup: (
    language?: string,
    menu?: {
      app: string;
      about: string;
      comments: string;
      hide: string;
      hideOthers: string;
      quit: string;
      edit: string;
      cut: string;
      copy: string;
      paste: string;
    },
  ) => invoke<{ paths: string[]; benchmark: boolean }>("startup", { language, menu }),
  finishBenchmark: (report: unknown) => invoke<void>("finish_benchmark", { report }),
};
