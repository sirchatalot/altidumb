// A design space: one page of a document, how it is being looked at, and what is selected.
//
// It outlives the canvas it is drawn on. Canvases come and go with their tabs, because browsers
// allow only a few WebGL canvases at a time.

import {
  type BoardRegion,
  type Colored,
  api,
  type Description,
  type Group,
  type Kind,
  type LayerInfo,
  type PageInfo,
  type Place,
  type Point,
  type Rect,
  type Section,
  type Summary,
  type Value,
  type Violation,
  type Reach,
} from "./api";
import type { Scene } from "./scene";
import { Ghost, Lines, Renderer, type Grid, type LayerStyle, type View } from "./renderer";
import { fromHex, snapCursor } from "./cursor";
import { nearestSide } from "./outline";
import { distance } from "./geometry";
import { defaultBoardGrid, hexToRgba, type BoardGrid } from "./grid";
import { grow, type Growth } from "./grow";
import { Held } from "./held";
import { inOrder } from "./layerorder";
import { areColorsShown, coloredNets } from "./netcolors";
import { toLight, type Light } from "./live";
import { lookOf } from "./looks";
import { edgesAt, EdgeStay, within } from "./autopan";
import { DEFAULTS, nextSingleLayerMode, panning, settings, type SingleLayer } from "./settings";
import {
  allSchSelectable,
  allSelectable,
  defaultSnapTargets,
  enabledCategories,
  enabledSchCategories,
  enabledSnapTargets,
  isAllSchSelected,
  isAllSelected,
  isKindSelectable,
  isSchKindSelectable,
  type SchSelectionFilter,
  type SelectionFilter,
  type SnapTargets,
} from "./selectionFilter";
import type { PausedRoute } from "./routing";
import { Signal } from "./signal";
import { Camera, mesh, unpack, type Mesh, type Model, type Vector } from "./solid";
import { SIDES, THROUGH } from "./stage";
import type { Units } from "./units";
import { actionFor, heldIn, pinchedBy, Trackpad, zoomBy } from "./wheel";
import { covered, drawMarks } from "./violations";
import { sheetKeepWires } from "./tools/snap";
import { t } from "./language.ts";

export type { SingleLayer };

/** Object/hotspot snapping on boards, cycled with Shift+E: all layers, active layer only, or off. */
export type ObjectSnap = "all" | "current" | "off";

const OBJECT_SNAPS: readonly ObjectSnap[] = ["all", "current", "off"];

/** What Tab selects more of. */
const ROUTE_KINDS = new Set(["Track", "Arc", "Via", "Pad"]);

export const MULTI_LAYER = 74;
export const KEEP_OUT_LAYER = 56;
const BOTTOM = 32;
const BOTTOM_LABELS = 84;
const CONNECTIONS = 85;
/** Layers that single layer mode leaves alone (keep-out, multi-layer, ratsnest connections, drills/overlays). */
const ALWAYS_SHOWN = new Set([KEEP_OUT_LAYER, MULTI_LAYER, CONNECTIONS, 81, 82, 83]);
/** How far pins and wires attract the pointer on schematics, in mils (Altium's Electrical Grid). */
export const ELECTRICAL_GRID = 40;
/** Default object-hotspot capture distance on boards, in mils (Altium's PCB Snap Distance). */
export const BOARD_SNAP_DISTANCE = 10;
/** Pixels (of the page, not the screen) the pointer may move during a click. */
const CLICK_SLACK = 4;
/** How close to an object a click has to be, in the same pixels. */
const REACH = 4;

const YELLOW = [255, 255, 0, 255];
const GREEN = [0, 160, 0, 255];
const WHITE = [255, 255, 255, 255];
const RED = [220, 0, 0, 255];
/** How far everything fades in Board Planning Mode. */
const PLANNING = 0.75;
/** The border of a board while it is edited. */
const BORDER = [80, 255, 120, 255];
/** Where a flexible board is bent: the line, and the strip around it. */
const BEND = [255, 150, 40, 255];
const BENT = [255, 150, 40, 70];

interface Pick {
  resolve: (at: Point | null) => void;
  /** Lines to draw while choosing, given the pointer's position. */
  preview?: (at: Point) => [Point, Point][];
  /** Whether to draw a rectangle from this point to the pointer. */
  corner?: Point;
  /** Whether points are on the snap grid. */
  snap?: boolean;
  /** Whether pins and wires nearby attract the pointer, as Altium's electrical grid does. */
  electrical?: boolean;
  /** A point near the pointer that attracts it, if there is one. */
  pull?: (at: Point) => Point | null;
  /** What to do when the user goes to another layer meanwhile. */
  layerChanged?: () => void;
  /** What pressing a key does meanwhile, by the key's name. */
  keys?: Record<string, () => void>;
  /** What moves along with the pointer, and where the pointer holds it. */
  ghost?: (at: Point) => { shapes: Ghost; from: Point } | null;
  /** From the pointer to the point that is chosen, for what isn't held at its own place. */
  hold?: Point;
  /** Objects not to draw meanwhile, because the ghost stands for them. */
  hide?: readonly number[];
}

/** An object that is being placed, for the Properties panel. */
export interface Pending {
  resume?: () => void;
  title: string;
  sections: Section[];
  set: (key: string, value: Value) => void;
}

/** How a drag with the right button and Shift turns a board: by where on the sphere it starts. */
export type Turning = "free" | "across" | "up" | "around";

/** The sphere for turning a board, in pixels on the page. */
export const SPHERE = { dot: 14, arrow: 46, ring: 56, edge: 74 };

function turningAt(x: number, y: number): Turning {
  const away = Math.hypot(x, y);
  if (away >= SPHERE.ring && away <= SPHERE.edge) return "around";
  if (away <= SPHERE.dot || away > SPHERE.arrow) return "free";
  if (Math.abs(y) < SPHERE.dot) return "across";
  return Math.abs(x) < SPHERE.dot ? "up" : "free";
}

/** The snap grids that `G` goes through in schematic editors, in mils. */
const SNAPS = [100, 10, 50];

export interface Highlight {
  name: string;
  objects: number[];
  /** The nets that these are, if they are nets. */
  nets?: string[];
  /** Layers that stay bright with all that is on them, instead of objects. */
  layers?: number[];
}

let spaces = 0;

/** A click or key that came before a tool was ready for it. */
interface EarlyClick {
  at: Point;
  event: PointerEvent;
  /** Whether it ended a drag. */
  moved: boolean;
}

interface EarlyKey {
  key: string;
  time: number;
  act: () => void;
  /** Whether it makes no sense any more once the tool has ended. */
  isForTool: boolean;
}

export class Space {
  /** Different for each space, because a canvas can't be used again for another one. */
  readonly id = ++spaces;
  readonly editor: "sch" | "pcb";
  /** Changes when anything the panels show has changed. */
  readonly version = new Signal(0);
  private growth: Growth | null = null;
  private growing: Promise<void> = Promise.resolve();
  /** Violations of design rules that are marked. */
  readonly violations = new Signal<Violation[]>([]);
  readonly selection = new Signal<Description | null>(null);
  readonly highlight = new Signal<Highlight | null>(null);
  readonly units: Signal<Units>;
  readonly prompt = new Signal<string | null>(null);
  /** How the tool in use does its work, for the heads-up display. */
  readonly mode = new Signal<string | null>(null);
  readonly hover = new Signal<Summary[]>([]);
  readonly routing = new Signal<PausedRoute | null>(null);
  readonly pending = new Signal<Pending | null>(null);
  /** Mils between the points of the snap grid (Step X, and Step Y when asymmetric). */
  readonly snapPitch: Signal<number>;
  readonly snapPitchY: Signal<number>;
  /** Full Cartesian grid settings on boards and footprints. */
  readonly boardGrid: Signal<BoardGrid>;
  /** Whether points go to the snap grid. */
  readonly snapOn = new Signal(true);
  /** Object/hotspot snap mode on boards, cycled with Shift+E. */
  readonly objectSnap = new Signal<ObjectSnap>("all");
  /** Whether schematic Electrical Grid hotspot snapping is enabled (toggled with Shift+E). */
  readonly electricalGridOn = new Signal(true);
  /** Hotspot capture radius in mils (10 mil default on boards, 40 mil default on schematics). */
  readonly snapDistance: Signal<number>;
  /** PCB Objects for Snapping: which object hotspot categories attract the pointer. */
  readonly snapTargets = new Signal<SnapTargets>(defaultSnapTargets());
  /** PCB Selection Filter: controls which object categories can be clicked or box-selected. */
  readonly selectionFilter = new Signal<SelectionFilter>(allSelectable());
  /** Schematic Selection Filter: controls which object categories can be clicked or box-selected. */
  readonly schSelectionFilter = new Signal<SchSelectionFilter>(allSchSelectable());
  /** Whether Ctrl is currently held to temporarily inhibit snapping. */
  readonly ctrlHeld = new Signal(false);
  /** Position of the pointer relative to the scene's origin. */
  readonly pointer = new Signal<Point>([0, 0]);
  /** Where the pointer was last clicked, for the distances in the heads-up display. */
  mark: Point = [0, 0];

  layers: LayerInfo[];
  currentLayer: number;
  singleLayer: SingleLayer = "off";
  gridShown = true;

