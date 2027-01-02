// New objects: what they are called, the fields they start with, and showing them at the pointer.

import {
  api,
  type Edit,
  type ItemKind,
  type Motion,
  type Point,
  type Section,
  type Value,
} from "../api";
import { attempt, showPanel } from "../app";
import { Ghost } from "../renderer";
import { canBeDefault, isPlaced, withDefault, type Defaults } from "../defaults";
import { set, settings } from "../settings";
import { KEEP_OUT_LAYER, type Space } from "../space";
import { signalLayers } from "./route";
import { t } from "../language";

type Fields = Map<string, Value>;

/** What the next object of a kind starts with, and which defaults and tool that came from. */
interface Started {
  from: Defaults[string] | undefined;
  tool: string;
  fields: Fields;
}

/** This goes on while the program runs, so that numbers in names count on. */
const remembered = new Map<string, Started>();

export const NAMES: Record<ItemKind, string> = {
  pin: t("Pin"),
  line: t("Line"),
  polygon: t("Polygon"),
  rectangle: t("Rectangle"),
  roundRectangle: t("Round Rectangle"),
  arc: t("Arc"),
  fullCircle: t("Full Circle"),
  ellipse: t("Ellipse"),
  pie: t("Pie Chart"),
  bezier: t("Bezier"),
  text: t("Text String"),
  textFrame: t("Text Frame"),
  note: t("Note"),
  pad: t("Pad"),
  via: t("Via"),
  track: t("Track"),
  fill: t("Fill"),
  body: t("3D Body"),
  region: t("Region"),
  polygonPour: t("Polygon Pour"),
  polygonCutout: t("Polygon Pour Cutout"),
  boardCutout: t("Board Cutout"),
  pcbText: t("String"),
  wire: t("Wire"),
  bus: t("Bus"),
  busEntry: t("Bus Entry"),
  junction: t("Junction"),
  netLabel: t("Net Label"),
  powerPort: t("Power Port"),
  port: t("Port"),
  noErc: t("No ERC"),
  sheetSymbol: t("Sheet Symbol"),
  sheetEntry: t("Sheet Entry"),
  offSheetConnector: t("Off Sheet Connector"),
  parameterSet: t("Parameter Set"),
  differentialPair: t("Differential Pair Directive"),
  blanket: t("Blanket"),
  harnessConnector: t("Harness Connector"),
  harnessEntry: t("Harness Entry"),
  signalHarness: t("Signal Harness"),
  assemblyView: t("Board Assembly View"),
  fabricationView: t("Board Fabrication View"),
  drillView: t("Drill Drawing View"),
  drillTable: t("Drill Table"),
  layerStackLegend: t("Layer Stack Legend"),
  billOfMaterials: t("Bill Of Materials"),
  callout: t("Callout"),
  linearDimension: t("Linear Dimension"),
  radialDimension: t("Radial Dimension"),
  diametralDimension: t("Diametral Dimension"),
  angularDimension: t("Angular Dimension"),
  ordinateDimension: t("Ordinate Dimension"),
  centerMark: t("Center Mark"),
  surfaceFinish: t("Surface Finish"),
  detailView: t("Board Detail View"),
  componentView: t("Component View"),
  realisticView: t("Board Realistic View"),
  isometricView: t("Board Isometric View"),
  regionView: t("Board Region View"),
  viaTypeView: t("Via Type View"),
  transmissionLineTable: t("Transmission Line Structure Table"),
  table: t("Table"),
};

/** Kinds that connect to pins and wires, which attract them. */
export const ELECTRICAL = new Set<ItemKind>([
  "wire",
  "netLabel",
  "powerPort",
  "noErc",
  "junction",
  "port",
  "offSheetConnector",
  "parameterSet",
  "differentialPair",
]);

/** Points that make a sensible object of any kind, for asking what properties it has. */
const SAMPLE: Point[] = [[0, 0], [100, 0], [100, 100], [0, 100]];

/** What a tool places. Keepouts are ordinary objects with a flag, but have fields of their own. */
type Placed = ItemKind | `keepout ${"track" | "fill" | "region"}`;

const isKeepout = (what: Placed) => what.startsWith("keepout ");

const kindOf = (what: Placed) => what.replace("keepout ", "") as ItemKind;

export const nameOf = (what: Placed) => {
  const name = NAMES[kindOf(what)];
  return isKeepout(what) ? t("Keepout {name}", { name }) : name;
};

/** Objects in drawings have fields of their own, also those with the name of one on a sheet. */
const isDrawing = (space: Space) => space.kind === "drawing";

const NO_DEFAULTS: Defaults = {};

const defaultsFor = (space: Space) => {
  if (isDrawing(space)) return NO_DEFAULTS;
  return space.editor === "sch" ? settings.value.sheetDefaults : settings.value.boardDefaults;
};

