// Placing, moving and copying objects, with the keys Altium uses for them.

import {
  api,
  type Edit,
  type ItemKind,
  type Motion,
  type Point,
  type Rect,
  type Section,
  type Value,
} from "./api";
import { attempt, change, showPanel } from "./app";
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
} from "./geometry";
import { Ghost } from "./renderer";
import type { Space } from "./space";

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
  pad: "Pad",
  via: "Via",
  track: "Track",
  fill: "Fill",
  region: "Region",
  pcbText: "String",
};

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

function fieldsOf(space: Space, kind: ItemKind): Fields {
  // Arcs in symbols and in footprints have different fields.
  const key = `${space.editor} ${kind}`;
  let fields = remembered.get(key);
  if (!fields) remembered.set(key, (fields = new Map()));
  return fields;
}

function placing(space: Space, kind: ItemKind, points: Point[], motions: Motion[] = []): Edit {
  const fields = new Map(fieldsOf(space, kind));
  // Pads and vias go through the board unless the user says otherwise.
  if (space.editor === "pcb" && kind !== "pad" && kind !== "via") {
    fields.set("Layer", { type: "choice", value: space.currentLayer });
  }
  return { type: "place", item: { kind, points, motions, fields: [...fields] } };
}

/** Kinds that hang from the pointer while they are placed. */
const SINGLE = new Set<ItemKind>(["pin", "text", "pad", "via", "pcbText"]);

/** Shows the properties of the object being placed, as Tab does. */
async function showPending(space: Space, kind: ItemKind, changed: () => void) {
  const points = SINGLE.has(kind) ? SAMPLE.slice(0, 1) : SAMPLE;
  const going = space.choosing;
  const sections = await api.previewProperties(space.place, placing(space, kind, points));
  if (!going || !space.choosing) return;
  const changeable = (section: Section) => ({
    ...section,
    rows: section.rows.filter((row) => row.field && !PLACED.has(row.field.key.replace(/\d+$/, ""))),
  });
  space.pending.value = {
    title: NAMES[kind],
    sections: sections.map(changeable).filter((s) => s.rows.length > 0),
    set: (key, value) => {
      if (key === "Layer" && value.type === "choice" && kind !== "pad") space.setLayer(value.value);
      else fieldsOf(space, kind).set(key, value);
      changed();
      attempt(showPending(space, kind, changed));
    },
  };
}

interface Floating {
  prompt: string;
  /** Where the pointer holds the objects. */
  from: () => Point;
  /** The change to make, given how the objects were turned and moved. */
  edit: (motions: Motion[]) => Edit;
  hide?: readonly number[];
  /** For new objects, their kind. */
  kind?: ItemKind;
  /** How the objects are turned already. The user's turns are added to it. */
  turns?: Turn[];
}

/** One press of Space, X or Y. */
type Turn = (around: Point) => Motion;

