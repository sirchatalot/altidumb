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
import { settings } from "../settings";
import { KEEP_OUT_LAYER, type Space } from "../space";
import { signalLayers } from "./route";

type Fields = Map<string, Value>;

/** What the user last chose for each kind of object, which the next one starts with. */
const remembered = new Map<string, Fields>();

export const NAMES: Record<ItemKind, string> = {
  pin: "Pin",
  line: "Line",
  polygon: "Polygon",
  rectangle: "Rectangle",
  roundRectangle: "Round Rectangle",
  arc: "Arc",
  fullCircle: "Full Circle",
  ellipse: "Ellipse",
  pie: "Pie Chart",
  bezier: "Bezier",
  text: "Text String",
  textFrame: "Text Frame",
  note: "Note",
  pad: "Pad",
  via: "Via",
  track: "Track",
  fill: "Fill",
  body: "3D Body",
  region: "Region",
  polygonPour: "Polygon Pour",
  polygonCutout: "Polygon Pour Cutout",
  boardCutout: "Board Cutout",
  pcbText: "String",
  wire: "Wire",
  bus: "Bus",
  busEntry: "Bus Entry",
  junction: "Junction",
  netLabel: "Net Label",
  powerPort: "Power Port",
  port: "Port",
  noErc: "No ERC",
  sheetSymbol: "Sheet Symbol",
  sheetEntry: "Sheet Entry",
  offSheetConnector: "Off Sheet Connector",
  parameterSet: "Parameter Set",
  differentialPair: "Differential Pair Directive",
  blanket: "Blanket",
  harnessConnector: "Harness Connector",
  harnessEntry: "Harness Entry",
  signalHarness: "Signal Harness",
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

/** What a tool places. Keepouts are ordinary objects with a flag, but have fields of their own. */
type Placed = ItemKind | `keepout ${"track" | "fill" | "region"}`;

const isKeepout = (what: Placed) => what.startsWith("keepout ");

const kindOf = (what: Placed) => what.replace("keepout ", "") as ItemKind;

export const nameOf = (what: Placed) => (isKeepout(what) ? "Keepout " : "") + NAMES[kindOf(what)];

export function fieldsOf(space: Space, what: Placed): Fields {
  // Arcs in symbols and in footprints have different fields.
  const key = `${space.editor} ${what}`;
  let fields = remembered.get(key);
  if (!fields) remembered.set(key, (fields = new Map()));
  if (isKeepout(what)) fields.set("Keepout", { type: "flag", value: true });
  return fields;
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
  return { type: "place", item: { kind, points, motions, fields: [...fields] } };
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
    rows: section.rows.filter((row) => row.field && !PLACED.has(row.field.key.replace(/\d+$/, ""))),
  });
  space.pending.value = {
    title: nameOf(what),
    sections: sections.map(changeable).filter((s) => s.rows.length > 0),
    set: (key, value) => {
      if (key === "Layer" && value.type === "choice" && kind !== "pad") space.setLayer(value.value);
      else fieldsOf(space, what).set(key, value);
      changed();
      attempt(showPending(space, what, changed));
    },
  };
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
  /** For new objects, their kind. */
  kind?: ItemKind;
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
    const { scene } = await api.preview(space.place, edit(motions(), side));
    if (mine !== latest) return;
    shapes = new Ghost(scene);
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
  if (kind) {
    keys.Tab = () => {
      showPanel("properties");
      attempt(showPending(space, kind, () => attempt(load())));
    };
  }
  attempt(load());
  const at = await space.choose(prompt, {
    snap: true,
    electrical: options.electrical,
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