  /** How the board is looked at in 3D, or null in 2D. */
  camera: Camera | null = null;
  /** The sphere for turning the board, while Shift is held down in 3D. */
  readonly sphere = new Signal<{ x: number; y: number; turning: Turning } | null>(null);
  /** As it was when the user went back to 2D. */
  private lastCamera: Camera | null = null;
  /** The board in space, once it was shown. */
  private wholeMesh: Mesh | null = null;
  private shownMesh: Mesh | null = null;
  /** Components that the current variant leaves out. */
  private leftOut: ReadonlySet<number> = new Set();
  /** The shapes of parts, by the ids of their models, and those that were asked for. */
  private models = new Map<string, Model>();
  private wantedModels = new Set<string>();
  /** Whether parts are shown in 3D. */
  bodiesShown = true;

  private view: View = { x: 0, y: 0, scale: 1, mirrored: false };
  private fitted = false;
  private renderer: Renderer | null = null;
  private drawQueued = false;
  /** Coalesced pointer position during active pan so high-rate mouse moves don't thrash HUD DOM. */
  private pendingPointer: Point | null = null;
  private selected: number[] = [];
  wireSegment: { from: Point; to: Point; at: Point } | null = null;
  private lastClick: Point | null = null;
  private pick: Pick | null = null;
  private band: { from: Point; to: Point } | null = null;
  private overlayDrawn = false;
  /** Places on a sheet with a cross over them. */
  private crossed: Rect[] = [];
  /** Temporary dimensions belong to this page. Only their screen positions change with the view. */
  private measurements: [Point, Point][] = [];
  readonly dimensions = new Signal<{ from: Point; to: Point; distance: number }[]>([]);
  /** The handles of the board's border while it is edited: its corners, and the middles of its sides. */
  border: Point[] | null = null;
  /** Points all the way around it, also along arcs. */
  private ring: Point[] = [];
  /** Board Planning Mode: the shape of the board can be changed, and the rest is dark. */
  planning = false;
  /** The parts of the board with layer stacks of their own, while its border is shown. */
  readonly regions = new Signal<BoardRegion[]>([]);
  /** Live highlighting: the net under the pointer, which lights up. */
  private live: { key: string; objects: number[] } | null = null;
  private liveLater = 0;
  /** The objects of nets and components that the pointer was on, until the page changes. */
  private lit = new Map<string, Promise<number[]>>();
  /** Whether Shift is held. */
  private isShift = false;
  /** Whether Ctrl is held (temporarily inhibits all snapping while picking, and tracks wheel pinch). */
  private isCtrl = false;
  /** Whether Ctrl has been held since a drag on a sheet began. It chose what happens to the wires then. */
  private isCtrlForDrag = false;
  /** Whether the pointer is outside the drawing. */
  private isAway = true;
  /** Whether something is being looked for: what to connect to, and what is under the pointer. */
  private hovering = false;
  private looking = false;
  /** What is moved, also from letting it go until the page shows that. */
  private held = new Held<Ghost>();
  /** What a wire would connect to, near the pointer. */
  private hot: Point | null = null;
  /** Where the pointer was when that was looked for. */
  private lookedAt: Point | null = null;

  /** What to do about a double click, a click with the right button, and a click on a net. */
  onOpen: (child: boolean) => void = () => {};
  onMenu: (at: { x: number; y: number }) => void = () => {};
  /** Lists what is under the pointer, at a place in the window. */
  onInsight: (at: { x: number; y: number }) => void = () => {};
  /** What to do when the user starts dragging objects. */
  onGrab: (objects: number[], at: Point, keepWires: boolean) => Promise<void> = async () => {};
  /** What to do when the user starts dragging one of the selected object's handles. */
  onHandle: (object: number, handle: number, control: boolean) => Promise<void> = async () => {};

  /** Changes when a tool stops, so that it knows not to ask for more. */
  private tool = 0;
  /** Whether a tool is at work, though it may not be asking for a point just now. */
  private colored: Colored[] = [];
  private working = false;
  /** A click that came while the tool was busy, for when it asks again. */
  private early: (EarlyClick | EarlyKey)[] = [];
  /** Whether what is at work asks for points. */
  private isTool = false;
  /** Done when what the last click selects is known. */
  settled: Promise<unknown> = Promise.resolve();

  /** Called after something else was selected. */
  static selected: ((space: Space) => void) | null = null;

  static async open(place: Place, kind: Kind, editable: boolean): Promise<Space> {
    const [info, scene] = await Promise.all([api.pageInfo(place), api.pageScene(place, null)]);
    return new Space(place, kind, info, scene, editable);
  }

  /** Reads the page again after a change, and selects some objects on it. */
  async reload(objects: readonly number[]) {
    const [info, scene, colored, description] = await Promise.all([
      api.pageInfo(this.place),
      api.pageScene(this.place, this.scene),
      coloredNets(this.place, this.kind),
      objects.length > 0 ? api.describe(this.place, [...objects]) : null,
    ]);
    [this.info, this.scene, this.colored] = [info, scene, colored];
    this.mesh = this.camera ? await this.readMesh() : null;
    if (this.border) await this.readBorder();
    // The first object on a layer adds it. The user's choice of layers stays.
    const shown = new Map(this.layers.map((l) => [l.id, l.shown]));
    this.layers = this.info.layers.map((l) => ({ ...l, shown: shown.get(l.id) ?? l.shown }));
    this.renderer?.load(this.scene);
    this.renderer?.setColors(this.colored);
    // Objects have other numbers now. The next check knows them.
    this.violations.value = this.violations.value.map((v) => ({ ...v, objects: [] }));
    this.lastClick = null;
    this.selected = [...objects];
    this.wireSegment = null;
    this.highlight.value = null;
    this.live = null;
    this.growth = null;
    this.liveLater++;
    this.lit.clear();
    this.selection.value = description;
    this.held.clear();
    this.updateStates();
    this.redraw();
    this.bump();
  }

  private constructor(
    readonly place: Place,
    readonly kind: Kind,
    public info: PageInfo,
    private scene: Scene,
    /** Whether the document can be changed. */
    readonly editable: boolean,
  ) {
    this.editor = info.layers.length > 0 ? "pcb" : "sch";
    this.layers = info.layers.map((layer) => ({ ...layer }));
    const top = this.layers.find((l) => l.id === 1);
    this.currentLayer = top?.id ?? 0;
    const { units, sheetSnap, boardSnap } = settings.value;
    const own = info.metric ? "mm" : "mil";
    this.units = new Signal<Units>(units === "document" ? own : units);
    // Boards in millimeters have a grid in millimeters, unless the user wants another one.
    const isUsual = boardSnap === DEFAULTS.boardSnap;
    const snap = info.metric && isUsual ? 0.1 / 0.0254 : boardSnap;
    const initialSnap = this.editor === "sch" ? sheetSnap : snap;
    this.snapPitch = new Signal(initialSnap);
    this.snapPitchY = new Signal(initialSnap);
    this.boardGrid = new Signal(defaultBoardGrid(initialSnap));
    this.snapDistance = new Signal(this.editor === "pcb" ? BOARD_SNAP_DISTANCE : ELECTRICAL_GRID);
  }

  /** Reads which nets have colors, after others were chosen. */
  async readColors() {
    const version = this.version.value;
    const colored = await coloredNets(this.place, this.kind);
    if (this.version.value !== version) return;
    this.colored = colored;
    this.renderer?.setColors(colored);
    this.redraw();
  }

  private bump() {
    this.version.value++;
  }

  // The canvas.

  attach(canvas: HTMLCanvasElement): () => void {
    const renderer = new Renderer(canvas);
    renderer.onLoad = () => this.redraw();
    renderer.load(this.scene);
    renderer.setColors(this.colored);
    this.renderer = renderer;
    this.updateStates();
    const resize = () => {
      if (canvas.clientWidth === 0 || canvas.clientHeight === 0) return;
      const width = Math.round(canvas.clientWidth * devicePixelRatio);
      const height = Math.round(canvas.clientHeight * devicePixelRatio);
      if (canvas.width === width && canvas.height === height) return;
      canvas.width = width;
      canvas.height = height;
      if (!this.fitted) this.fit();
      // A new size empties the canvas. Drawing in the next frame would show it empty first.
      this.drawNow();
    };
    const observer = new ResizeObserver(resize);
    observer.observe(canvas);
    resize();
    const stopListening = this.listen(canvas);
    return () => {
      observer.disconnect();
      stopListening();
      this.stopTool();
      renderer.dispose();
      if (this.renderer === renderer) this.renderer = null;
    };
  }

  redraw() {
    if (this.drawQueued) return;
    this.drawQueued = true;
    requestAnimationFrame(() => {
      this.drawQueued = false;
      if (this.pendingPointer) {
        this.pointer.value = this.pendingPointer;
        this.pendingPointer = null;
      }
      this.drawNow();
    });
  }

  drawNow() {
    const { renderer, camera } = this;
    if (!renderer) return;
    this.projectMeasurements();
    if (camera && this.mesh) {
      this.setDistance(camera);
      const [left, bottom, right, top] = this.info.area;
      const [x, y, z] = camera.at;
      const away = Math.hypot(x - (left + right) / 2, y - (bottom + top) / 2, z);
      // Room for the board and for parts of up to a few inches, however it is turned.
      const reach = away + Math.hypot(right - left, top - bottom) + 5000;
      const dim = this.highlight.value ? settings.value.dimming : 0;
      renderer.drawSolid(this.mesh, this.models, camera, reach, dim, lookOf(settings.value));
      return;
    }
    this.drawOverlay(renderer);
    renderer.draw(this.view, this.styles(), {
      background: this.editor === "sch" ? this.paper() : [0.2, 0.2, 0.2],
      grid: this.gridShown ? this.grid() : null,
      dim: this.planning ? PLANNING : this.highlight.value ? settings.value.dimming : 0,
      whiten: this.editor === "pcb",
      rim: this.live ? settings.value.liveOutline : 0,
    });
  }