/** What the fields of the next object are kept by. Arcs in symbols and in footprints have different ones. */
const keyOf = (space: Space, what: Placed) =>
  `${isDrawing(space) ? "drawing" : space.editor} ${what}`;

/** Whether defaults only change in Preferences. Otherwise what is chosen during placement is the next default. */
const isPermanent = (space: Space) =>
  space.editor === "sch" ? settings.value.sheetPermanent : settings.value.boardPermanent;

export function fieldsOf(space: Space, what: Placed): Fields {
  const key = keyOf(space, what);
  const from = defaultsFor(space)[what];
  const tool = isPermanent(space) ? `${space.place.path} ${space.toolNumber}` : "";
  let started = remembered.get(key);
  if (!started || started.from !== from || started.tool !== tool) {
    started = { from, tool, fields: new Map(from) };
    remembered.set(key, started);
  }
  if (isKeepout(what)) started.fields.set("Keepout", { type: "flag", value: true });
  return started.fields;
}

/** Notes what the user chose for the object that is being placed. */
function chooseField(space: Space, what: Placed, key: string, value: Value) {
  const fields = fieldsOf(space, what);
  fields.set(key, value);
  if (isDrawing(space) || isPermanent(space) || !canBeDefault(key)) return;
  const all = withDefault(defaultsFor(space), what, key, value);
  set(space.editor === "sch" ? { sheetDefaults: all } : { boardDefaults: all });
  // What else this one has stays.
  remembered.set(keyOf(space, what), { from: all[what], tool: "", fields });
}

/** Keepouts are for a signal layer, or for all of them if they are on the Keep-Out Layer. */
export function chooseKeepoutLayer(space: Space) {
  const layers = [...signalLayers(space), KEEP_OUT_LAYER];
  if (!layers.includes(space.currentLayer)) space.setLayer(KEEP_OUT_LAYER);
}

export function placing(space: Space, what: Placed, points: Point[], motions: Motion[] = []): Edit {
  const kind = kindOf(what);
  const fields = new Map(fieldsOf(space, what));
  // Pads and vias go through the board unless the user says otherwise.
  if (space.editor === "pcb" && kind !== "pad" && kind !== "via") {
    fields.set("Layer", { type: "choice", value: space.currentLayer });
  }
  const item = { kind, points, motions, fields: [...fields] };
  const asDrawn = kind === "wire" && !settings.value.optimizeWires;
  return { type: asDrawn ? "placeAsDrawn" : "place", item };
}

/** Kinds that hang from the pointer while they are placed. */
const SINGLE = new Set<ItemKind>([
  "pin",
  "text",
  "pad",
  "via",
  "pcbText",
  "busEntry",
  "junction",
  "netLabel",
  "powerPort",
  "noErc",
  "offSheetConnector",
  "parameterSet",
  "differentialPair",
  "assemblyView",
  "fabricationView",
  "drillView",
  "drillTable",
  "layerStackLegend",
  "billOfMaterials",
  "centerMark",
  "surfaceFinish",
  "realisticView",
  "isometricView",
  "regionView",
  "viaTypeView",
  "transmissionLineTable",
]);

/** Shows the properties of the object being placed, as Tab does. */
export async function showPending(space: Space, what: Placed, changed: () => void) {
  const kind = kindOf(what);
  const points = SINGLE.has(kind) ? SAMPLE.slice(0, 1) : SAMPLE;
  const going = space.choosing;
  const sections = await api.previewProperties(space.place, placing(space, what, points));
  if (!going || !space.choosing) return;
  const changeable = (section: Section) => ({
    ...section,
    rows: section.rows.filter((row) => row.field && !isPlaced(row.field.key)),
  });
  space.pending.value = {
    title: nameOf(what),
    sections: sections.map(changeable).filter((s) => s.rows.length > 0),
    set: (key, value) => {
      if (key === "Layer" && value.type === "choice" && kind !== "pad") space.setLayer(value.value);
      else chooseField(space, what, key, value);
      changed();
      attempt(showPending(space, what, changed));
    },
  };
}

/** Adapts a schematic component's preview sections for Tab editing before placement (#37). */
export function pendingPartSections(sections: Section[]): Section[] {
  return sections
    .filter((section) => section.title !== "Location")
    .map((section) => ({
      ...section,
      rows: section.rows.map((row) => {
        if (!row.field) return { ...row, remove: null };
        let key: string | null = null;
        if (section.title === "General") {
          if (row.name === "Designator") key = "Designator";
          else if (row.name === "Comment") key = "Comment";
          else if (row.field.key === "ComponentDescription" || row.field.key === "CurrentPartId") {
            key = row.field.key;
          }
        } else if (section.title === "Parameters") {
          key = `Param:${row.name}`;
        }
        return {
          ...row,
          field: key ? { ...row.field, record: null, key } : null,
          remove: null,
        };
      }),
    }))
    .filter((section) => section.rows.length > 0);
}

