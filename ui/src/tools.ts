// Placing, moving and copying objects, with the keys Altium uses for them.

import {
  api,
  type Arrangement,
  type BorderChange,
  type Conflicts,
  type Edit,
  type ItemKind,
  type Motion,
  type PairEnd,
  type PasteOptions,
  type PairRequest,
  type Place,
  type Point,
  type Rect,
  type RouteRequest,
  type Section,
  type SmartPaste,
  type TuneRequest,
  type Value,
  type SheetPort,
  type Stance,
} from "./api";
import { motionsOf, type ArrayLayout } from "./arrays";
import { attempt, change, reason, showPanel, step } from "./app";
import { askForText, askYesNo } from "./dialogs";
import { play } from "./sounds";
import {
  angle,
  box,
  corner,
  CORNERS,
  distance,
  increment,
  joined,
  outline,
  type Corner,
  type Line,
  quarterCenter,
} from "./geometry";
import { isPlane } from "./planes";
import { Ghost } from "./renderer";
import { set as setPreferences, settings } from "./settings";
import { KEEP_OUT_LAYER, MULTI_LAYER, type Space } from "./space";
import { length, parseLength } from "./units";

type Fields = Map<string, Value>;

/** What the user last chose for each kind of object, which the next one starts with. */
const remembered = new Map<string, Fields>();