  /** Whether there is a sheet of paper with a size of its own. */
  private get hasSheet() {
    return this.kind === "schematic" || this.kind === "drawing";
  }

  private paper(): [number, number, number] {
    // Symbols have no sheet of their own, so the whole design space is the paper.
    return this.hasSheet ? [0.44, 0.44, 0.44] : [1, 0.988, 0.972];
  }

  private grid(): Grid {
    const area = this.hasSheet ? this.info.area : null;
    if (this.editor === "sch") {
      const above = this.hasSheet ? 0 : null;
      const { sheetVisibleGrid, sheetGridStyle, sheetGridColor } = settings.value;
      return {
        above,
        area,
        offset: [0, 0],
        pitch: sheetVisibleGrid,
        fine: sheetGridStyle,
        color: hexToRgba(sheetGridColor, 0.35),
      };
    }
    const offset: Point = [
      this.info.datum[0] - this.info.origin[0],
      this.info.datum[1] - this.info.origin[1],
    ];
    // The grid belongs to the board. Q only changes how distances are written.
    const cfg = this.boardGrid.value;
    const above = this.layers.some((l) => l.id === 0 && l.used) ? 0 : null;
    return {
      above,
      area,
      offset,
      pitch: cfg.stepX,
      pitchY: cfg.stepY,
      fine: cfg.fine,
      coarse: cfg.coarse,
      multiplier: cfg.multiplier,
      color: hexToRgba(cfg.fineColor, 0.55),
      coarseColor: hexToRgba(cfg.coarseColor, 0.45),
    };
  }

  /** Every layer on show, bottom first, with the current one brought to the front. */
  private styles(): LayerStyle[] {
    const colored = areColorsShown(this.editor);
    if (this.editor === "sch") {
      return this.scene.layers.map(({ id }) => ({ id, opacity: 1, tint: 0, colored }));
    }
    const front = this.front();
    const shown = new Map(this.layers.filter((l) => l.shown).map((l) => [l.id, l]));
    const order = inOrder([...shown.keys()], {
      order: settings.value.layerOrder,
      current: this.currentLayer,
      flipped: this.view.mirrored,
    });
    const labels = this.view.scale / devicePixelRatio > 0.35;
    // A layer that is highlighted would be hidden under those above it.
    const above = this.highlight.value?.layers ?? [];
    const plain = (id: number) => front.includes(id) || ALWAYS_SHOWN.has(id);
    // In Single Layer Mode even dimmed silkscreen can cover active copper.
    const priority = (id: number) => {
      if (this.singleLayer !== "off" && id !== 0 && plain(id)) return 2;
      return Number(above.includes(id));
    };
    order.sort((a, b) => priority(a) - priority(b));
    return order
      .map((id) => shown.get(id)!)
      .filter((l) => l.group !== "labels" || labels)
      .flatMap((l): LayerStyle[] => {
        // Only copper has the colors of nets.
        const own = colored && (l.group === "signal" || l.group === "plane" || l.id === MULTI_LAYER);
        const unlit = this.isUnlit(l);
        const bright = this.highlight.value?.layers?.includes(l.id);
        const live =
          l.group === "signal" || l.group === "plane" || l.id === MULTI_LAYER || l.id === CONNECTIONS;
        if (this.singleLayer === "off" || l.id === 0 || plain(l.id)) return [{ id: l.id, opacity: 1, tint: 0, colored: own, unlit, live, bright }];
        if (this.singleLayer === "hide") return [];
        const tint = this.singleLayer === "gray" ? 1 : 2;
        // The outline goes around all of a net, also on the layers that are muted (#65).
        return [{ id: l.id, opacity: 1, tint, colored: false, unlit, live, bright }];
      });
  }

  /** As in Altium, a net that is highlighted is only bright on the current layer, if that has copper. */
  private isUnlit(layer: { id: number; group: string }): boolean {
    const isCopper = (group?: string) => group === "signal" || group === "plane";
    const current = this.layers.find((l) => l.id === this.currentLayer);
    if (!isCopper(current?.group) || this.front().includes(layer.id)) return false;
    return isCopper(layer.group) || layer.id === BOTTOM_LABELS;
  }

  /** Ids of the layers that can be clicked, from the one that is drawn first. */
  clickable(): number[] {
    if (this.camera) {
      const side = this.camera.isBelow ? SIDES.bottom : SIDES.top;
      const seen = [side.copper, THROUGH, side.overlay];
      return seen.filter((id) => this.layers.some((l) => l.id === id));
    }
    // Labels are above everything, and lie on their pads, which can be under other copper.
    const labels = new Set(this.layers.filter((l) => l.group === "labels").map((l) => l.id));
    const ids = this.styles().map((s) => s.id);
    if (this.editor === "sch") return ids;
    // What is on the current layer is meant first, though silkscreen is drawn over it.
    const first = (id: number) => this.front().includes(id) || ALWAYS_SHOWN.has(id);
    const pads = (id: number) => ALWAYS_SHOWN.has(id);
    const own = ids.filter((id) => !labels.has(id));
    return [
      ...own.filter((id) => !first(id)),
      ...own.filter((id) => first(id) && !pads(id)),
      ...own.filter(pads),
    ];
  }

  /** The current layer, and the labels that lie on it. */
  private front(): number[] {
    return this.currentLayer === BOTTOM ? [BOTTOM, BOTTOM_LABELS] : [this.currentLayer];
  }

  /** The parts of a board that have layer stacks of their own, and where they are bent. As in Altium, that is orange. */
  private drawRegions(lines: Lines, pixel: number): boolean {
    const regions = this.regions.value;
    for (const { outline, bends } of regions) {
      // The only one is as large as the board, whose border is there already.
      const sides = regions.length > 1 ? outline : [];
      sides.forEach((from, i) => lines.line(from, sides[(i + 1) % sides.length], pixel, BORDER));
      for (const { from, to, width } of bends) {
        lines.strip(from, to, Math.max(width, pixel), BENT);
        lines.line(from, to, 1.5 * pixel, BEND);
      }
    }
    return regions.length > 0;
  }

  private drawOverlay(renderer: Renderer) {
    const lines = new Lines();
    const pixel = devicePixelRatio / this.view.scale;
    let any = drawMarks(lines, this.violations.value, {
      pixel,
      mirrored: this.view.mirrored,
      units: this.units.value,
      area: this.visible(),
      isShown: (layer) => this.layers.some((l) => l.id === layer && l.shown),
    });
    for (const [left, bottom, right, top] of this.crossed) {
      lines.line([left, bottom], [right, top], 2 * pixel, RED);
      lines.line([left, top], [right, bottom], 2 * pixel, RED);
      any = true;
    }
    const { pick } = this;
    const { waiting } = this.held;
    if (this.editor === "sch" && this.selection.value && !pick?.hide && !waiting) {
      for (const [left, bottom, right, top] of this.selection.value.boxes) {
        const box: Rect = [left - 3 * pixel, bottom - 3 * pixel, right + 3 * pixel, top + 3 * pixel];
        lines.box(box, pixel, GREEN);
        any = true;
        // These look like handles, so not next to real ones.
        if (this.editable && this.selection.value.handles.length > 0) continue;
        for (const x of [box[0], box[2]]) {
          for (const y of [box[1], box[3]]) lines.handle([x, y], 5 * pixel, GREEN);
        }
        any = true;
      }
    }
    if (this.border) any = this.drawRegions(lines, pixel) || any;
    if (this.editable && !pick && !waiting) {
      if (this.wireSegment) {
        const { from, to } = this.wireSegment;
        lines.line(from, to, 4 * pixel, RED);
        any = true;
      }
      const { handles, sides } = this.handles();
      // Its copper may be somewhere else, or there may be none, so the border of a polygon is shown.
      if (this.border) {
        this.ring.forEach((at, i) => lines.line(at, this.ring[(i + 1) % this.ring.length], pixel, BORDER));
      } else {
        for (let i = 0; i < sides; i++) {
          const [corner, middle] = [handles[i], handles[sides + i]];
          lines.line(corner, middle, pixel, WHITE);
          lines.line(middle, handles[(i + 1) % sides], pixel, WHITE);
        }
      }
      handles.forEach(([x, y], i) => {
        const half = 3.5 * pixel;
        // As in Altium, those of corners are filled, and those of sides are empty.
        if (i < handles.length - sides) {
          lines.handle([x, y], 2 * half, this.editor === "sch" ? GREEN : WHITE);
        } else lines.box([x - half, y - half, x + half, y + half], pixel, WHITE);
        any = true;
      });
    }
    const at = this.aimed(this.pointer.value);
    const color = this.editor === "sch" ? [0, 0, 200, 255] : YELLOW;
    const corner = this.band?.from ?? this.pick?.corner;
    if (corner) {
      const to = this.band?.to ?? at;
      const box = rect(corner, to);
      // As in Altium, dragging left also takes objects that are only touched.
      lines.box(box, pixel, this.band && !this.touching() ? [60, 120, 255, 255] : color);
      any = true;
    }
    if (this.pick) {
      for (const [a, b] of this.pick.preview?.(at) ?? []) lines.line(a, b, 1.5 * pixel, color);
      const isSheet = this.editor === "sch";
      const cursor = isSheet ? settings.value.sheetCursor : settings.value.cursor;
      const shown = snapCursor(this.editor, cursor, at, pixel, {
        color: fromHex(settings.value.cursorColor),
        snapping: Boolean(!this.isCtrl && (this.pick.snap || this.pick.electrical || this.pick.pull)),
        hotspot: Boolean(this.hot && !this.isCtrl),
      });
      for (const seg of shown.lines) lines.line(seg.from, seg.to, seg.width, seg.color);
      for (const ring of shown.rings) lines.ring(ring.at, ring.radius, ring.width, ring.color);
      any = true;
    }
    const ghost = pick ? this.held.draw(pick.ghost?.(at), at) : waiting;
    const under = ghost?.shapes.at(...ghost.by);
    any ||= !!ghost;
    if (any || this.overlayDrawn) renderer.setOverlay(lines.pack(under));
    this.overlayDrawn = any;
  }