/** Shows the properties of the schematic part being placed, as Tab does (#37). */
export async function showPendingPart(
  space: Space,
  buildEdit: (motions: Motion[]) => Edit,
  fields: Fields,
  changed: () => void,
) {
  if (!space.choosing) return;
  const resume = () => {
    if (space.pending.value?.resume === resume) space.pending.value = null;
  };
  let latest = 0;
  const refresh = async () => {
    const mine = ++latest;
    const sections = await api.previewProperties(space.place, buildEdit([]));
    const pending = space.pending.value;
    if (pending?.resume !== resume || mine !== latest) return;
    space.pending.value = { ...pending, sections: pendingPartSections(sections) };
  };
  // Pause immediately, even while the engine is preparing the editable fields.
  space.pending.value = {
    title: t("Part"),
    sections: [],
    resume,
    set: (key, value) => {
      fields.set(key, value);
      changed();
      attempt(refresh());
    },
  };
  try {
    await refresh();
  } catch (error) {
    resume();
    throw error;
  }
}

interface Floating {
  prompt: string;
  /** From the pointer to where the objects are held, if that isn't the same place. */
  hold?: Point;
  /** Where the pointer holds the objects. */
  from: () => Point;
  /** The change to make, given how the objects were turned and moved. */
  edit: (motions: Motion[], side: boolean) => Edit;
  /** Whether L takes the objects to the other side of the board. */
  sides?: boolean;
  /** Whether the objects can't be mirrored, as components on a board. */
  solid?: boolean;
  hide?: readonly number[];
  /** Whether the engine says what to hide. */
  hidesOwn?: boolean;
  /** Lines to draw as well, given the pointer's position. */
  preview?: (at: Point) => [Point, Point][];
  /** For new objects, their kind. */
  kind?: ItemKind;
  /** Custom Tab handler for pre-placement property editing (e.g. schematic parts). */
  onTab?: (changed: () => void) => void;
  /** Whether pins and wires attract the pointer. */
  electrical?: boolean;
  /** How the objects are turned already. The user's turns are added to it. */
  turns?: Turn[];
}

/** One press of Space, X or Y. */
export type Turn = (around: Point) => Motion;

/** A turn by some degrees, counterclockwise. Quarters are exact. */
export function turning(degrees: number, around: Point): Motion {
  const quarters = degrees / 90;
  if (!Number.isInteger(quarters)) return { type: "rotate", degrees, around };
  return { type: "turn", quarters: ((quarters % 4) + 4) % 4, around };
}

/** What Space does, or Shift+Space with -1. Parts of schematics only turn by quarters. */
export const spaceTurn = (space: Space, way: 1 | -1, around: Point): Motion =>
  turning(way * (space.editor === "pcb" ? settings.value.rotationStep : 90), around);

/** Lets objects follow the pointer until the user clicks. Gives null if they cancel. */
export async function float(space: Space, options: Floating): Promise<Edit | null> {
  const { prompt, edit, kind, hide } = options;
  const turns = options.turns ?? [];
  const motions = () => turns.map((turn) => turn(options.from()));
  let shapes: Ghost | null = null;
  let latest = 0;
  let side = false;
  const load = async () => {
    const mine = ++latest;
    const { scene, hidden } = await api.preview(space.place, edit(motions(), side));
    if (mine !== latest) return;
    shapes = new Ghost(scene);
    if (options.hidesOwn) space.hide(hidden);
    space.redraw();
  };
  const turn = (turn: Turn) => {
    turns.push(turn);
    attempt(load());
  };
  const keys: Record<string, () => void> = {
    Space: () => turn((around) => spaceTurn(space, 1, around)),
    "Shift+Space": () => turn((around) => spaceTurn(space, -1, around)),
  };
  if (!options.solid) {
    keys.X = () => turn((around) => ({ type: "flipX", around }));
    keys.Y = () => turn((around) => ({ type: "flipY", around }));
  }
  if (options.sides) {
    keys.L = () => {
      side = !side;
      turn((around) => ({ type: "flipX", around }));
    };
  }
  if (options.onTab) {
    keys.Tab = () => {
      showPanel("properties");
      options.onTab!(() => attempt(load()));
    };
  } else if (kind) {
    keys.Tab = () => {
      showPanel("properties");
      attempt(showPending(space, kind, () => attempt(load())));
    };
  }
  attempt(load());
  const at = await space.choose(prompt, {
    snap: true,
    electrical: options.electrical,
    preview: options.preview,
    keys,
    hide,
    hold: options.hold,
    ghost: () => (shapes ? { shapes, from: options.from() } : null),
  });
  latest = -1;
  if (!at) return null;
  const by: Point = [at[0] - options.from()[0], at[1] - options.from()[1]];
  const all = motions();
  if (by[0] !== 0 || by[1] !== 0) all.push({ type: "move", by });
  return edit(all, side);
}

export const textOf = (value: Value | undefined) => (value?.type === "text" ? value.value : "");