/** Lets objects follow the pointer until the user clicks. Gives null if they cancel. */
async function float(space: Space, options: Floating): Promise<Motion[] | null> {
  const { prompt, edit, kind, hide } = options;
  const turns = options.turns ?? [];
  const motions = () => turns.map((turn) => turn(options.from()));
  let shapes: Ghost | null = null;
  let latest = 0;
  const load = async () => {
    const mine = ++latest;
    const scene = await api.preview(space.place, edit(motions()));
    if (mine !== latest) return;
    shapes = new Ghost(scene);
    space.redraw();
  };
  const turn = (turn: Turn) => {
    turns.push(turn);
    attempt(load());
  };
  const keys: Record<string, () => void> = {
    Space: () => turn((around) => ({ type: "turn", quarters: 1, around })),
    "Shift+Space": () => turn((around) => ({ type: "turn", quarters: 3, around })),
    X: () => turn((around) => ({ type: "flipX", around })),
    Y: () => turn((around) => ({ type: "flipY", around })),
  };
  if (kind) {
    keys.Tab = () => {
      showPanel("properties");
      attempt(showPending(space, kind, () => attempt(load())));
    };
  }
  attempt(load());
  const at = await space.choose(prompt, {
    snap: true,
    keys,
    hide,
    ghost: () => (shapes ? { shapes, from: options.from() } : null),
  });
  latest = -1;
  if (!at) return null;
  const by: Point = [at[0] - options.from()[0], at[1] - options.from()[1]];
  return by[0] === 0 && by[1] === 0 ? motions() : [...motions(), { type: "move", by }];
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
    const motions = await float(space, { prompt: "Place Pin", from, edit, kind: "pin", turns });
    if (!motions) break;
    const placed = edit(motions);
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
    const motions = await float(space, { prompt, from, edit, kind, turns });
    if (!motions) break;
    const placed = edit(motions);
    next();
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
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

/** Places a track with each click, starting where the last one ended. */
export async function placeTracks(space: Space) {
  const going = space.startTool();
  let mode: Corner = "45";
  let late = false;
  while (going()) {
    let last: Point | null = null;
    for (;;) {
      const from: Point | null = last;
      const path = (at: Point) => (from ? [from, ...corner(from, at, mode, late), at] : []);
      const at = await space.choose(from ? "Place Track" : "Place Track: Start", {
        snap: true,
        preview: (at) => joined(path(at)),
        keys: {
          Space: () => (late = !late),
          "Shift+Space": () => (mode = CORNERS[(CORNERS.indexOf(mode) + 1) % CORNERS.length]),
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, "track", () => {}));
          },
        },
      });
      if (!at) break;
      for (const points of joined(path(at))) {
        if (distance(...points) === 0) continue;
        const placed = placing(space, "track", points);
        await change(space, () => placed, false);
      }
      last = at;
    }
    if (last === null) break;
  }
  if (going()) space.stopTool();
}

/** Asks for the points of an object one after another. */
export async function placePath(space: Space, kind: "line" | "polygon" | "bezier" | "region") {
  const going = space.startTool();
  const [least, most] = {
    line: [2, Infinity],
    polygon: [3, Infinity],
    region: [3, Infinity],
    bezier: [4, 4],
  }[kind];
  let mode: Corner = kind === "line" ? "90" : "any";
  let late = false;
  const closed = kind === "polygon" || kind === "region";
  while (going()) {
    let points: Point[] = [];
    while (points.length < most) {
      const between = (at: Point) => {
        const last = points.at(-1);
        return last ? corner(last, at, mode, late) : [];
      };
      const at = await space.choose(`Place ${NAMES[kind]}`, {
        snap: true,
        preview: (at) => {
          const all = [...points, ...between(at), at];
          return joined(closed && all.length > 2 ? [...all, all[0]] : all);
        },
        keys: {
          Space: () => (late = !late),
          "Shift+Space": () => (mode = CORNERS[(CORNERS.indexOf(mode) + 1) % CORNERS.length]),
          Backspace: () => points.pop(),
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, kind, () => {}));
          },
        },
      });
      if (!at) break;
      const last = points.at(-1);
      // Clicking the last point again adds nothing.
      if (last && last[0] === at[0] && last[1] === at[1]) continue;
      points = [...points, ...between(at), at];
    }
    if (points.length === 0) break;
    if (points.length >= least) {
      const placed = placing(space, kind, points);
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
  fill: { ask: ["First Corner", "Second Corner"], draw: ([a, b]) => box(a, b) },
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

export async function placeShape(space: Space, kind: ItemKind) {
  const going = space.startTool();
  const { ask, draw } = STEPS[kind]!;
  while (going()) {
    const points: Point[] = [];
    for (const wanted of ask) {
      const at = await space.choose(`Place ${NAMES[kind]}: ${wanted}`, {
        snap: true,
        preview: (at) => (points.length > 0 ? draw([...points, at]) : []),
        keys: {
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, kind, () => {}));
          },
        },
      });
      if (!at) break;
      points.push(at);
    }
    if (points.length === 0) break;
    // Nothing without a size.
    if (points.length < ask.length || distance(points[0], points[1]) === 0) continue;
    const placed = placing(space, kind, points);
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Moves objects with the pointer, which holds them at a point. */
export async function moveObjects(space: Space, objects: readonly number[], at: Point) {
  const wanted = [...objects];
  const from = space.snapped(at);
  const edit = (motions: Motion[]): Edit => ({ type: "transform", objects: wanted, motions });
  const moving = float(space, {
    prompt: "Move: Space rotates, X and Y flip",
    from: () => from,
    edit,
    hide: wanted,
  });
  const same = wanted.every((o) => space.selectedObjects.includes(o));
  if (!same || space.selectedObjects.length !== wanted.length) attempt(space.select(wanted));
  const motions = await moving;
  if (motions && motions.length > 0) await change(space, () => edit(motions));
}