  measure(from: Point, to: Point) {
    this.measurements.push([from, to]);
    this.projectMeasurements();
  }

  clearMeasurements() {
    this.measurements = [];
    this.dimensions.value = [];
  }

  private projectMeasurements() {
    if (this.camera || !this.measurements.length) {
      if (this.dimensions.value.length) this.dimensions.value = [];
      return;
    }
    const { width, height } = this.size;
    const { x, y, scale, mirrored } = this.view;
    const screen = ([a, b]: Point): Point => [
      (width / 2 + (a - x) * scale * (mirrored ? -1 : 1)) / devicePixelRatio,
      (height / 2 - (b - y) * scale) / devicePixelRatio,
    ];
    this.dimensions.value = this.measurements.map(([a, b]) => ({
      from: screen(a), to: screen(b), distance: distance(a, b),
    }));
  }

  // Looking around.

  private get size(): { width: number; height: number } {
    return this.renderer?.canvas ?? { width: 1400, height: 900 };
  }

  /** How many mils a pixel on the page takes. */
  get pixel(): number {
    return devicePixelRatio / this.scale;
  }

  private visible(): Rect {
    const { width, height } = this.size;
    const { x, y, scale } = this.view;
    const [across, up] = [width / 2 / scale, height / 2 / scale];
    return [x - across, y - up, x + across, y + up];
  }

  private get scale(): number {
    return (this.camera ?? this.view).scale;
  }

  private toScene(x: number, y: number): Point {
    const { width, height } = this.size;
    if (this.camera) {
      const at: Point = [x * devicePixelRatio - width / 2, height / 2 - y * devicePixelRatio];
      const [across, up] = this.camera.toBoard(at, this.surface);
      return [across, up];
    }
    const { view } = this;
    const across = (x * devicePixelRatio - width / 2) / view.scale;
    const up = (height / 2 - y * devicePixelRatio) / view.scale;
    return [view.x + (view.mirrored ? -across : across), view.y + up];
  }

  /** Shows all of an area, or the whole document. */
  fit(area: Rect = this.info.area) {
    const { width, height } = this.size;
    if (this.camera) {
      const scale = this.camera.fit(area, this.mesh?.thickness ?? 0, width, height);
      this.setScale(scale * 0.94);
      return;
    }
    const across = Math.max(area[2] - area[0], 1);
    const up = Math.max(area[3] - area[1], 1);
    this.view.x = (area[0] + area[2]) / 2;
    this.view.y = (area[1] + area[3]) / 2;
    this.setScale(Math.min(width / across, height / up));
    this.fitted = true;
  }

  private setScale(scale: number) {
    (this.camera ?? this.view).scale = Math.min(500, Math.max(0.002, scale));
    this.redraw();
  }

  /** Zooms while keeping what is under the pointer in place. */
  zoom(factor: number, at: Point = this.pointer.value) {
    if (this.camera) {
      const scale = Math.min(500, Math.max(0.002, this.camera.scale * factor));
      this.camera.zoom(scale, this.onSurface(at));
      this.redraw();
      return;
    }
    const before = this.view.scale;
    this.setScale(before * factor);
    const keep = before / this.view.scale;
    this.view.x = at[0] - (at[0] - this.view.x) * keep;
    this.view.y = at[1] - (at[1] - this.view.y) * keep;
  }

  /** Shows the document at its real size, times `times`. */
  zoomTo(times: number) {
    this.zoom(((96 * devicePixelRatio) / 1000) * times / this.scale);
  }

  center(at: Point = this.pointer.value) {
    if (this.camera) this.camera.at = this.onSurface(at);
    else [this.view.x, this.view.y] = at;
    this.redraw();
  }

  private pan(dx: number, dy: number) {
    if (this.camera) {
      this.camera.pan(dx * devicePixelRatio, -dy * devicePixelRatio);
      this.redraw();
      return;
    }
    const across = (dx * devicePixelRatio) / this.view.scale;
    this.view.x += this.view.mirrored ? -across : across;
    this.view.y -= (dy * devicePixelRatio) / this.view.scale;
    this.redraw();
  }

  /** Zooms to an area with some room around it. */
  show(area: Rect) {
    const room = Math.max(area[2] - area[0], area[3] - area[1], 100) * 0.75;
    this.fit([area[0] - room, area[1] - room, area[2] + room, area[3] + room]);
  }

  flip() {
    if (this.camera) this.camera.rotate(0, 180, 0);
    else this.view.mirrored = !this.view.mirrored;
    this.redraw();
    this.bump();
  }

  get mirrored(): boolean {
    return this.camera?.isBelow ?? this.view.mirrored;
  }

  // In space.

  /** What is drawn in 3D. */
  private get mesh(): Mesh | null {
    return this.shownMesh;
  }

  private set mesh(mesh: Mesh | null) {
    this.wholeMesh = mesh;
    this.chooseParts();
  }

  private chooseParts() {
    const { wholeMesh, bodiesShown, leftOut } = this;
    const parts = bodiesShown ? (wholeMesh?.parts ?? []) : [];
    this.shownMesh = wholeMesh && { ...wholeMesh, parts: parts.filter((p) => !leftOut.has(p.object)) };
  }

  /** Hides components in 3D, instead of those that were hidden. */
  leaveOut(components: number[]) {
    this.leftOut = new Set(components);
    this.chooseParts();
    this.redraw();
  }

  toggleBodies() {
    this.bodiesShown = !this.bodiesShown;
    this.chooseParts();
    this.redraw();
    this.bump();
  }

  private async readMesh(): Promise<Mesh> {
    const read = mesh(await api.boardSolid(this.place), this.info.area);
    void this.readModels(read);
    return read;
  }

  /** Reads the models that parts have. Until they are there, parts are blocks. */
  private async readModels({ parts }: Mesh) {
    const ids = new Set(parts.flatMap((p) => p.model?.id ?? []));
    const missing = [...ids].filter((id) => !this.wantedModels.has(id));
    if (missing.length === 0) return;
    for (const id of missing) this.wantedModels.add(id);
    try {
      const found = unpack(await api.boardModels(this.place, missing));
      for (const [id, model] of found) this.models.set(id, model);
    } catch {
      // Blocks will do.
      for (const id of missing) this.wantedModels.delete(id);
    }
    this.redraw();
  }

  /** The height of the side of the board that is seen. */
  private get surface(): number {
    const half = (this.mesh?.thickness ?? 0) / 2;
    return this.camera?.isBelow ? -half : half;
  }

  private onSurface([x, y]: Point): Vector {
    return [x, y, this.surface];
  }

  /**
   * Shows the board in space. It is looked at as it was the last time, or if `here`, like it is in 2D now.
   */
  async show3d(here = false) {
    if (this.editor !== "pcb" || this.camera) return;
    this.stopTool();
    this.leavePlanning();
    this.mesh ??= await this.readMesh();
    // Another key may have come meanwhile.
    if (this.camera) return;
    const camera = this.lastCamera ?? new Camera();
    this.camera = camera;
    this.setDistance(camera);
    if (here) {
      const { x, y, scale, mirrored } = this.view;
      camera.look(0);
      camera.at = [x, y, 0];
      if (mirrored) camera.rotate(0, 180, 0);
      camera.scale = scale;
    } else if (!this.lastCamera) this.fit();
    this.hover.value = [];
    this.redraw();
    this.bump();
  }

  /** As far away as a photographer stands, so that nothing looks bent. */
  private setDistance(camera: Camera) {
    const { width, height } = this.size;
    camera.distance = settings.value.perspective ? 2 * Math.max(width, height) : Infinity;
  }

  /** Shows the board as a drawing again, as it was before, or if `here`, the same place. */
  show2d(here = false) {
    const { camera } = this;
    if (!camera) return;
    if (here) {
      const [x, y] = camera.toBoard([0, 0], this.surface);
      Object.assign(this.view, { x, y, scale: camera.scale, mirrored: camera.isBelow });
    }
    this.lastCamera = camera;
    this.camera = null;
    this.sphere.value = null;
    this.redraw();
    this.bump();
  }

  /** Looks at the board from above, after turning and tilting it by some degrees. */
  look(turn: number, tilt = 0) {
    this.camera?.look(turn, tilt);
    this.redraw();
    this.bump();
  }

  /** Turns the board by some degrees around the screen's axes. */
  rotate(x: number, y: number, z = 0) {
    this.camera?.rotate(x, y, z);
    this.redraw();
    this.bump();
  }

  /** Moves what is seen by some mils on the screen. */
  slide(x: number, y: number) {
    this.camera?.pan(x * this.scale, y * this.scale);
    this.redraw();
  }

  /** The part in front at a point on the board, as seen in 3D. */
  private partAt(at: Point): Summary | null {
    const { camera } = this;
    if (!camera || !this.mesh) return null;
    const part = camera.partAt(this.mesh, camera.toScreen(this.onSurface(at)), this.models);
    if (!part) return null;
    const component = this.info.components.find((c) => c.object === part.object);
    const [kind, name] = component ? ["Component", component.name] : ["3D Body", ""];
    return { object: part.object, kind, name, net: null, owner: null };
  }

  toggleGrid() {
    this.gridShown = !this.gridShown;
    this.redraw();
    this.bump();
  }