const NAMES: Record<ItemKind, string> = {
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
const ELECTRICAL = new Set<ItemKind>([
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
const nameOf = (what: Placed) => (isKeepout(what) ? "Keepout " : "") + NAMES[kindOf(what)];

function fieldsOf(space: Space, what: Placed): Fields {
  // Arcs in symbols and in footprints have different fields.
  const key = `${space.editor} ${what}`;
  let fields = remembered.get(key);
  if (!fields) remembered.set(key, (fields = new Map()));
  if (isKeepout(what)) fields.set("Keepout", { type: "flag", value: true });
  return fields;
}

/** Keepouts are for a signal layer, or for all of them if they are on the Keep-Out Layer. */
function chooseKeepoutLayer(space: Space) {
  const layers = [...signalLayers(space), KEEP_OUT_LAYER];
  if (!layers.includes(space.currentLayer)) space.setLayer(KEEP_OUT_LAYER);
}

function placing(space: Space, what: Placed, points: Point[], motions: Motion[] = []): Edit {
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
async function showPending(space: Space, what: Placed, changed: () => void) {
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
type Turn = (around: Point) => Motion;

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
async function float(space: Space, options: Floating): Promise<Edit | null> {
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

const textOf = (value: Value | undefined) => (value?.type === "text" ? value.value : "");

export async function placePin(space: Space) {
  const going = space.startTool();
  const fields = fieldsOf(space, "pin");
  const numbers = space.info.pins.map(Number).filter(Number.isFinite);
  const next = String(Math.max(0, ...numbers) + 1);
  fields.set("Designator", { type: "text", value: next });
  fields.set("Name", { type: "text", value: next });
  // Held by the end that wires connect to.
  const from = (): Point => {
    const length = fields.get("PinLength");
    return [length?.type === "length" ? length.value : 300, 0];
  };
  // The next pin is turned like the last.
  const turns: Turn[] = [];
  while (going()) {
    const edit = (motions: Motion[]) => placing(space, "pin", [[0, 0]], motions);
    const placed = await float(space, { prompt: "Place Pin", from, edit, kind: "pin", turns });
    if (!placed) break;
    for (const key of ["Designator", "Name"]) {
      fields.set(key, { type: "text", value: increment(textOf(fields.get(key))) });
    }
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Places objects that have just a position, until the user cancels. */
async function placeSingle(space: Space, kind: ItemKind, next: () => void = () => {}) {
  const going = space.startTool();
  const turns: Turn[] = [];
  while (going()) {
    const edit = (motions: Motion[]) => placing(space, kind, [[0, 0]], motions);
    const from = (): Point => [0, 0];
    const prompt = `Place ${NAMES[kind]}`;
    const electrical = ELECTRICAL.has(kind);
    const placed = await float(space, { prompt, from, edit, kind, turns, electrical });
    if (!placed) break;
    if (space.kind === "board" && (kind === "via" || kind === "pad")) await joinNet(space, placed);
    next();
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Puts a via or pad on the net of what it was placed on, unless the user chose one. */
async function joinNet(space: Space, placed: Edit) {
  if (placed.type !== "place" || placed.item.fields?.some(([key]) => key === "Net")) return;
  const move = placed.item.motions?.at(-1);
  const net = await netAt(space, move?.type === "move" ? move.by : [0, 0]);
  const fields = (placed.item.fields ??= []);
  if (net) fields.push(["Net", { type: "text", value: net }]);
}

export const placeText = (space: Space) => placeSingle(space, "text");
export const placeVia = (space: Space) => placeSingle(space, "via");
export const placeString = (space: Space) => placeSingle(space, "pcbText");

export function placePad(space: Space) {
  const fields = fieldsOf(space, "pad");
  const numbers = space.info.pins.map(Number).filter(Number.isFinite);
  fields.set("Designator", { type: "text", value: String(Math.max(0, ...numbers) + 1) });
  return placeSingle(space, "pad", () => {
    const value = increment(textOf(fields.get("Designator")));
    fields.set("Designator", { type: "text", value });
  });
}

export const placeSimple = (kind: ItemKind) => (space: Space) => placeSingle(space, kind);

/** Net labels that end in a number count up, as in Altium. */
export function placeNetLabel(space: Space) {
  const fields = fieldsOf(space, "netLabel");
  if (!fields.has("Text")) fields.set("Text", { type: "text", value: "NetLabel1" });
  return placeSingle(space, "netLabel", () => {
    fields.set("Text", { type: "text", value: increment(textOf(fields.get("Text"))) });
  });
}

/** Places entries of what is clicked on: a sheet symbol, or a harness connector. */
export const placeEntry = (kind: "sheetEntry" | "harnessEntry") => async (space: Space) => {
  const going = space.startTool();
  const on = kind === "sheetEntry" ? "a sheet symbol" : "a harness connector";
  const own = fieldsOf(space, kind);
  if (!own.has("Name")) own.set("Name", { type: "text", value: "Entry1" });
  while (going()) {
    const at = await space.choose(`Place ${NAMES[kind]}: click on ${on}`, {
      snap: true,
      keys: {
        Tab: () => {
          showPanel("properties");
          attempt(showPending(space, kind, () => {}));
        },
      },
    });
    if (!at) break;
    const placed = placing(space, kind, [at]);
    let isPlaced = true;
    await change(space, () => placed, false).catch((error) => {
      isPlaced = false;
      return attempt(Promise.reject(error));
    });
    // Names that end in a number count up.
    const fields = fieldsOf(space, kind);
    const name = textOf(fields.get("Name"));
    if (isPlaced && name) fields.set("Name", { type: "text", value: increment(name) });
  }
  if (going()) space.stopTool();
};

/** Places the parts of a component that was chosen from a library, one after another. */
export async function placePart(space: Space, place: Place, parts: number) {
  await api.choosePart(place);
  const going = space.startTool();
  const turns: Turn[] = [];
  let part = 1;
  while (going()) {
    const now = part;
    const edit = (motions: Motion[]): Edit => ({ type: "placePart", part: now, motions });
    const prompt = parts > 1 ? `Place Part ${now} of ${parts}` : "Place Part";
    const placed = await float(space, { prompt, from: () => [0, 0], edit, turns });
    if (!placed) break;
    await change(space, () => placed, false);
    part = (part % parts) + 1;
  }
  if (going()) space.stopTool();
}

/** Places a footprint from a library as components, one after another. */
export async function placeComponent(
  space: Space,
  { library, name }: { library: string; name: string },
  designator: string,
  comment: string,
) {
  await api.chooseFootprint(library, name);
  const going = space.startTool();
  const turns: Turn[] = [];
  let next = designator;
  while (going()) {
    const now = next;
    const edit = (motions: Motion[], side: boolean): Edit => {
      return { type: "placeComponent", designator: now, comment, motions, side };
    };
    const prompt = `Place Component ${now}: Space rotates, L flips to the other side`;
    const from = (): Point => [0, 0];
    const placed = await float(space, { prompt, from, edit, turns, sides: true, solid: true });
    if (!placed) break;
    await change(space, () => placed, false);
    next = increment(now);
    // What was turned over once isn't turned over again.
    turns.length = 0;
  }
  if (going()) space.stopTool();
}

/** Places the symbol of another sheet, once. */
export async function placeSheetSymbol(space: Space, file: string, name: string, ports: SheetPort[]) {
  const going = space.startTool();
  const from = (): Point => [0, 0];
  const edit = (motions: Motion[]): Edit => ({ type: "placeSheetSymbol", file, name, ports, motions });
  const placed = await float(space, { prompt: "Place Sheet Symbol", from, edit, solid: true });
  if (placed) await change(space, () => placed);
  if (going()) space.stopTool();
}

/** Places the STEP model that was chosen, as 3D bodies, one after another. */
export async function placeModel(space: Space, stance: Stance) {
  const going = space.startTool();
  const turns: Turn[] = [];
  const from = (): Point => [0, 0];
  const edit = (motions: Motion[]): Edit => ({ type: "placeModel", stance, motions });
  while (going()) {
    const placed = await float(space, { prompt: "Place 3D Body", from, edit, turns, solid: true });
    if (!placed) break;
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Draws the outline of 3D bodies with a height. */
export function placeBody(space: Space, standoff: number, overall: number) {
  const fields = fieldsOf(space, "body");
  fields.set("STANDOFFHEIGHT", { type: "length", value: standoff });
  fields.set("OVERALLHEIGHT", { type: "length", value: overall });
  return placePath(space, "body");
}

/** Edit, Move, Rotate Selection: around a point that the user chooses. */
export async function rotateSelection(space: Space, degrees: number) {
  const objects = await movable(space, space.selectedObjects);
  if (objects.length === 0) return;
  const going = space.startTool();
  const around = await space.choose("Choose Reference Point", { snap: true });
  if (going()) space.stopTool();
  if (!around) return;
  await change(space, () => ({ type: "transform", objects, motions: [turning(degrees, around)] }));
}

const netAt = async (space: Space, at: Point) =>
  (await space.hit(at)).find((o) => o.net)?.net ?? null;

/** Puts the next objects of a kind on the net of what is at a point, as Altium does. */
async function takeNet(space: Space, kind: ItemKind, at: Point) {
  const net = await netAt(space, at);
  const fields = fieldsOf(space, kind);
  if (net) fields.set("Net", { type: "text", value: net });
  else fields.delete("Net");
}

/** Places a track with each click, starting where the last one ended. */
export async function placeTracks(space: Space, keepout = false) {
  const going = space.startTool();
  const what = keepout ? "keepout track" : "track";
  if (keepout) chooseKeepoutLayer(space);
  let mode: Corner = "45";
  let late = false;
  while (going()) {
    let last: Point | null = null;
    for (;;) {
      const from: Point | null = last;
      const path = (at: Point) => (from ? [from, ...corner(from, at, mode, late), at] : []);
      const at = await space.choose(`Place ${nameOf(what)}${from ? "" : ": Start"}`, {
        snap: true,
        preview: (at) => joined(path(at)),
        keys: {
          Space: () => (late = !late),
          "Shift+Space": () => (mode = CORNERS[(CORNERS.indexOf(mode) + 1) % CORNERS.length]),
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, what, () => {}));
          },
        },
      });
      if (!at) break;
      // On an internal plane, lines are gaps and belong to no net.
      if (isPlane(space, space.currentLayer)) fieldsOf(space, "track").delete("Net");
      else if (!from && !keepout && space.kind === "board") await takeNet(space, "track", at);
      for (const points of joined(path(at))) {
        if (distance(...points) === 0) continue;
        const placed = placing(space, what, points);
        await change(space, () => placed, false);
      }
      last = at;
    }
    if (last === null) break;
  }
  if (going()) space.stopTool();
}

export const CONFLICTS: Record<Conflicts, string> = {
  ignore: "Ignore Obstacles",
  walkAround: "Walkaround Obstacles",
  push: "Push Obstacles",
  hugAndPush: "HugNPush Obstacles",
  stop: "Stop At First Obstacle",
};
const MODES = Object.keys(CONFLICTS) as Conflicts[];

function signalLayers(space: Space): number[] {
  return space.info.layers.filter((l) => l.group === "signal").map((l) => l.id);
}

/** Routes connections: each click fixes the track up to there, and goes on from its end. */
export async function routeTracks(space: Space) {
  const going = space.startTool();
  const signals = signalLayers(space);
  while (going()) {
    const begin = "Interactive Routing: choose where to start";
    const start = await space.choose(begin, { snap: true, electrical: true });
    if (!start) break;
    play("start");
    const { net, layers, width } = await api.routeStart(space.place, start);
    if (!signals.includes(space.currentLayer)) space.setLayer(signals[0]);
    // A pad on one side can only be left on that side.
    if (layers.length > 0 && !layers.includes(space.currentLayer)) space.setLayer(layers[0]);
    const show = async () => {
      if (net) await space.highlightNet(net);
    };
    await show();
    const picked = settings.value.pickUpWidth ? width : null;
    await routeFrom(space, going, start, net, picked, signals.length > 1, show);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

/** The corners of the last route, which the next one starts with. */
let routeCorners: Corner = "45";

/** Altium's words for them. */
const CORNER_NAMES: Record<Corner, string> = {
  "45": "Track 45",
  "90": "Track 90",
  any: "Any Angle",
};

/** Routes one connection from its start until it meets its net, or the user ends it. */
async function routeFrom(
  space: Space,
  going: () => boolean,
  start: Point,
  net: string | null,
  /** The width of the track it starts from, if it goes on with that. */
  picked: number | null,
  hasLayers: boolean,
  show: () => Promise<void>,
) {
  let from = start;
  /** The pieces that are there already. */
  const earlier: { from: Point; layer: number; corners: Point[] }[] = [];
  let note = "";
  while (going()) {
    // Going to another layer, with * or in any other way, ends this piece with a via.
    const { currentLayer: layer } = space;
    const sizes = await api.routeSizes(space.place, net, layer);
    if (!sizes) return;
    const [least, most] = sizes.limits;
    const width =
      picked === null ? sizes.width : Math.max(least ?? 0, Math.min(most ?? Infinity, picked));
    const signals = signalLayers(space);
    const goesOn = () => space.currentLayer !== layer && signals.includes(space.currentLayer);
    let slantedFirst = false;
    let back = false;
    let changed = false;
    const request = (to: Point): RouteRequest => ({
      from,
      to,
      layer,
      net,
      width,
      conflicts: settings.value.conflicts,
      slantedFirst,
      corners: routeCorners,
      via: goesOn() ? sizes.via : null,
      replaces: settings.value.removeLoops ? earlier.flatMap((piece) => piece.corners) : null,
    });
    const prompt = () => {
      const ending = goesOn() ? ", ending with a via" : "";
      const keys = "Shift+R changes the mode, * the layer";
      space.mode.value = `${CORNER_NAMES[routeCorners]}, ${CONFLICTS[settings.value.conflicts]}`;
      return `Interactive Routing ${net ?? "No Net"}: ${CONFLICTS[settings.value.conflicts]}${ending}${note} (${keys})`;
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
      space.prompt.value = prompt();
    };
    const edit = (to: Point): Edit => ({ type: "route", request: request(to) });
    const to = await live(space, prompt(), from, edit, {
      hide: [],
      electrical: true,
      keys: {
        Space: again(() => (slantedFirst = !slantedFirst)),
        "Shift+R": again(() => {
          const { conflicts } = settings.value;
          setPreferences({ conflicts: MODES[(MODES.indexOf(conflicts) + 1) % MODES.length] });
        }),
        "*": again(() => {
          if (space.currentLayer !== layer) space.setLayer(layer);
          else if (hasLayers) space.stepLayer(1, true);
        }),
        // Altium also has rounded ones.
        "Shift+Space": again(() => {
          routeCorners = CORNERS[(CORNERS.indexOf(routeCorners) + 1) % CORNERS.length];
        }),
        Backspace: () => {
          back = true;
          space.cancelPick();
        },
      },
      layerChanged: () => {
        changed = true;
        space.prompt.value = prompt();
      },
      changed: () => {
        const now = changed;
        changed = false;
        return now;
      },
    });
    if (back) {
      const last = earlier.pop();
      if (!last) return;
      play("back");
      await step(true);
      from = last.from;
      space.setLayer(last.layer);
      await show();
      continue;
    }
    if (!to) return;
    const wanted = request(to);
    const target = await api.routeStart(space.place, to);
    const route = await api.route(space.place, wanted);
    const end = route.points.at(-1);
    if (!end || route.points.length < 2) {
      play("refused");
      continue;
    }
    await change(space, () => ({ type: "route", request: wanted }), false);
    const isDone = !route.via && route.reached && net !== null && target.net === net;
    play(route.via ? "via" : isDone ? "done" : "corner");
    await show();
    earlier.push({ from, layer, corners: route.points.slice(1) });
    from = end;
    // Without room for the via, it goes on where it was.
    note = wanted.via && !route.via ? ", no room for the via there" : "";
    if (!route.via) space.setLayer(layer);
    if (route.via) continue;
    // Done where it meets something of its own net.
    if (isDone) return;
  }
}

/** Routes both nets of a differential pair, as `routeTracks` does with one. */
export async function routePairs(space: Space) {
  const going = space.startTool();
  const signals = signalLayers(space);
  let note = "";
  while (going()) {
    const begin = `Interactive Differential Pair Routing: choose either net of a pair${note}`;
    note = "";
    const start = await space.choose(begin, { snap: true, electrical: true });
    if (!start) break;
    const [{ net, layers }, pairs] = await Promise.all([
      api.routeStart(space.place, start),
      api.pairs(space.place),
    ]);
    const same = (name: string) => name.toLowerCase() === net?.toLowerCase();
    const pair = pairs.find((p) => same(p.positive) || same(p.negative));
    if (!net || !pair) {
      note = net ? ` (${net} isn't in a pair)` : " (there is no net there)";
      continue;
    }
    if (!signals.includes(space.currentLayer)) space.setLayer(signals[0]);
    if (layers.length > 0 && !layers.includes(space.currentLayer)) space.setLayer(layers[0]);
    const show = async () => {
      const nets = await Promise.all(
        [pair.positive, pair.negative].map((name) => api.netObjects(space.place, name)),
      );
      space.setHighlight({ name: pair.name, objects: nets.flat() });
    };
    await show();
    await routePairFrom(space, going, start, net, pair.name, show);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

/** How bends look, which the next ones start with. */
const bends = { amplitude: 50, space: 20, miter: 0.5, singleSide: false, flipped: false };

/** Route, Interactive Length Tuning: puts bends into a track, along the way the pointer goes. */
export async function tuneLength(space: Space) {
  const going = space.startTool();
  const title = "Interactive Length Tuning";
  let note = "";
  while (going()) {
    const from = await space.choose(`${title}: choose a track${note}`);
    if (!from) break;
    note = " (there is none that can have bends)";
    const object = await space.objectAt(from);
    if (object === null) continue;
    let target: number | null = null;
    const request = (to: Point): TuneRequest => ({ object, from, to, ...bends, target });
    const start = await api.tune(space.place, request(from));
    if (!start) continue;
    note = "";
    const { net, before } = start;
    const rule = (await api.netLengths(space.place)).find((l) => l.net === net);
    if (rule?.most && rule.most > before) target = rule.most;
    await space.highlightNet(net);

    let now = before;
    let latest = 0;
    let changed = false;
    let problem = "";
    const prompt = () => {
      const units = space.units.value;
      const wanted = target === null ? "" : ` of ${length(target, units)}`;
      const grown = `, ${length(now - before, units)} longer`;
      const why = problem && now === before ? `: ${problem}` : "";
      return `${title} ${net}: ${length(now, units)}${wanted}${grown}${why}`;
    };
    const show = () => {
      space.prompt.value = prompt();
    };
    const measure = async (at: Point) => {
      const own = ++latest;
      const tuned = await api.tune(space.place, request(at));
      if (own !== latest || !going()) return;
      now = tuned?.length ?? before;
      show();
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
    };
    const ask = async () => {
      const units = space.units.value;
      const texts = await askForText(title, [
        {
          label: "Target Length",
          text: target === null ? "" : length(target, units),
          optional: true,
        },
        { label: "Max Amplitude", text: length(bends.amplitude, units) },
        { label: "Space", text: length(bends.space, units) },
        { label: "Miter (%)", text: String(Math.round(bends.miter * 100)) },
      ]);
      if (!texts) return;
      const [wanted, amplitude, gap] = texts.map((text) => parseLength(text, units));
      const miter = Number(texts[3]);
      target = wanted;
      if (amplitude && amplitude > 0) bends.amplitude = amplitude;
      if (gap && gap > 0) bends.space = gap;
      if (miter >= 0 && miter <= 100) bends.miter = miter / 100;
      changed = true;
      space.redraw();
    };
    const grow = (key: "amplitude" | "space", by: number) =>
      again(() => (bends[key] = Math.max(5, bends[key] + by)));
    const cut = (by: number) =>
      again(() => (bends.miter = Math.min(1, Math.max(0, bends.miter + by))));
    const edit = (to: Point): Edit => {
      void attempt(measure(to));
      return { type: "tune", request: request(to) };
    };
    const to = await live(space, prompt(), from, edit, {
      hide: [],
      failed: (why) => {
        problem = why ?? "";
        show();
      },
      keys: {
        ",": grow("amplitude", -5),
        ".": grow("amplitude", 5),
        "1": cut(-0.1),
        "2": cut(0.1),
        "3": grow("space", -1),
        "4": grow("space", 1),
        // Altium's documentation names no keys for these two.
        S: again(() => (bends.singleSide = !bends.singleSide)),
        Y: again(() => (bends.flipped = !bends.flipped)),
        Tab: () => void attempt(ask()),
      },
      changed: () => {
        const was = changed;
        changed = false;
        return was;
      },
    });
    latest++;
    if (to && going()) await change(space, () => ({ type: "tune", request: request(to) }), false);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

async function routePairFrom(
  space: Space,
  going: () => boolean,
  start: Point,
  net: string,
  name: string,
  show: () => Promise<void>,
) {
  type Piece = { goesOn: PairEnd | null; from: Point; layer: number; corners: [Point[], Point[]] };
  const earlier: Piece[] = [];
  let from = start;
  let goesOn: PairEnd | null = null;
  // Pushing others away with two tracks isn't possible yet.
  const usual: Conflicts[] = ["walkAround", "stop", "ignore"];
  let mode: Conflicts = "walkAround";
  while (going()) {
    const { currentLayer: layer } = space;
    const signals = signalLayers(space);
    const changesLayer = () => space.currentLayer !== layer && signals.includes(space.currentLayer);
    let slantedFirst = false;
    let changed = false;
    let back = false;
    let problem = "";
    const request = (to: Point): PairRequest => ({
      net,
      from,
      to,
      layer,
      conflicts: mode,
      slantedFirst,
      via: changesLayer(),
      goesOn,
      replaces: settings.value.removeLoops
        ? [
            earlier.flatMap((piece) => piece.corners[0]),
            earlier.flatMap((piece) => piece.corners[1]),
          ]
        : null,
    });
    const prompt = () => {
      const ending = changesLayer() ? ", ending with vias" : "";
      const why = problem ? `: ${problem}` : "";
      space.mode.value = CONFLICTS[mode];
      return `Interactive Differential Pair Routing ${name}: ${CONFLICTS[mode]}${ending}${why}`;
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
      space.prompt.value = prompt();
    };
    const to = await live(space, prompt(), from, (at) => ({ type: "routePair", request: request(at) }), {
      hide: [],
      electrical: true,
      failed: (why) => {
        problem = why ?? "";
        space.prompt.value = prompt();
      },
      keys: {
        Space: again(() => (slantedFirst = !slantedFirst)),
        "Shift+R": again(() => (mode = usual[(usual.indexOf(mode) + 1) % usual.length])),
        "*": again(() => {
          if (space.currentLayer !== layer) space.setLayer(layer);
          else if (signals.length > 1) space.stepLayer(1, true);
        }),
        "Shift+Space": () => {},
        Backspace: () => {
          back = true;
          space.cancelPick();
        },
      },
      layerChanged: () => {
        changed = true;
        space.prompt.value = prompt();
      },
      changed: () => {
        const now = changed;
        changed = false;
        return now;
      },
    });
    if (back) {
      const last = earlier.pop();
      if (!last) return;
      await step(true);
      ({ goesOn, from } = last);
      space.setLayer(last.layer);
      await show();
      continue;
    }
    if (!to) return;
    const wanted = request(to);
    const route = await api.routePair(space.place, wanted);
    // There is no way to there, which the status bar has said already.
    if (route.problem || !route.end) continue;
    await change(space, () => ({ type: "routePair", request: wanted }), false);
    await show();
    const [positive, negative] = route.lines;
    earlier.push({ goesOn, from, layer, corners: [positive.slice(1), negative.slice(1)] });
    goesOn = route.end;
    from = to;
    if (!route.via) space.setLayer(layer);
    if (route.reached) return;
  }
}

/** How the user draws a path. Space and Shift+Space change the corners, also of the next one. */
interface Path {
  mode: Corner;
  /** Whether the slanted piece comes last. */
  late: boolean;
  /** How many points to ask for at most. */
  most: number;
  closed: boolean;
  /** Whether it ends where it reaches something to connect to. */
  electrical?: boolean;
  tab?: () => void;
}

/** Asks for points until the user has enough of them. */
async function askForPath(space: Space, prompt: string, path: Path): Promise<Point[]> {
  let points: Point[] = [];
  const between = (at: Point) => {
    const last = points.at(-1);
    return last ? corner(last, at, path.mode, path.late) : [];
  };
  while (points.length < path.most) {
    const at = await space.choose(prompt, {
      snap: true,
      electrical: path.electrical,
      preview: (at) => {
        const all = [...points, ...between(at), at];
        return joined(path.closed && all.length > 2 ? [...all, all[0]] : all);
      },
      keys: {
        Space: () => (path.late = !path.late),
        "Shift+Space": () => {
          path.mode = CORNERS[(CORNERS.indexOf(path.mode) + 1) % CORNERS.length];
        },
        Backspace: () => points.pop(),
        ...(path.tab && {
          Tab: () => {
            showPanel("properties");
            path.tab?.();
          },
        }),
      },
    });
    if (!at) break;
    const last = points.at(-1);
    // Clicking the last point again adds nothing.
    if (last && last[0] === at[0] && last[1] === at[1]) continue;
    points = [...points, ...between(at), at];
    if (path.electrical && last && (await api.connection(space.place, at, 1))) break;
  }
  return points;
}

/** Design, Board Shape, Redefine Board Shape: the board becomes what the user draws. */
export async function redrawBoard(space: Space) {
  const going = space.startTool();
  const path: Path = { mode: "45", late: false, most: Infinity, closed: true };
  const points = await askForPath(space, "Redefine Board Shape: choose its corners", path);
  if (points.length >= 3) await change(space, () => ({ type: "boardShape", objects: [], points }), false);
  if (going()) space.stopTool();
}

/** Lines around the border as it would be, for showing while the pointer moves. */
function borderPreview(space: Space, change: (at: Point) => BorderChange) {
  let line: [Point, Point][] = [];
  let shown: Point | null = null;
  let loading = false;
  let turned = false;
  const load = async (at: Point) => {
    loading = true;
    turned = false;
    try {
      const points = await api.borderAfter(space.place, change(at));
      line = points.map((p, i) => [p, points[(i + 1) % points.length]]);
    } finally {
      loading = false;
      shown = at;
    }
    space.redraw();
  };
  return {
    preview: (at: Point) => {
      const isNew = turned || !shown || at[0] !== shown[0] || at[1] !== shown[1];
      if (!loading && isNew) attempt(load(at));
      return line;
    },
    /** Says that it looks different now, though the pointer hasn't moved. */
    again: () => {
      turned = true;
    },
  };
}

/** Drags a corner or a side of the board's border. With Ctrl, a side gets a corner there. */
export async function reshapeBorder(space: Space, handle: number, control: boolean) {
  const count = (space.border?.length ?? 0) / 2;
  const isSide = handle >= count;
  const type = isSide && control ? "split" : "reshape";
  const to = (at: Point): BorderChange => ({ type, handle, to: at });
  const start = space.snapped(space.pointer.value);
  let isGone = false;
  const at = await space.choose("Edit Board Shape", {
    snap: true,
    ...borderPreview(space, to),
    keys: {
      Delete: () => {
        if (isSide) return;
        isGone = true;
        space.cancelPick();
      },
    },
  });
  const moved = at && (type === "split" || at[0] !== start[0] || at[1] !== start[1]);
  if (isGone) await change(space, () => ({ type: "border", change: { type: "remove", handle } }));
  else if (moved) await change(space, () => ({ type: "border", change: to(at) }));
}

/** Design, Board Shape, Move Board Shape: the border goes along with the pointer, and nothing on the board. */
export async function moveBorder(space: Space) {
  const going = space.startTool();
  const handles = await api.border(space.place);
  // As in Altium, it is held at its bottom left corner.
  const from: Point = [Math.min(...handles.map((h) => h[0])), Math.min(...handles.map((h) => h[1]))];
  const turns: Motion[] = [];
  const to = (at: Point): BorderChange => ({
    type: "transform",
    motions: [...turns, { type: "move", by: [at[0] - from[0], at[1] - from[1]] }],
  });
  const { preview, again } = borderPreview(space, to);
  const turn = (motion: Motion) => () => {
    turns.push(motion);
    again();
  };
  const at = await space.choose("Move Board Shape: Space rotates, X and Y flip", {
    snap: true,
    preview,
    keys: {
      Space: turn(turning(settings.value.rotationStep, from)),
      "Shift+Space": turn(turning(-settings.value.rotationStep, from)),
      X: turn({ type: "flipX", around: from }),
      Y: turn({ type: "flipY", around: from }),
    },
  });
  if (going()) space.stopTool();
  if (at) await change(space, () => ({ type: "border", change: to(at) }));
}

/** Asks for the points of an object one after another. */
export async function placePath(
  space: Space,
  kind:
    | "line"
    | "polygon"
    | "bezier"
    | "region"
    | "body"
    | "polygonPour"
    | "polygonCutout"
    | "boardCutout"
    | "wire"
    | "bus"
    | "signalHarness"
    | "blanket",
  keepout = false,
) {
  const going = space.startTool();
  const what = keepout ? "keepout region" : kind;
  if (keepout) chooseKeepoutLayer(space);
  const [least, most] = {
    line: [2, Infinity],
    wire: [2, Infinity],
    bus: [2, Infinity],
    signalHarness: [2, Infinity],
    blanket: [3, Infinity],
    polygon: [3, Infinity],
    region: [3, Infinity],
    body: [3, Infinity],
    polygonPour: [3, Infinity],
    polygonCutout: [3, Infinity],
    boardCutout: [3, Infinity],
    bezier: [4, 4],
  }[kind];
  const isSquare = ["line", "wire", "bus", "signalHarness", "blanket"].includes(kind);
  let mode: Corner = isSquare ? "90" : "any";
  if (kind === "polygonPour" || kind === "polygonCutout") {
    mode = "45";
    const layers = signalLayers(space);
    // A cutout can go through all layers.
    if (kind === "polygonCutout") layers.push(MULTI_LAYER);
    if (!layers.includes(space.currentLayer)) space.setLayer(layers[0]);
  }
  if (kind === "boardCutout") mode = "45";
  const path: Path = {
    mode,
    late: false,
    most,
    closed: ["polygon", "region", "polygonPour", "polygonCutout", "boardCutout", "blanket"].includes(kind),
    electrical: kind === "wire",
    tab: () => attempt(showPending(space, what, () => {})),
  };
  while (going()) {
    const points = await askForPath(space, `Place ${nameOf(what)}`, path);
    if (points.length === 0) break;
    if (points.length >= least) {
      const placed = placing(space, what, points);
      await change(space, () => placed, false);
    }
  }
  if (going()) space.stopTool();
}

/** What to ask for, point by point, and what to draw meanwhile. */
const STEPS: Partial<Record<ItemKind, { ask: string[]; draw: (points: Point[]) => Line[] }>> = {
  rectangle: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  roundRectangle: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  textFrame: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  note: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  fill: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  sheetSymbol: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  harnessConnector: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
  port: { ask: ["First End", "Second End"], draw: ([a, b]) => [[a, [b[0], a[1]]]] },
  fullCircle: {
    ask: ["Center", "Radius"],
    draw: ([c, r]) => outline(c, distance(c, r), distance(c, r)),
  },
  arc: { ask: ["Center", "Radius", "Start of Arc", "End of Arc"], draw: drawArc },
  pie: {
    ask: ["Center", "Radius", "Start of Pie", "End of Pie"],
    draw: (points) => [...drawArc(points), ...points.slice(2).map((p): Line => [points[0], p])],
  },
  ellipse: {
    ask: ["Center", "X Radius", "Y Radius"],
    draw: ([c, x, y]) => {
      const rx = Math.abs(x[0] - c[0]);
      return outline(c, rx, y ? Math.abs(y[1] - c[1]) : rx);
    },
  },
};

function drawArc([center, edge, start, end]: Point[]): Line[] {
  const radius = distance(center, edge);
  if (!start) return outline(center, radius, radius);
  return outline(center, radius, radius, angle(center, start), end ? angle(center, end) : undefined);
}

/** Place, Dimension, Linear: two points to measure between, and then where the line goes. */
export async function placeDimension(space: Space) {
  const going = space.startTool();
  const options = { snap: true, electrical: true };
  while (going()) {
    const from = await space.choose("Place Dimension: First Point to Measure", options);
    if (!from) break;
    const to = await space.choose("Place Dimension: Second Point to Measure", {
      ...options,
      preview: (at) => [[from, at]],
    });
    if (!to || distance(from, to) === 0) continue;
    const edit = (line: Point): Edit => ({
      type: "placeDimension",
      dimension: { from, to, line, layer: space.currentLayer, metric: space.units.value === "mm" },
    });
    // Nothing can be measured until the pointer is off the two points.
    const start: Point = [to[0], to[1] + 100];
    const line = await live(space, "Place Dimension: Where the Line Goes", start, edit, {
      hide: [],
      failed: () => {},
    });
    if (line) await attempt(change(space, () => edit(line), false), "Place Dimension");
  }
  if (going()) space.stopTool();
}

/** Place, Arc, Arc (Edge): a quarter of a circle, from its start to its end. */
export async function placeArcByEdge(space: Space) {
  const going = space.startTool();
  const electrical = ELECTRICAL.has("arc");
  const keys = {
    Tab: () => {
      showPanel("properties");
      attempt(showPending(space, "arc", () => {}));
    },
  };
  while (going()) {
    const start = await space.choose("Place Arc: Start of Arc", { snap: true, electrical, keys });
    if (!start) break;
    const points = (end: Point): Point[] => [quarterCenter(start, end), start, start, end];
    const end = await space.choose("Place Arc: End of Arc", {
      snap: true,
      electrical,
      preview: (at) => (distance(start, at) > 0 ? drawArc(points(at)) : []),
      keys,
    });
    if (!end || distance(start, end) === 0) continue;
    const placed = placing(space, "arc", points(end));
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

export async function placeShape(space: Space, kind: ItemKind, keepout = false) {
  const going = space.startTool();
  const what = keepout ? "keepout fill" : kind;
  if (keepout) chooseKeepoutLayer(space);
  const { ask, draw } = STEPS[kind]!;
  while (going()) {
    const points: Point[] = [];
    for (const wanted of ask) {
      const at = await space.choose(`Place ${nameOf(what)}: ${wanted}`, {
        snap: true,
        electrical: ELECTRICAL.has(kind),
        preview: (at) => (points.length > 0 ? draw([...points, at]) : []),
        keys: {
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, what, () => {}));
          },
        },
      });
      if (!at) break;
      points.push(at);
    }
    if (points.length === 0) break;
    // Nothing without a size.
    if (points.length < ask.length || distance(points[0], points[1]) === 0) continue;
    const placed = placing(space, what, points);
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** The components that are completely in an area. */
async function componentsIn(space: Space, area: Rect): Promise<number[]> {
  const found = await api.selectArea(space.place, area, false, space.clickable());
  if (found.length === 0) return [];
  const { objects } = await api.describe(space.place, found);
  return objects.filter((o) => o.kind === "Component").map((o) => o.object);
}

/** Adds rooms by their outlines, until the user cancels. Components inside belong to them. */
export async function placeRoom(space: Space, shape: "rectangle" | "polygon") {
  const going = space.startTool();
  const path: Path = {
    mode: "90",
    late: false,
    most: Infinity,
    closed: true,
    electrical: false,
    tab: () => {},
  };
  while (going()) {
    let points: Point[];
    if (shape === "polygon") {
      points = await askForPath(space, "Place Room", path);
      if (points.length === 0) break;
      if (points.length < 3) continue;
    } else {
      const a = await space.choose("Place Room: First Corner", { snap: true });
      if (!a) break;
      const b = await space.choose("Place Room: Second Corner", {
        snap: true,
        preview: (at) => box(a, at),
      });
      if (!b) continue;
      if (a[0] === b[0] || a[1] === b[1]) continue;
      points = [a, [b[0], a[1]], b, [a[0], b[1]]];
    }
    const [x, y] = [points.map((p) => p[0]), points.map((p) => p[1])];
    const area: Rect = [Math.min(...x), Math.min(...y), Math.max(...x), Math.max(...y)];
    const objects = await componentsIn(space, area);
    await change(space, () => ({ type: "room", points, objects }));
  }
  if (going()) space.stopTool();
}

/** Makes a room that is just large enough for the selected components. */
export async function roomFromSelection(space: Space) {
  const { objects, bounds } = space.selection.value ?? {};
  const components = objects?.filter((o) => o.kind === "Component").map((o) => o.object) ?? [];
  if (components.length === 0 || !bounds) throw "Select the components for the room first";
  const [left, bottom, right, top] = bounds;
  const points: Point[] = [[left, bottom], [right, bottom], [right, top], [left, top]];
  await change(space, () => ({ type: "room", points, objects: components }));
}

/** Moves objects with the pointer, which holds them at a point. */
export async function moveObjects(
  space: Space,
  objects: readonly number[],
  at: Point,
  keepWires = false,
  grabbed = false,
) {
  const wanted = await movable(space, objects);
  if (wanted.length === 0) return;
  const same = wanted.every((o) => space.selectedObjects.includes(o));
  if (!same || space.selectedObjects.length !== wanted.length) attempt(space.select(wanted));
  if (keepWires && space.kind === "schematic") return dragObjects(space, wanted, at);
  const board = space.kind === "board";
  if (board && (keepWires || grabbed)) {
    // As in Altium, tracks and vias stay connected when they are dragged, and components only when
    // the user asks for it.
    if (wanted.length === 1 && (await dragTrack(space, wanted[0], at))) return;
    const isVia = async () => (await api.describe(space.place, wanted)).objects[0]?.kind === "Via";
    if (keepWires || (wanted.length === 1 && (await isVia()))) return dragObjects(space, wanted, at);
  }
  const from = await heldAt(space, wanted, at);
  const { objects: chosen, members } = await api.describe(space.place, wanted);
  // On a board, what belongs to a component moves with all of it. On a sheet, pins and texts go with their part.
  const hide = board ? await api.followers(space.place, wanted) : members;
  const moved = await float(space, {
    prompt: board ? "Move: Space rotates, L flips to the other side" : "Move: Space rotates, X and Y flip",
    from: () => from,
    hold: heldFrom(at, from),
    edit: (motions, side) => ({ type: "transform", objects: wanted, motions, side }),
    hide,
    sides: board,
    solid: board && chosen.some((o) => o.kind === "Component" || o.owner !== null),
  });
  if (moved?.type === "transform" && moved.motions.length > 0) await change(space, () => moved);
}

/**
 * Altium moves the pointer to where an object is held. We can't, so the object stays where it is, and the
 * distance between the two stays the same.
 */
const heldFrom = (at: Point, from: Point): Point => [from[0] - at[0], from[1] - at[1]];

/**
 * Where the pointer holds what is moved. With Snap To Center, a component is held where it is known
 * to be, and a pad or via in its middle, so that these land on the grid.
 */
async function heldAt(space: Space, objects: number[], at: Point): Promise<Point> {
  const usual = space.snapped(at);
  if (space.kind !== "board" || !settings.value.snapToCenter || objects.length !== 1) return usual;
  let found = await api.describe(space.place, objects);
  const { owner = null, kind = "" } = found.objects[0] ?? {};
  const isText = ["Designator", "Comment", "Text"].includes(kind);
  // Texts of a component move by themselves.
  if (owner !== null && !isText) {
    // A pad takes its component along.
    const components = await api.named(space.place, ["Component"]);
    const all = components.find(([, name]) => name === owner);
    if (all) found = await api.describe(space.place, [all[0]]);
  }
  if (!isText && !["Component", "Pad", "Via"].includes(found.objects[0]?.kind)) return usual;
  return ownPlace(space, found.sections) ?? usual;
}

/** The position that one object is known by. */
function ownPlace(space: Space, sections: Section[] = []): Point | null {
  const rows = sections.flatMap((section) => section.rows);
  const isPlace = /^(Location|\(X\/Y\))$/;
  const own = rows.find((r) => r.value.type === "point" && isPlace.test(r.name))?.value;
  if (own?.type !== "point") return null;
  const { origin } = space.info;
  return [own.value[0] - origin[0], own.value[1] - origin[1]];
}

/** Asks before something that is locked changes. */
async function mayChange(space: Space, objects: number[]): Promise<boolean> {
  if (space.kind !== "board" || objects.length === 0) return true;
  const { length } = await api.locked(space.place, objects);
  if (length === 0) return true;
  const what = length === 1 ? "An object is locked" : `${length} objects are locked`;
  const answer = await askYesNo("Confirm", `${what}. Do you want to continue?`);
  // The button may have been let go while the question was open.
  space.forgetEarly();
  return answer;
}

/** Those of some objects that are to be moved: what is locked stays, or the user is asked about it. */
async function movable(space: Space, objects: readonly number[]): Promise<number[]> {
  const all = [...objects];
  if (space.kind === "board" && settings.value.protectLocked && all.length > 0) {
    const locked = new Set(await api.locked(space.place, all));
    return all.filter((o) => !locked.has(o));
  }
  return (await mayChange(space, all)) ? all : [];
}

/** Moves objects while wires or tracks stay attached, which change shape with every step. */
async function dragObjects(space: Space, objects: number[], at: Point) {
  const from = await heldAt(space, objects, at);
  const turns: Turn[] = [];
  const edit = (to: Point): Edit => {
    const motions = turns.map((turn) => turn(from));
    motions.push({ type: "move", by: [to[0] - from[0], to[1] - from[1]] });
    return { type: "transform", objects, motions, keep: true };
  };
  const wires = api.followers(space.place, objects);
  const { members } = await api.describe(space.place, objects);
  const turn = (way: 1 | -1) => () => {
    turns.push((around) => spaceTurn(space, way, around));
    changed = true;
  };
  let changed = false;
  const to = await live(space, "Drag: Space rotates", from, edit, {
    hide: [...members, ...(await wires)],
    hold: heldFrom(at, from),
    keys: { Space: turn(1), "Shift+Space": turn(-1) },
    changed: () => {
      const now = changed;
      changed = false;
      return now;
    },
  });
  const moved = to && (to[0] !== from[0] || to[1] !== from[1]);
  if (to && (moved || turns.length > 0)) await change(space, () => edit(to));
}

/** Kept from one drag to the next. */
let dragging: Conflicts = "push";

/**
 * Moves a track sideways while it stays connected, and pushes others away. Returns false for
 * anything but tracks, and for tracks that something along the way holds in place.
 */
async function dragTrack(space: Space, object: number, at: Point): Promise<boolean> {
  const { objects } = await api.describe(space.place, [object]);
  if (objects[0]?.kind !== "Track") return false;
  const from = space.snapped(at);
  const edit = (to: Point): Edit => ({
    type: "drag",
    dragged: { object, from, to, conflicts: dragging },
  });
  try {
    await api.preview(space.place, edit(from));
  } catch {
    return false;
  }
  let changed = false;
  const prompt = () => {
    space.mode.value = CONFLICTS[dragging];
    return `Drag Track: ${CONFLICTS[dragging]} (Shift+R changes the mode)`;
  };
  const to = await live(space, prompt(), from, edit, {
    hide: [],
    bright: true,
    keys: {
      "Shift+R": () => {
        dragging = MODES[(MODES.indexOf(dragging) + 1) % MODES.length];
        changed = true;
        space.prompt.value = prompt();
      },
    },
    changed: () => {
      const now = changed;
      changed = false;
      return now;
    },
  });
  if (to && (to[0] !== from[0] || to[1] !== from[1])) await change(space, () => edit(to), false);
  return true;
}

interface Live {
  hide: readonly number[];
  /** From the pointer to where the objects are held. */
  hold?: Point;
  /** Whether to draw it like something selected, so that it stands out from copper of its layer. */
  bright?: boolean;
  layerChanged?: () => void;
  /** Whether pads and tracks attract the pointer. */
  electrical?: boolean;
  keys?: Record<string, () => void>;
  /** Whether something other than the pointer changed since the last time. */
  changed?: () => boolean;
  /** What to do if there is nothing to show, with the reason, and with null once there is. */
  failed?: (reason: string | null) => void;
}

/** Shows what a change does as the pointer moves, until the user clicks or lets go. */
async function live(
  space: Space,
  prompt: string,
  start: Point,
  edit: (to: Point) => Edit,
  { hide, hold, bright, layerChanged, keys, electrical, changed = () => false, failed }: Live,
): Promise<Point | null> {
  let shapes: Ghost | null = null;
  let shown = start;
  let loading = false;
  let ended = false;
  const load = async (at: Point) => {
    loading = true;
    try {
      const { scene, hidden } = await api.preview(space.place, edit(at));
      if (ended) return;
      shapes = new Ghost(scene, bright);
      space.hide([...hide, ...hidden]);
      failed?.(null);
    } catch (error) {
      if (ended) return;
      if (!failed) throw error;
      shapes = null;
      space.hide(hide);
      failed(reason(error));
    } finally {
      loading = false;
    }
    shown = at;
    space.redraw();
  };
  attempt(load(start));
  const chosen = await space.choose(prompt, {
    snap: true,
    electrical,
    hide,
    hold,
    layerChanged,
    keys,
    ghost: (at) => {
      const moved = at[0] !== shown[0] || at[1] !== shown[1];
      if (!loading && (moved || changed())) attempt(load(at));
      return shapes && { shapes, from: at };
    },
  });
  ended = true;
  return chosen;
}

/**
 * Moves one of an object's handles with the pointer. On a side of a polygon, Ctrl makes a corner there,
 * and Delete takes away the corner that is held.
 */
export async function reshape(space: Space, object: number, handle: number, control = false) {
  const { handles = [], sides = 0 } = space.selection.value ?? {};
  const isSide = handle >= handles.length - sides;
  const edit = (to: Point): Edit =>
    isSide && control
      ? { type: "splitSide", object, handle, to }
      : { type: "reshape", object, handle, to };
  const start = space.snapped(space.pointer.value);
  if (!(await mayChange(space, [object]))) return;
  let isGone = false;
  const at = await live(space, "Reshape", start, edit, {
    // The copper of a polygon stays until it is poured again.
    hide: sides > 0 ? [] : [object],
    keys: {
      Delete: () => {
        if (sides === 0 || isSide) return;
        isGone = true;
        space.cancelPick();
      },
    },
  });
  if (isGone) await change(space, () => ({ type: "removeCorner", object, handle }));
  else if (at && (at[0] !== start[0] || at[1] !== start[1])) await change(space, () => edit(at));
}

/**
 * Edit, Move, Break Track and Drag Track End: takes one track after another. It is broken where it is held, or
 * the end that is nearer moves. Its other ends stay.
 */
export async function moveTrack(space: Space, breaks: boolean) {
  const name = breaks ? "Break Track" : "Drag Track End";
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(`${name}: Choose a Track`);
    if (!at) break;
    const object = (await space.hit(at)).find((o) => o.kind === "Track")?.object;
    if (object === undefined || !going() || !(await mayChange(space, [object]))) continue;
    await space.select([object]);
    const ends = space.selection.value?.handles ?? [];
    if (ends.length < 2) continue;
    const far = ends.map(([x, y]) => Math.hypot(x - at[0], y - at[1]));
    const handle = far[0] <= far[1] ? 0 : 1;
    const edit = (to: Point): Edit =>
      breaks ? { type: "breakTrack", object, to } : { type: "reshape", object, handle, to };
    const start = breaks ? space.snapped(at) : ends[handle];
    const to = await live(space, name, start, edit, { hide: [object], electrical: true });
    if (to) await attempt(change(space, () => edit(to)), name);
  }
  if (going()) space.stopTool();
}

/** Edit, Move, Move: takes one object after another, of one kind or of any. */
export async function moveOne(space: Space, keepWires = false, kind?: string) {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(`Choose ${kind ?? "Object"} to ${keepWires ? "Drag" : "Move"}`);
    if (!at) break;
    const hits = await space.hit(at);
    const object = hits.find((o) => !kind || o.kind === kind)?.object ?? null;
    if (object !== null && going()) await moveObjects(space, [object], at, keepWires);
  }
}

export async function moveSelection(space: Space, keepWires = false) {
  if (space.selectedObjects.length === 0) return;
  space.startTool();
  const at = await space.choose("Choose Reference Point", { snap: true });
  if (at) await moveObjects(space, space.selectedObjects, at, keepWires);
}

export function deleteSelection(space: Space) {
  return change(space, async () => {
    const objects = [...space.selectedObjects];
    if (objects.length === 0 || !(await mayChange(space, objects))) return null;
    return { type: "delete", objects };
  });
}

/** Edit, Delete: deletes one object after another. */
export async function deleteEach(space: Space) {
  if (space.selectedObjects.length > 0) return deleteSelection(space);
  const going = space.startTool();
  while (going()) {
    const at = await space.choose("Choose Object to Delete");
    if (!at) break;
    const object = await space.objectAt(at);
    if (object === null || !(await mayChange(space, [object]))) continue;
    await change(space, () => ({ type: "delete", objects: [object] }));
  }
}

/**
 * Puts what is clicked in front of everything else or behind it, or next to a second object, until the
 * user cancels. A selected object is taken at once.
 */
export async function restack(space: Space, front: boolean, next = false) {
  const command = `${front ? "Bring To Front" : "Send To Back"}${next ? " Of" : ""}`;
  const going = space.startTool();
  const find = async (question: string) => {
    for (;;) {
      const at = await space.choose(`${command}: ${question}`);
      if (!at) return null;
      const object = await space.objectAt(at);
      if (object !== null) return object;
    }
  };
  const [selected, ...others] = space.selectedObjects;
  let object = selected !== undefined && others.length === 0 ? selected : null;
  const isGiven = object !== null;
  while (going()) {
    object ??= await find("Choose Object");
    if (object === null) break;
    const target = next ? await find("Choose Target") : null;
    if (next && target === null) break;
    const objects = target === null ? [object] : [object, target];
    if (await mayChange(space, [object])) {
      await change(space, () => ({ type: "restack", objects, front }));
    }
    object = null;
    if (isGiven) break;
  }
  if (going()) space.stopTool();
}

/** Changes the selection without the pointer: turning it in place, or moving it a little. */
export function transformSelection(
  space: Space,
  motion: (middle: Point) => Motion,
  /** Whether it goes to the other side of the board. */
  side = false,
) {
  return change(space, async () => {
    const { bounds, sections } = space.selection.value ?? {};
    const objects = bounds ? await movable(space, space.selectedObjects) : [];
    if (!bounds || objects.length === 0) return null;
    let middle = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
    // One object stays where it is, by the position it is known by.
    if (objects.length === 1) middle = ownPlace(space, sections) ?? middle;
    return { type: "transform", objects, motions: [motion(middle)], side };
  });
}

/** Moves the selection by steps of the snap grid. */
export function nudge(space: Space, x: number, y: number) {
  const pitch = space.snapPitch.value;
  return transformSelection(space, () => ({ type: "move", by: [x * pitch, y * pitch] }));
}

/** Lines up the selection. On a board, the user says which object the others are centered on. */
export async function arrange(space: Space, how: Arrangement) {
  const wanted = [...space.selectedObjects];
  if (wanted.length === 0) return;
  const chosen = { ...how };
  const centers = how.horizontal === "center" || how.vertical === "center";
  if (centers && space.editor === "pcb") {
    const going = space.startTool();
    while (chosen.reference === undefined) {
      const at = await space.choose("Choose Reference Object");
      if (!at || !going()) return;
      const found = (await space.hit(at)).find((o) => wanted.includes(o.object));
      chosen.reference = found?.object;
    }
    if (!going()) return;
  }
  // The selection may have changed while the user was choosing.
  await change(space, async () => {
    const objects = [...space.selectedObjects];
    if (objects.length === 0 || !(await mayChange(space, objects))) return null;
    return { type: "arrange", objects, how: chosen };
  });
}

/** Where the last copied objects were held. */
let held: Point = [0, 0];
/** Whether there is a component of a board among them, which can't be mirrored. */
let heldSolid = false;

export async function copySelection(space: Space): Promise<boolean> {
  const { bounds, objects } = space.selection.value ?? {};
  const wanted = [...space.selectedObjects];
  if (wanted.length === 0 || !bounds) return false;
  let from = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
  if (space.editor === "pcb") {
    // As in Altium, which asks for this on boards but not on sheets.
    const going = space.startTool();
    const electrical = space.kind === "board";
    const at = await space.choose("Choose Reference Point", { snap: true, electrical });
    if (going()) space.stopTool();
    if (!at) return false;
    from = at;
  }
  await api.copy(space.place, wanted);
  held = from;
  heldSolid = space.kind === "board" && !!objects?.some((o) => o.kind === "Component" || o.owner !== null);
  return true;
}

export async function cutSelection(space: Space) {
  if (await copySelection(space)) await deleteSelection(space);
}

export async function paste(space: Space, again = false, how?: PasteOptions) {
  const going = space.startTool();
  while (going()) {
    const edit = (motions: Motion[]): Edit =>
      how ? { type: "pasteSpecial", motions, how } : { type: "paste", motions };
    const solid = space.kind === "board" && heldSolid;
    const pasted = await float(space, { prompt: "Paste", from: () => held, edit, solid });
    if (!pasted) break;
    await change(space, () => pasted);
    if (!again) break;
  }
}

/** Edit, Paste Special, Paste Array: after the dialog, asks where. */
export async function pasteArray(space: Space, layout: ArrayLayout, how: PasteOptions, step: number) {
  const going = space.startTool();
  const center = layout.type === "circular" ? await space.choose("Select Center of Circular Array", { snap: true }) : null;
  if (going() && (center || layout.type === "linear")) {
    const start = await space.choose("Select Starting Point for Array", { snap: true });
    if (start) await change(space, () => ({ type: "pasteArray", each: motionsOf(layout, held, start, center), how, step }));
  }
  if (going()) space.stopTool();
}

/** Edit, Break Wire: takes away the side of a wire that is clicked on, one after another. */
export async function breakWire(space: Space) {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose("Select Wire to Break");
    if (!at) break;
    const object = await space.objectAt(at);
    if (object === null) continue;
    await attempt(change(space, () => ({ type: "breakWire", object, at }), false), "Break Wire");
  }
  if (going()) space.stopTool();
}

/** Edit, Slice Tracks: along lines, one after another. */
export async function sliceTracks(space: Space) {
  const going = space.startTool();
  while (going()) {
    const from = await space.choose("Slice Tracks: Start of the Line");
    if (!from) break;
    const to = await space.choose("Slice Tracks: End of the Line", { preview: (at) => [[from, at]] });
    if (!to) break;
    await attempt(change(space, () => ({ type: "slice", from, to, layer: null }), false), "Slice Tracks");
  }
  if (going()) space.stopTool();
}

/** Edit, Smart Paste, after the dialog. */
export async function smartPaste(space: Space, how: SmartPaste) {
  space.startTool();
  // What is new begins at the origin, and copies are held where they were taken.
  const isCopy = how.pasteAs === "themselves" && how.lines.length === 0;
  const from = (): Point => (isCopy ? held : [0, 0]);
  const edit = (motions: Motion[]): Edit => ({ type: "smartPaste", how, motions });
  const pasted = await float(space, { prompt: "Smart Paste", from, edit });
  if (pasted) await change(space, () => pasted);
}

/** Edit, Duplicate: puts a copy next to the original. */
export async function duplicate(space: Space) {
  if (!(await copySelection(space))) return;
  const by: Point = [space.snapPitch.value, -space.snapPitch.value];
  await change(space, () => ({ type: "paste", motions: [{ type: "move", by }] }));
}

/** Edit, Rubber Stamp: copies the selection and places it until the user cancels. */
export async function stamp(space: Space) {
  if (await copySelection(space)) await paste(space, true);
}

/** Edit, Set Reference: moves everything so that a point becomes the footprint's origin. */
export async function setReference(space: Space, to: "pin1" | "center" | "location") {
  const all: Rect = [-1e9, -1e9, 1e9, 1e9];
  const layers = space.info.layers.map((l) => l.id);
  let at: Point | null;
  if (to === "location") {
    space.startTool();
    at = await space.choose("Choose Reference Point", { snap: true });
  } else {
    const everything = await api.selectArea(space.place, all, true, layers);
    const pads = space.info.pads.filter((pad) => to === "center" || pad.name === "1");
    const objects = pads.length > 0 ? pads.map((p) => p.object) : everything;
    const { bounds } = await api.describe(space.place, objects);
    at = bounds && [(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2];
  }
  if (!at) return;
  const by: Point = [-at[0], -at[1]];
  await change(space, () => {
    const objects = space.info.objects;
    if (objects === 0) return null;
    const every = Array.from({ length: objects }, (_, i) => i);
    return { type: "transform", objects: every, motions: [{ type: "move", by }] };
  }, false);
}