/** Moves one of an object's handles with the pointer. */
export async function reshape(space: Space, object: number, handle: number) {
  const edit = (to: Point): Edit => ({ type: "reshape", object, handle, to });
  const start = space.snapped(space.pointer.value);
  let shapes: Ghost | null = null;
  let shown: Point = start;
  let loading = false;
  // The shape changes with every step of the pointer, so it is drawn anew each time.
  const load = async (at: Point) => {
    loading = true;
    try {
      shapes = new Ghost(await api.preview(space.place, edit(at)));
    } finally {
      loading = false;
    }
    shown = at;
    space.redraw();
  };
  const same = (a: Point, b: Point) => a[0] === b[0] && a[1] === b[1];
  attempt(load(start));
  const at = await space.choose("Reshape", {
    snap: true,
    hide: [object],
    ghost: (at) => {
      if (!loading && !same(at, shown)) attempt(load(at));
      return shapes && { shapes, from: at };
    },
  });
  if (at && !same(at, start)) await change(space, () => edit(at));
}

/** Edit, Move, Move: takes one object after another. */
export async function moveOne(space: Space) {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose("Choose Object to Move");
    if (!at) break;
    const object = await space.objectAt(at);
    if (object !== null && going()) await moveObjects(space, [object], at);
  }
}

export async function moveSelection(space: Space) {
  if (space.selectedObjects.length === 0) return;
  space.startTool();
  const at = await space.choose("Choose Reference Point", { snap: true });
  if (at) await moveObjects(space, space.selectedObjects, at);
}

export function deleteSelection(space: Space) {
  return change(space, () => {
    const objects = [...space.selectedObjects];
    return objects.length > 0 ? { type: "delete", objects } : null;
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
    if (object !== null) await change(space, () => ({ type: "delete", objects: [object] }));
  }
}

/** Changes the selection without the pointer: turning it in place, or moving it a little. */
export function transformSelection(space: Space, motion: (middle: Point) => Motion) {
  return change(space, () => {
    const { bounds } = space.selection.value ?? {};
    const objects = [...space.selectedObjects];
    if (objects.length === 0 || !bounds) return null;
    const middle = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
    return { type: "transform", objects, motions: [motion(middle)] };
  });
}

/** Moves the selection by steps of the snap grid. */
export function nudge(space: Space, x: number, y: number) {
  const pitch = space.snapPitch.value;
  return transformSelection(space, () => ({ type: "move", by: [x * pitch, y * pitch] }));
}

/** Where the last copied objects were held. */
let held: Point = [0, 0];

export async function copySelection(space: Space): Promise<boolean> {
  const { bounds } = space.selection.value ?? {};
  if (space.selectedObjects.length === 0 || !bounds) return false;
  await api.copy(space.place, [...space.selectedObjects]);
  held = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
  return true;
}

export async function cutSelection(space: Space) {
  if (await copySelection(space)) await deleteSelection(space);
}

export async function paste(space: Space, again = false) {
  const going = space.startTool();
  while (going()) {
    const edit = (motions: Motion[]): Edit => ({ type: "paste", motions });
    const motions = await float(space, { prompt: "Paste", from: () => held, edit });
    if (!motions) break;
    await change(space, () => edit(motions));
    if (!again) break;
  }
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