  toggleUnits() {
    this.units.value = this.units.value === "mm" ? "mil" : "mm";
    this.redraw();
    this.bump();
  }

  /** Goes to the next snap grid, as `G` does. */
  nextSnap() {
    if (this.editor !== "sch") return;
    const at = SNAPS.indexOf(this.snapPitch.value);
    const next = SNAPS[(at + 1) % SNAPS.length];
    this.snapPitch.value = next;
    this.snapPitchY.value = next;
    this.snapOn.value = true;
    this.redraw();
  }

  /** Cycles object/hotspot snapping on boards (All Layers -> Current Layer -> Off) or toggles Electrical Grid on schematics (Shift+E). */
  cycleObjectSnap() {
    if (this.editor === "sch") {
      this.toggleElectricalGrid();
      return;
    }
    const at = OBJECT_SNAPS.indexOf(this.objectSnap.value);
    this.setObjectSnap(OBJECT_SNAPS[(at + 1) % OBJECT_SNAPS.length]);
  }

  toggleElectricalGrid() {
    if (this.editor !== "sch") return;
    this.electricalGridOn.value = !this.electricalGridOn.value;
    this.hot = null;
    this.lookedAt = null;
    if (this.pick?.electrical && this.electricalSnapActive()) {
      void this.lookForConnection(this.pointer.value);
    }
    this.redraw();
  }

  setObjectSnap(mode: ObjectSnap) {
    if (this.editor !== "pcb") return;
    this.objectSnap.value = mode;
    this.hot = null;
    this.lookedAt = null;
    if (this.pick?.electrical && this.electricalSnapActive()) {
      void this.lookForConnection(this.pointer.value);
    }
    this.redraw();
  }

  setSnapDistance(mils: number) {
    if (!Number.isFinite(mils) || mils < 0) return;
    this.snapDistance.value = mils;
    this.hot = null;
    this.lookedAt = null;
    if (this.pick?.electrical && this.electricalSnapActive()) {
      void this.lookForConnection(this.pointer.value);
    }
    this.redraw();
  }

  setSnapTargets(targets: SnapTargets) {
    this.snapTargets.value = targets;
    this.hot = null;
    this.lookedAt = null;
    if (this.pick?.electrical && this.electricalSnapActive()) {
      void this.lookForConnection(this.pointer.value);
    }
    this.redraw();
  }

  setSelectionFilter(filter: SelectionFilter) {
    this.selectionFilter.value = filter;
  }

  setSchSelectionFilter(filter: SchSelectionFilter) {
    this.schSelectionFilter.value = filter;
  }

  /** Sets whether Ctrl is currently held to temporarily inhibit snapping. */
  setCtrl(isDown: boolean) {
    this.isCtrlForDrag &&= isDown;
    const held = isDown && !this.isCtrlForDrag;
    if (this.isCtrl === held) return;
    this.isCtrl = held;
    this.ctrlHeld.value = held;
    if (!held && this.pick?.electrical && this.electricalSnapActive()) {
      void this.lookForConnection(this.pointer.value);
    }
    if (this.pick) this.redraw();
  }

  private electricalSnapActive(): boolean {
    if (this.isCtrl) return false;
    if (this.editor === "pcb") {
      return this.objectSnap.value !== "off" && enabledSnapTargets(this.snapTargets.value).length > 0;
    }
    return this.electricalGridOn.value;
  }

  private connectionLayer(): number | null {
    return this.editor === "pcb" && this.objectSnap.value === "current" ? this.currentLayer : null;
  }

  private connectionKinds(): string[] | null {
    return this.editor === "pcb" ? enabledSnapTargets(this.snapTargets.value) : null;
  }

  private hotspotReach(): number {
    return this.snapDistance.value;
  }

  /** Where a click at a point would go for the tool in use. */
  private aimed(at: Point): Point {
    const [x, y] = this.pick?.hold ?? [0, 0];
    const held: Point = [at[0] + x, at[1] + y];
    // Holding Ctrl temporarily inhibits all snapping (both hotspots and the snap grid).
    if (this.isCtrl) return held;
    const { hot } = this;
    const reach = this.hotspotReach();
    // The pointer may have left it already, although nothing else was found yet.
    if (this.pick?.electrical && this.electricalSnapActive() && hot && distance(hot, at) <= reach) {
      return hot;
    }
    return this.pick?.pull?.(held) ?? (this.pick?.snap ? this.snapped(held) : held);
  }

  /** Pointer position formatted for status bar and HUD readouts, snapped to the active grid unless off or Ctrl is held. */
  displayedPointer(): Point {
    const at = this.pointer.value;
    if (this.isCtrl) return at;
    if (this.pick) return this.aimed(at);
    return this.snapOn.value ? this.snapped(at) : at;
  }

  /** Looks for something to connect to near the pointer. */
  private async lookForConnection(at: Point) {
    if (!this.electricalSnapActive()) {
      this.hot = null;
      this.lookedAt = null;
      return;
    }
    if (this.hovering) return;
    this.hovering = true;
    const layer = this.connectionLayer();
    const kinds = this.connectionKinds();
    const reach = this.hotspotReach();
    try {
      const found = reach > 0 ? await api.connection(this.place, at, reach, layer, kinds) : null;
      if (this.pick?.electrical && this.electricalSnapActive() && layer === this.connectionLayer()) {
        this.hot = found;
        this.lookedAt = at;
      }
    } finally {
      this.hovering = false;
    }
    this.redraw();
    // The pointer may have moved on in the meantime.
    if (this.pick?.electrical && this.electricalSnapActive() && this.pointer.value !== at) {
      void this.lookForConnection(this.pointer.value);
    }
  }

  setSnap(mils: number) {
    this.snapPitch.value = mils;
    this.snapPitchY.value = mils;
    if (this.editor === "pcb") {
      this.boardGrid.value = { ...this.boardGrid.value, stepX: mils, stepY: mils, linked: true };
    }
    this.snapOn.value = true;
    this.redraw();
  }

  /** Applies full Cartesian Grid Editor settings (Step X/Y, fine/coarse styles, colors, multiplier). */
  setBoardGrid(grid: BoardGrid) {
    this.boardGrid.value = { ...grid };
    this.snapPitch.value = grid.stepX;
    this.snapPitchY.value = grid.linked ? grid.stepX : grid.stepY;
    this.snapOn.value = true;
    this.redraw();
  }

  toggleSnap() {
    this.snapOn.value = !this.snapOn.value;
    this.redraw();
  }

  /**
   * The nearest point on the snap grid, which starts at the document's origin. Without the grid, it is the
   * nearest whole mil.
   */
  snapped(at: Point): Point {
    const pitchX = this.snapOn.value ? this.snapPitch.value : 1;
    const pitchY = this.snapOn.value ? this.snapPitchY.value : 1;
    const [x, y] = this.toUser(at);
    return this.fromUser([Math.round(x / pitchX) * pitchX, Math.round(y / pitchY) * pitchY]);
  }

  /** A position as the user knows it: relative to the document's origin. */
  toUser([x, y]: Point): Point {
    const { origin, datum } = this.info;
    return [x + origin[0] - datum[0], y + origin[1] - datum[1]];
  }

  fromUser([x, y]: Point): Point {
    const { origin, datum } = this.info;
    return [x - origin[0] + datum[0], y - origin[1] + datum[1]];
  }

  // Layers.

  setLayer(id: number) {
    const layer = this.layers.find((l) => l.id === id);
    if (!layer) return;
    layer.shown = true;
    this.currentLayer = id;
    if (this.objectSnap.value === "current") {
      this.hot = null;
      this.lookedAt = null;
      if (this.pick?.electrical && !this.isCtrl) void this.lookForConnection(this.pointer.value);
    }
    this.pick?.layerChanged?.();
    this.redraw();
    this.bump();
  }

  /** Goes to the next layer on show, or the previous one, among signal layers or all of them. */
  stepLayer(step: 1 | -1, signalOnly: boolean) {
    const layers = this.tabLayers().filter((l) => !signalOnly || l.group === "signal");
    if (layers.length === 0) return;
    const at = layers.findIndex((l) => l.id === this.currentLayer);
    this.setLayer(layers[(at + step + layers.length) % layers.length].id);
  }

  /** The layers with a tab below the board, in the order Altium lists them. */
  tabLayers(): LayerInfo[] {
    const groups = ["signal", "plane", "mechanical", "componentPair", "other"];
    const listed = this.layers.filter((l) => l.shown && l.id > 0 && l.id !== 81 && l.id !== 82);
    const rank = (l: LayerInfo) => groups.indexOf(l.group) * 10_000 + l.id;
    return listed.filter((l) => l.group !== "labels").sort((a, b) => rank(a) - rank(b));
  }

  showLayers(ids: readonly number[], shown: boolean) {
    for (const layer of this.layers) if (ids.includes(layer.id)) layer.shown = shown;
    this.redraw();
    this.bump();
  }

  nextSingleLayer() {
    this.singleLayer = nextSingleLayerMode(this.singleLayer, settings.value);
    this.redraw();
    this.bump();
  }

  resetSingleLayer() {
    if (this.singleLayer === "off") return;
    this.singleLayer = "off";
    this.redraw();
    this.bump();
  }

  // Selecting.

  get selectedObjects(): readonly number[] {
    return this.selected;
  }

  async select(objects: readonly number[]): Promise<Description | null> {
    this.selected = [...new Set(objects)];
    this.wireSegment = null;
    const wanted = this.selected;
    const description = wanted.length > 0 ? await api.describe(this.place, wanted) : null;
    // Something else may have been selected in the meantime.
    if (this.selected !== wanted) return null;
    this.selection.value = description;
    this.updateStates();
    this.redraw();
    Space.selected?.(this);
    return description;
  }

