// Drawing with several clicks: lines, areas, arcs, dimensions, rooms.

import { api, type Edit, type ItemKind, type Point, type Rect } from "../api";
import { attempt, change, showPanel } from "../app";
import {
  angle,
  box,
  corner,
  type Corner,
  CORNERS,
  distance,
  joined,
  type Line,
  outline,
  quarterCenter,
} from "../geometry";
import { MULTI_LAYER, type Space } from "../space";
import { chooseKeepoutLayer, ELECTRICAL, nameOf, placing, showPending } from "./items";
import { live } from "./live";
import { signalLayers } from "./route";
import { t } from "../language";

/** How the user draws a path. Space and Shift+Space change the corners, also of the next one. */
export interface Path {
  mode: Corner;
  /** Whether the slanted piece comes last. */
  late: boolean;
  /** How many points to ask for at most. */
  most: number;
  closed: boolean;
  /** Whether it ends where it reaches something to connect to. */
  electrical?: boolean;
  /** A line that the path begins and ends on. It attracts the pointer. */
  border?: { pull: (at: Point) => Point | null; has: (at: Point) => boolean };
  /** What else to show, given all points with the pointer's. */
  outcome?: (points: Point[]) => Line[];
  tab?: () => void;
}

/** Asks for points until the user has enough of them. */
export async function askForPath(space: Space, prompt: string, path: Path): Promise<Point[]> {
  let points: Point[] = [];
  const between = (at: Point) => {
    const last = points.at(-1);
    return last ? corner(last, at, path.mode, path.late) : [];
  };
  while (points.length < path.most) {
    const at = await space.choose(prompt, {
      snap: true,
      electrical: path.electrical,
      pull: path.border?.pull,
      preview: (at) => {
        const all = [...points, ...between(at), at];
        const lines = joined(path.closed && all.length > 2 ? [...all, all[0]] : all);
        return [...lines, ...(path.outcome?.(all) ?? [])];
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
    if (!last && path.border && !path.border.has(at)) continue;
    points = [...points, ...between(at), at];
    if (last && path.border?.has(at)) break;
    if (path.electrical && last && (await api.connection(space.place, at, 1))) break;
  }
  return points;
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
    | "blanket"
    | "ordinateDimension",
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
    // What is zero, at least one point to measure, and where the numbers are.
    ordinateDimension: [3, Infinity],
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
    const points = await askForPath(space, t("Place {what}", { what: nameOf(what) }), path);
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
  rectangle: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  roundRectangle: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  textFrame: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  note: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  fill: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  sheetSymbol: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  harnessConnector: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  port: { ask: [t("First End"), t("Second End")], draw: ([a, b]) => [[a, [b[0], a[1]]]] },
  // In drawings of a board. Points near corners and edges of a view are tied to them.
  callout: { ask: [t("Point at the Object"), t("Place of the Text")], draw: ([a, b]) => [[a, b]] },
  linearDimension: {
    ask: [t("First Point to Measure"), t("Second Point to Measure"), t("Place of the Line")],
    draw: (points) => points.slice(1).map((p, i): Line => [points[i], p]),
  },
  radialDimension: { ask: [t("Arc or Hole"), t("Place of the Text")], draw: ([a, b]) => [[a, b]] },
  diametralDimension: { ask: [t("Arc or Hole"), t("Place of the Text")], draw: ([a, b]) => [[a, b]] },
  angularDimension: {
    ask: [t("First Edge"), t("Second Edge"), t("Place of the Text")],
    draw: (points) => points.slice(1).map((p, i): Line => [points[i], p]),
  },
  detailView: {
    ask: [t("Center"), t("Radius"), t("Place of the View")],
    draw: ([c, r]) => outline(c, distance(c, r), distance(c, r)),
  },
  componentView: { ask: [t("Part in a View"), t("Place of the View")], draw: ([a, b]) => [[a, b]] },
  table: { ask: [t("First Corner"), t("Second Corner")], draw: ([a, b]) => box(a, b) },
  fullCircle: {
    ask: [t("Center"), t("Radius")],
    draw: ([c, r]) => outline(c, distance(c, r), distance(c, r)),
  },
  arc: { ask: [t("Center"), t("Radius"), t("Start of Arc"), t("End of Arc")], draw: drawArc },
  pie: {
    ask: [t("Center"), t("Radius"), t("Start of Pie"), t("End of Pie")],
    draw: (points) => [...drawArc(points), ...points.slice(2).map((p): Line => [points[0], p])],
  },
  ellipse: {
    ask: [t("Center"), t("X Radius"), t("Y Radius")],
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
    const from = await space.choose(t("Place Dimension: First Point to Measure"), options);
    if (!from) break;
    const to = await space.choose(t("Place Dimension: Second Point to Measure"), {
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
    const line = await live(space, t("Place Dimension: Where the Line Goes"), start, edit, {
      hide: [],
      failed: () => {},
    });
    if (line) await attempt(change(space, () => edit(line), false), t("Place Dimension"));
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
    const start = await space.choose(t("Place Arc: Start of Arc"), { snap: true, electrical, keys });
    if (!start) break;
    const points = (end: Point): Point[] => [quarterCenter(start, end), start, start, end];
    const end = await space.choose(t("Place Arc: End of Arc"), {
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
      const at = await space.choose(t("Place {what}: {wanted}", { what: nameOf(what), wanted }), {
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
      points = await askForPath(space, t("Place Room"), path);
      if (points.length === 0) break;
      if (points.length < 3) continue;
    } else {
      const a = await space.choose(t("Place Room: First Corner"), { snap: true });
      if (!a) break;
      const b = await space.choose(t("Place Room: Second Corner"), {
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
  if (components.length === 0 || !bounds) throw t("Select the components for the room first");
  const [left, bottom, right, top] = bounds;
  const points: Point[] = [[left, bottom], [right, bottom], [right, top], [left, top]];
  await change(space, () => ({ type: "room", points, objects: components }));
}