  selectAll() {
    void this.selectIn([-1e9, -1e9, 1e9, 1e9], true);
  }

  /** Selects what an area touches, or only what is completely in it. */
  async selectIn(area: Rect, touching: boolean, add = false) {
    const categories = this.allowedSelectionCategories();
    const found = await api.selectArea(this.place, area, touching, this.clickable(), categories);
    await this.select(add ? [...this.selected, ...found] : found);
  }

  /** Enabled Selection Filter categories when filtering is active, or null when all categories are enabled (#40, #41). */
  allowedSelectionCategories(): string[] | null {
    if (this.editor === "pcb" && !isAllSelected(this.selectionFilter.value)) {
      return enabledCategories(this.selectionFilter.value);
    }
    if (this.kind === "schematic" && !isAllSchSelected(this.schSelectionFilter.value)) {
      return enabledSchCategories(this.schSelectionFilter.value);
    }
    return null;
  }

  private isFilteringSelection(): boolean {
    return this.allowedSelectionCategories() !== null;
  }

  private isSelectableKind(kind: string, isPolygon = false): boolean {
    if (this.editor === "pcb") return isKindSelectable(this.selectionFilter.value, kind, isPolygon);
    if (this.kind === "schematic") return isSchKindSelectable(this.schSelectionFilter.value, kind);
    return true;
  }

  /** Selects a group of objects, as far as they are on layers on show. */
  async selectGroup(group: Group) {
    const categories = this.allowedSelectionCategories();
    await this.select(await api.selectGroup(this.place, group, this.clickable(), categories));
  }

  /** Selects more of the selected tracks, or what was selected first again: see grow.ts. */
  selectMore() {
    // One after the other, because the next step depends on what this one selects.
    this.growing = this.growing.catch(() => {}).then(async () => {
      const kinds = Object.keys(this.selection.value?.kinds ?? {});
      if (kinds.length === 0 || !kinds.every((kind) => ROUTE_KINDS.has(kind))) return;
      const version = this.version.value;
      const find = (objects: number[], reach: Reach) =>
        api.selectGroup(this.place, { type: "connected", objects, reach }, this.clickable());
      const growth = await grow(this.growth, this.selected, find);
      if (this.version.value !== version) return;
      this.growth = growth;
      await this.select(growth.shown);
    });
    return this.growing;
  }

  /** Selects the next object where the last click was. */
  async selectNext() {
    const point = this.lastClick;
    if (!point) return;
    // Layers may have been hidden or brought to the front since the click.
    const version = this.version.value;
    const found = await this.hit(point);
    if (point !== this.lastClick || version !== this.version.value || !found.length) return;
    const at = found.findIndex((o) => o.object === this.selected[0]);
    await this.select([found[(at + 1) % found.length].object]);
  }

  setHighlight(highlight: Highlight | null) {
    this.highlight.value = highlight;
    this.updateStates();
    this.redraw();
  }

  async highlightNet(name: string, zoom = false) {
    const objects = await api.netObjects(this.place, name);
    if (objects.length === 0) return;
    this.setHighlight({ name, objects, nets: [name] });
    if (zoom) {
      const { bounds } = await api.describe(this.place, objects);
      if (bounds) this.show(bounds);
    }
  }

  /** Adds a net to those that are highlighted, or takes it away. */
  async highlightAlso(name: string) {
    const before = this.highlight.value?.nets ?? [];
    const nets = toggled(before, name);
    const lists = await Promise.all(nets.map((net) => api.netObjects(this.place, net)));
    if (nets.length === 0) this.setHighlight(null);
    else this.setHighlight({ name: nets.join(", "), objects: lists.flat(), nets });
  }

  /** Highlights all of a layer, instead of or along with others. */
  highlightLayer(id: number, along: boolean) {
    const before = this.highlight.value?.layers ?? [];
    const isOnly = before.length === 1 && before[0] === id;
    const layers = along ? toggled(before, id) : isOnly ? [] : [id];
    const names = this.layers.filter((l) => layers.includes(l.id)).map((l) => l.name);
    this.setHighlight(layers.length === 0 ? null : { name: names.join(", "), objects: [], layers });
  }

  private updateStates() {
    const selected = this.selection.value?.members ?? [];
    const hidden = this.pick?.hide ?? this.held.hidden;
    const highlighted = this.highlight.value?.objects ?? [];
    const live = this.live?.objects ?? [];
    this.renderer?.setStates(selected, highlighted, hidden, covered(this.violations.value), live);
  }

  /** Puts crosses over some places, instead of those that have one. */
  crossOut(places: Rect[]) {
    this.crossed = places;
    this.redraw();
  }

  /** Shows violations of design rules, instead of those on show. */
  showViolations(violations: Violation[]) {
    this.violations.value = violations;
    this.updateStates();
    this.redraw();
  }

  // Asking for points.

  /** Lets the user choose a point. Gives null if they cancel. */
  choose(prompt: string, options: Omit<Pick, "resolve"> = {}): Promise<Point | null> {
    this.cancelPick();
    this.putBack();
    // Tools need the drawing.
    this.show2d(true);
    this.prompt.value = prompt;
    this.redraw();
    return new Promise((resolve) => {
      this.pick = { ...options, resolve };
      if (this.live) void this.lightUp();
      if (options.hide) this.updateStates();
      while (this.pick && this.early.length > 0) {
        const next = this.early.shift()!;
        if ("key" in next) next.act();
        else this.finishPick(next.at);
      }
    });
  }

  /** Shows the page as it is, without what was let go. */
  private putBack() {
    if (!this.held.clear()) return;
    this.updateStates();
    this.redraw();
  }

  /** Changes which objects aren't drawn while a point is chosen. */
  hide(objects: readonly number[]) {
    if (!this.pick) return;
    this.pick.hide = objects;
    this.updateStates();
  }

  /** Whether a tool is at work, and will ask for a point soon. */
  get busy(): boolean {
    return this.working && this.isTool && !this.pick;
  }

  /** Keeps a key until the tool in use is ready for it. */
  later(key: Omit<EarlyKey, "time">) {
    const waiting = this.early.find((e) => "key" in e && e.key === "Esc");
    // In case a tool never gets ready. Two quick ones are only a habit.
    const isStuck = waiting && "key" in waiting && Date.now() - waiting.time > 1000;
    if (key.key === "Esc" && isStuck) this.stopTool();
    else this.early.push({ ...key, time: Date.now() });
  }

  /** What the user did before a question that they have answered since doesn't count. */
  forgetEarly() {
    this.early = [];
  }

  /** Another one for each tool that starts. */
  get toolNumber(): number {
    return this.tool;
  }

  /** Ends whatever is waiting for a point. Returns whether the new tool may still go on. */
  startTool(): () => boolean {
    this.stopTool();
    this.leaveBorder();
    this.working = true;
    this.isTool = true;
    const mine = this.tool;
    return () => this.tool === mine;
  }

  /**
   * Clicks count while something is at work, even if they come before it asks for a point. Letting
   * go of what is dragged is one of them.
   */
  follow(work: Promise<unknown>, isTool = this.isTool) {
    this.working = true;
    this.isTool = isTool;
    const mine = this.tool;
    void work.finally(() => {
      if (this.tool !== mine) return;
      // If nothing changed after all.
      this.putBack();
      const { early } = this;
      this.working = false;
      this.isTool = false;
      this.mode.value = null;
      this.early = [];
      for (const next of early) {
        if (!("key" in next)) {
          if (!next.moved) this.settled = this.click(next.at, next.event);
        } else if (!next.isForTool) next.act();
      }
    });
  }

  stopTool() {
    this.tool++;
    this.working = false;
    this.isTool = false;
    this.early = [];
    this.cancelPick();
    this.putBack();
    this.pending.value = null;
    this.mode.value = null;
  }

  /** Lets the tool in use handle a key. Returns whether it did. */
  toolKey(key: string): boolean {
    const resume = this.pending.value?.resume;
    if (resume) {
      if (key === "Enter" || key === "Esc") resume();
      return true;
    }
    if (this.routing.value && key === "Esc") {
      this.routing.value.resume();
      return true;
    }
    if (this.routing.value && key !== "Tab") return true;
    if (key === "Shift+E" && this.pick) {
      this.cycleObjectSnap();
      return true;
    }
    const action = this.pick?.keys?.[key];
    if (!action) return false;
    action();
    this.redraw();
    return true;
  }

  get choosing(): boolean {
    return this.pick !== null;
  }

  cancelPick() {
    this.finishPick(null);
  }

  private finishPick(at: Point | null) {
    const { pick } = this;
    if (!pick) return;
    if (at && (this.routing.value || this.pending.value?.resume)) return;
    if (this.pending.value?.resume) this.pending.value = null;
    this.routing.value = null;
    const aimed = at && this.aimed(at);
    // After a quick movement nobody has looked yet for what is here.
    const looked = this.lookedAt;
    const needsElectrical = Boolean(pick.electrical && this.electricalSnapActive());
    const isKnown = !needsElectrical || !at || (looked && distance(looked, at) * this.view.scale < 1);
    const layer = this.connectionLayer();
    const kinds = this.connectionKinds();
    const reach = this.hotspotReach();
    const unsnapped = this.isCtrl;
    this.pick = null;
    this.hot = null;
    this.lookedAt = null;
    this.prompt.value = null;
    if (at) this.held.letGo(pick.hide);
    else this.held.clear();
    if (pick.hide) this.updateStates();
    const tool = this.tool;
    const finish = (point: Point | null) => {
      // The next distances are from here, as after any other click.
      if (point) this.mark = point;
      this.redraw();
      pick.resolve(this.tool === tool ? point : null);
    };
    if (isKnown || !at) finish(aimed);
    else {
      // Clicks that come meanwhile wait: see `early`.
      const found =
        reach > 0 ? api.connection(this.place, at, reach, layer, kinds) : Promise.resolve(null);
      const [x, y] = pick.hold ?? [0, 0];
      const held: Point = [at[0] + x, at[1] + y];
      const usual = !unsnapped && pick.snap ? this.snapped(held) : held;
      found.then((hot) => finish(hot ?? usual), () => finish(usual));
    }
  }

  // The mouse: drag the right button to pan, and the middle button to zoom. What the wheel does is in
  // Preferences. On a trackpad two fingers pan, and a pinch zooms, which arrives as Ctrl and the wheel.

  private listen(canvas: HTMLCanvasElement): () => void {
    let down: {
      button: number;
      x: number;
      y: number;
      moved: boolean;
      /** What is under the pointer, for dragging it. */
      found?: Promise<Summary[]>;
      /** What a board in space turns around, once Shift is held down. */
      pivot?: Vector;
    } | null = null;
    /** Where the pointer was last, on the page. */
    let last: Point = [0, 0];
    /** Shows the sphere where the pointer is, and what part of it that is. */
    const aim = (shift: boolean) => {
      if (!this.camera || !shift) {
        this.sphere.value = null;
        return;
      }
      const { x, y } = this.sphere.value ?? { x: last[0], y: last[1] };
      this.sphere.value = { x, y, turning: turningAt(last[0] - x, last[1] - y) };
    };
    /** Turns the board as the pointer moves. */
    const turn = (camera: Camera, pivot: Vector, before: Point) => {
      const sphere = this.sphere.value;
      const [dx, dy] = [last[0] - before[0], last[1] - before[1]];
      const { turning = "free" } = sphere ?? {};
      if (turning === "around" && sphere) {
        const angle = ([x, y]: Point) => Math.atan2(sphere.y - y, x - sphere.x);
        const by = ((angle(last) - angle(before)) * 180) / Math.PI;
        camera.rotate(0, 0, ((by + 540) % 360) - 180, pivot);
      } else {
        const [x, y] = [turning === "across" ? 0 : dy * 0.4, turning === "up" ? 0 : dx * 0.4];
        camera.rotate(x, y, 0, pivot);
      }
      this.redraw();
    };
    /** Moves what is seen while something is drawn or dragged at the edge of the window. */
    let stay: EdgeStay | null = null;
    const autoPan = () => {
      const how = panning(settings.value, this.editor);
      const isDragging = down?.moved && down.button === 0;
      const isBusy = (this.pick || isDragging) && !this.routing.value && !this.pending.value?.resume;
      // Without a button held down, the pointer can go past the edge to a panel.
      const isHere = down !== null || !this.isAway;
      const size: Point = [canvas.clientWidth, canvas.clientHeight];
      if (!how || !isBusy || !isHere || this.camera || !edgesAt(last, size).some(Boolean)) {
        stay = null;
        return;
      }
      stay ??= new EdgeStay(performance.now());
      const scale = this.view.scale / devicePixelRatio;
      const [dx, dy] = stay.pan(performance.now(), last, size, how, scale, this.isShift);
      if (dx === 0 && dy === 0) return;
      const from: Point = [this.view.x, this.view.y];
      this.pan(dx, dy);
      // New symbols and footprints have no area yet.
      if (this.kind === "schematic" || this.kind === "board") {
        [this.view.x, this.view.y] = within(from, [this.view.x, this.view.y], this.info.area);
      }
      const at = this.toScene(...last);
      this.pointer.value = at;
      if (this.band) this.band.to = at;
      if (this.pick?.electrical) void this.lookForConnection(at);
    };
    const timer = setInterval(autoPan, 16);
    const stop = new AbortController();
    const on = <K extends keyof HTMLElementEventMap>(
      name: K,
      handle: (event: HTMLElementEventMap[K]) => void,
    ) => canvas.addEventListener(name, handle, { signal: stop.signal, passive: false });
    const pos = (event: MouseEvent): Point => {
      const box = canvas.getBoundingClientRect();
      return [event.clientX - box.left, event.clientY - box.top];
    };

    on("pointerdown", (event) => {
      if (this.routing.value || this.pending.value?.resume) return;
      if (event.button === 2 || (this.camera && event.shiftKey)) event.preventDefault();
      canvas.focus();
      try {
        canvas.setPointerCapture(event.pointerId);
      } catch {
        // Synthetic or WebKit secondary-button events may reject pointer capture; window listeners still track the drag.
      }
      const [px, py] = pos(event);
      down = { button: event.button, x: px, y: py, moved: false };
      this.pointer.value = this.toScene(down.x, down.y);
      last = [down.x, down.y];
      if (this.camera) {
        aim(event.shiftKey);
        if (event.shiftKey) down.pivot = this.onSurface(this.pointer.value);
        return;
      }
      const handle = this.pick || event.button !== 0 ? -1 : this.handleAt(this.pointer.value);
      if (handle < 0 && event.button === 0) this.leaveBorder();
      if (handle >= 0) {
        down.moved = true;
        const control = event.ctrlKey || event.metaKey;
        this.follow(this.onHandle(this.selected[0], handle, control), true);
      } else if (this.editable && !this.pick && event.button === 0 && !event.shiftKey) {
        down.found = this.hit(this.toScene(down.x, down.y));
      }
    });
    const onMove = (event: PointerEvent) => {
      if (this.routing.value || this.pending.value?.resume) return;
      const [px, py] = pos(event);
      const at = this.toScene(px, py);
      if (down && down.button === 2 && !down.pivot) {
        this.pendingPointer = at;
      } else {
        this.pendingPointer = null;
        this.pointer.value = at;
      }
      const before = last;
      last = [px, py];
      // While the board turns, the sphere stays as it was when that began.
      if (!down?.pivot) aim(event.shiftKey);
      this.isAway = false;
      shift(event.shiftKey);
      this.setCtrl(event.ctrlKey);
      if (!down) {
        if (this.pick?.electrical) void this.lookForConnection(at);
        if (this.pick) this.redraw();
        void this.lookUnder(at);
        return;
      }
      if (this.camera && event.shiftKey && !down.pivot && (down.button === 2 || down.button === 0)) {
        aim(true);
        down.pivot = this.onSurface(at);
      }
      const far = Math.hypot(px - down.x, py - down.y) > CLICK_SLACK;
      if (!down.moved && !far) return;
      const first = !down.moved;
      down.moved = true;
      const canTurn = down.button === 2 || down.button === 0;
      if (canTurn && this.camera && down.pivot) {
        turn(this.camera, down.pivot, first ? [down.x, down.y] : before);
      } else if (down.button === 2) {
        const dx = first ? px - down.x : px - before[0];
        const dy = first ? py - down.y : py - before[1];
        this.pan(-dx, -dy);
      } else if (down.button === 1) {
        const dy = first ? py - down.y : py - before[1];
        this.zoom(Math.exp(-dy / 100), this.toScene(down.x, down.y));
      } else if (this.camera) {
        // Nothing is moved in 3D, and no area selected.
      } else if (!this.pick) {
        const from = this.toScene(down.x, down.y);
        const start = down;
        // On schematics, Always Drag keeps wires attached unless Ctrl toggles it; otherwise Ctrl drags wires along.
        const ctrl = event.ctrlKey || event.metaKey;
        const keepWires = this.kind === "schematic" ? sheetKeepWires(settings.value.alwaysDrag, ctrl) : ctrl;
        if (first && down.found && this.kind === "schematic") {
          this.isCtrlForDrag = event.ctrlKey;
          this.setCtrl(event.ctrlKey);
        }
        if (first && down.found) {
          void down.found.then((found) => {
            if (down !== start || this.pick) return;
            const object = found[0]?.object;
            if (object === undefined) this.band = { from, to: this.pointer.value };
            else {
              const objects = this.selected.includes(object) ? this.selected : [object];
              this.follow(this.onGrab(objects, from, keepWires), true);
            }
            this.redraw();
          });
        } else if (first) this.band = { from, to: at };
        else if (this.band) this.band.to = at;
        this.redraw();
      } else {
        this.redraw();
      }
    };
    const onUp = (event: PointerEvent) => {
      const start = down;
      down = null;
      if (this.pendingPointer) {
        this.pointer.value = this.pendingPointer;
        this.pendingPointer = null;
      }
      if (!start) return;
      if (start.button === 1 && !start.moved) {
        const action = actionFor(settings.value, heldIn(event), this.editor, true);
        if (action === "wheelInsight") this.onInsight({ x: event.clientX, y: event.clientY });
        return;
      }
      if (start.pivot) this.bump();
      aim(event.shiftKey);
      const [px, py] = pos(event);
      const at = this.toScene(px, py);
      if (this.band) {
        const { from, to } = this.band;
        const touching = this.touching();
        this.band = null;
        this.redraw();
        void this.selectIn(rect(from, to), touching, event.shiftKey);
      } else if (this.pick && start.button === 0) {
        this.setCtrl(event.ctrlKey);
        this.finishPick(at);
        this.isCtrlForDrag = false;
      } else if (this.working && start.button === 0) {
        this.early.push({ at, event, moved: start.moved });
      } else if (!start.moved && start.button === 0) {
        this.settled = this.click(at, event);
      } else if (!start.moved && start.button === 2) {
        if (this.pick) this.cancelPick();
        else this.onMenu({ x: event.clientX, y: event.clientY });
      }
    };
    on("pointermove", (event) => {
      if (!down) onMove(event);
    });
    window.addEventListener("pointermove", (event) => {
      if (down) onMove(event);
    }, { signal: stop.signal });
    window.addEventListener("pointerup", (event) => {
      if (down) onUp(event);
    }, { signal: stop.signal });
    on("pointercancel", () => {
      down = null;
      this.band = null;
      this.redraw();
    });
    on("pointerleave", () => {
      if (!down) aim(false);
      this.isAway = true;
      void this.lightUp();
    });
    const shift = (isShift: boolean) => {
      if (this.isShift === isShift) return;
      this.isShift = isShift;
      if (this.editor === "pcb") void this.lightUp();
    };
    for (const name of ["keydown", "keyup"] as const) {
      const watch = (event: KeyboardEvent) => {
        shift(event.shiftKey);
        if (!down) aim(event.shiftKey);
      };
      window.addEventListener(name, watch, { signal: stop.signal, capture: true });
    }
    // Keys that are let go in another program aren't heard of.
    window.addEventListener("blur", () => {
      shift(false);
      if (!down) aim(false);
      this.setCtrl(false);
    }, { signal: stop.signal });
    on("dblclick", (event) => {
      if (!this.pick) this.onOpen(event.ctrlKey || event.metaKey);
    });
    // macOS sends this for Ctrl and click as well, which Altium uses for nets.
    on("contextmenu", (event) => event.preventDefault());
    for (const name of ["keydown", "keyup"] as const) {
      const watch = (event: KeyboardEvent) => this.setCtrl(event.ctrlKey);
      window.addEventListener(name, watch, { signal: stop.signal, capture: true });
    }
    const trackpad = new Trackpad();
    let stepped = 0;
    on("wheel", (event) => {
      event.preventDefault();
      const [px, py] = pos(event);
      last = [px, py];
      const at = this.toScene(px, py);
      const pinched = pinchedBy(event, this.isCtrl, settings.value);
      if (pinched !== null) {
        this.zoom(pinched, at);
        return;
      }
      const held = heldIn(event);
      if (settings.value.trackpad && trackpad.sees(event) && (held === "" || held === "shift")) {
        if (this.camera && held === "shift") {
          this.camera.rotate(-event.deltaY * 0.4, -event.deltaX * 0.4, 0, this.onSurface(at));
          this.redraw();
        } else {
          this.pan(event.deltaX, event.deltaY);
        }
        return;
      }
      // macOS turns Shift and a wheel sideways.
      const turned = event.deltaY || event.deltaX;
      switch (actionFor(settings.value, held, this.editor)) {
        case "wheelZoom":
          this.zoom(zoomBy(turned), at);
          break;
        case "wheelVertical":
          this.pan(0, turned);
          break;
        case "wheelHorizontal":
          this.pan(turned, 0);
          break;
        case "wheelLayer":
          // A quick turn is many small ones on macOS.
          if (event.timeStamp - stepped < 80 || turned === 0) break;
          stepped = event.timeStamp;
          this.stepLayer(turned > 0 ? 1 : -1, false);
      }
    });
    return () => {
      clearInterval(timer);
      stop.abort();
    };
  }

  private touching(): boolean {
    if (!this.band || !settings.value.leftRightSelection) return false;
    const left = this.band.to[0] < this.band.from[0];
    return left !== this.view.mirrored;
  }

  /** What can be taken hold of: the board's border while it is edited, or the selected object. */
  private handles(): { handles: Point[]; sides: number } {
    if (this.border) return { handles: this.border, sides: this.border.length / 2 };
    const { handles = [], sides = 0 } = (this.editable && this.selection.value) || {};
    return { handles, sides };
  }

  /** Shows the handles of the board's border, until there is a click on nothing or on something else. */
  async editBorder() {
    this.stopTool();
    this.show2d();
    await this.select([]);
    await this.readBorder();
    this.redraw();
    this.bump();
  }

  private async readBorder() {
    this.border = await api.border(this.place);
    this.ring = await api.borderAfter(this.place, { type: "transform", motions: [] });
    // Files that can't be changed have none to show.
    this.regions.value = await api.boardRegions(this.place).catch(() => []);
    this.mode.value = t("Board shape: drag corners or sides, Ctrl adds a corner, Delete removes one");
  }

  /** Board Planning Mode. The place and scale of the view stay, also from 3D. */
  async planBoard() {
    if (this.kind !== "board" || this.planning) return;
    this.stopTool();
    this.show2d(true);
    this.setHighlight(null);
    this.planning = true;
    await this.select([]);
    await this.readBorder();
    this.redraw();
    this.bump();
  }

  leavePlanning() {
    if (!this.planning) return;
    this.planning = false;
    this.leaveBorder();
    this.redraw();
    this.bump();
  }

  leaveBorder() {
    if (!this.border || this.planning) return;
    this.border = null;
    this.mode.value = null;
    this.redraw();
    this.bump();
  }

  /** Which of the handles is at a point, or -1. */
  private handleAt(at: Point): number {
    const reach = (6 * devicePixelRatio) / this.view.scale;
    const { handles } = this.handles();
    const away = handles.map(([x, y]) => Math.hypot(x - at[0], y - at[1]));
    const nearest = Math.min(...away);
    return nearest <= reach ? away.indexOf(nearest) : -1;
  }

  async objectAt(at: Point): Promise<number | null> {
    return (await this.hit(at))[0]?.object ?? null;
  }

  /** The objects at a point, with the one a click selects first. */
  async hit(at: Point, applyFilter = true): Promise<Summary[]> {
    // Only the shape of the board can be changed then.
    if (this.planning) return [];
    const filtering = applyFilter && this.isFilteringSelection();
    const part = this.partAt(at);
    if (part) {
      if (filtering && !this.isSelectableKind(part.kind)) return [];
      return [part];
    }
    const reach = REACH * this.pixel;
    let found = await api.hit(this.place, at, reach, this.clickable());
    // Ratsnest connection lines are hoverable for live highlight, never selectable objects.
    if (applyFilter) found = found.filter((o) => o.kind !== "Connection");
    return filtering ? found.filter((o) => this.isSelectableKind(o.kind, Boolean(o.polygon))) : found;
  }

  private async click(at: Point, event: PointerEvent) {
    this.mark = at;
    this.lastClick = at;
    const control = event.ctrlKey || event.metaKey;
    const found = await this.hit(at, !(control || event.altKey));
    if (this.lastClick !== at) return;
    const wire = found.find((o) => o.net !== null);
    if (control || event.altKey) {
      if (wire?.net && event.shiftKey) await this.highlightAlso(wire.net);
      else if (wire?.net) await this.highlightNet(wire.net);
      else if (event.shiftKey) return;
      else this.setHighlight(null);
      return;
    }
    if (found.length === 0) {
      if (!event.shiftKey && settings.value.clickClears) await this.select([]);
      return;
    }
    const { object } = found[0];
    if (
      !event.shiftKey && this.kind === "schematic" && this.editable &&
      found[0].kind === "Wire" && this.selected.length === 1 && this.selected[0] === object
    ) {
      const points = this.selection.value?.handles ?? [];
      const side = points.length > 2 && nearestSide(points, at);
      if (side) {
        this.wireSegment = { from: side.from, to: side.to, at };
        this.redraw();
        return;
      }
    }
    if (!event.shiftKey) await this.select([object]);
    else if (this.selected.includes(object)) {
      await this.select(this.selected.filter((o) => o !== object));
    } else await this.select([...this.selected, object]);
  }

  /** Finds what the heads-up display should say about the pointer's position. */
  private async lookUnder(at: Point) {
    if (this.editor !== "pcb" || this.looking) return;
    this.looking = true;
    try {
      this.hover.value = await this.hit(at, false);
      await this.lightUp();
      // Give the pointer time to move on before asking again.
      await new Promise((resolve) => setTimeout(resolve, 60));
    } finally {
      this.looking = false;
    }
    // It may have stopped somewhere else meanwhile.
    if (this.pointer.value !== at && !this.isAway) void this.lookUnder(this.pointer.value);
  }

  /** Live highlighting, as in Preferences: the net under the pointer, or none. */
  private async lightUp() {
    // Tools use Shift for other things, and show what they are about themselves.
    const mayShow = !this.isAway && !this.pick && !this.camera && !this.planning;
    const light = mayShow ? toLight(this.hover.value, this.isShift, settings.value) : null;
    const key = light ? `net ${light.net}` : null;
    const mine = ++this.liveLater;
    if (key === (this.live?.key ?? null)) return;
    let live = null;
    if (light && key) {
      const { lit } = this;
      if (!lit.has(key)) lit.set(key, this.objectsOf(light));
      live = { key, objects: await lit.get(key)! };
    }
    // The pointer may be on something else by now, or the page may have changed.
    if (mine !== this.liveLater) return;
    this.live = live;
    this.updateStates();
    this.redraw();
  }

  private async objectsOf(light: Light): Promise<number[]> {
    return api.netObjects(this.place, light.net);
  }

  // For measuring, see bench.ts.

  get measuring() {
    return { renderer: this.renderer!, view: this.view, styles: this.styles() };
  }
}

/** A list with something more, or without it if it was there. */
const toggled = <T>(list: readonly T[], one: T): T[] =>
  list.includes(one) ? list.filter((other) => other !== one) : [...list, one];

/** The area between two opposite corners. */
export function rect(a: Point, b: Point): Rect {
  return [
    Math.min(a[0], b[0]),
    Math.min(a[1], b[1]),
    Math.max(a[0], b[0]),
    Math.max(a[1], b[1]),
  ];
}
