// A design space: one page of a document, how it is being looked at, and what is selected.
//
// It outlives the canvas it is drawn on. Canvases come and go with their tabs, because browsers
// allow only a few WebGL canvases at a time.

import {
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
} from "./api";
import { Ghost, Lines, Renderer, type Grid, type LayerStyle, type View } from "./renderer";
import { DEFAULTS, settings } from "./settings";
import { Signal } from "./signal";
import type { Units } from "./units";
import { covered, drawMarks } from "./violations";

export type SingleLayer = "off" | "gray" | "mono" | "hide";

export const MULTI_LAYER = 74;
export const KEEP_OUT_LAYER = 56;
const BOTTOM = 32;
const BOTTOM_LABELS = 84;
/** Layers that stay on top of the current layer. */
const ALWAYS_ABOVE = new Set([MULTI_LAYER, 81, 82, 83]);
/** Pixels (of the page, not the screen) the pointer may move during a click. */
const CLICK_SLACK = 4;
/** How close to an object a click has to be, in the same pixels. */
const REACH = 4;

const YELLOW = [255, 255, 0, 255];
const GREEN = [0, 160, 0, 255];
const WHITE = [255, 255, 255, 255];
const RED = [220, 0, 0, 255];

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
  /** What to do when the user goes to another layer meanwhile. */
  layerChanged?: () => void;
  /** What pressing a key does meanwhile, by the key's name. */
  keys?: Record<string, () => void>;
  /** What moves along with the pointer, and where the pointer holds it. */
  ghost?: (at: Point) => { shapes: Ghost; from: Point } | null;
  /** Objects not to draw meanwhile, because the ghost stands for them. */
  hide?: readonly number[];
}

/** An object that is being placed, for the Properties panel. */
export interface Pending {
  title: string;
  sections: Section[];
  set: (key: string, value: Value) => void;
}

/** The snap grids that `G` goes through in schematic editors, in mils. */
const SNAPS = [100, 10, 50];

export interface Highlight {
  name: string;
  objects: number[];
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
  /** Violations of design rules that are marked. */
  readonly violations = new Signal<Violation[]>([]);
  readonly selection = new Signal<Description | null>(null);
  readonly highlight = new Signal<Highlight | null>(null);
  readonly units: Signal<Units>;
  readonly prompt = new Signal<string | null>(null);
  /** How the tool in use does its work, for the heads-up display. */
  readonly mode = new Signal<string | null>(null);
  readonly hover = new Signal<Summary[]>([]);
  readonly pending = new Signal<Pending | null>(null);
  /** Mils between the points of the snap grid. */
  readonly snapPitch: Signal<number>;
  /** Position of the pointer relative to the scene's origin. */
  readonly pointer = new Signal<Point>([0, 0]);
  /** Where the pointer was last clicked, for the distances in the heads-up display. */
  mark: Point = [0, 0];

  layers: LayerInfo[];
  currentLayer: number;
  singleLayer: SingleLayer = "off";
  gridShown = true;

  private view: View = { x: 0, y: 0, scale: 1, mirrored: false };
  private fitted = false;
  private renderer: Renderer | null = null;
  private drawQueued = false;
  private selected: number[] = [];
  private under: Summary[] = [];
  private pick: Pick | null = null;
  private band: { from: Point; to: Point } | null = null;
  private overlayDrawn = false;
  /** Places on a sheet with a cross over them. */
  private crossed: Rect[] = [];
  /** Whether something is being looked for: what to connect to, and what is under the pointer. */
  private hovering = false;
  private looking = false;
  /** What a wire would connect to, near the pointer. */
  private hot: Point | null = null;

  /** What to do about a double click, a click with the right button, and a click on a net. */
  onOpen: () => void = () => {};
  onMenu: (at: { x: number; y: number }) => void = () => {};
  /** What to do when the user starts dragging objects. */
  onGrab: (objects: number[], at: Point, keepWires: boolean) => Promise<void> = async () => {};
  /** What to do when the user starts dragging one of the selected object's handles. */
  onHandle: (object: number, handle: number, control: boolean) => Promise<void> = async () => {};

  /** Changes when a tool stops, so that it knows not to ask for more. */
  private tool = 0;
  /** Whether a tool is at work, though it may not be asking for a point just now. */
  private working = false;
  /** A click that came while the tool was busy, for when it asks again. */
  private early: (EarlyClick | EarlyKey)[] = [];
  /** Whether what is at work asks for points. */
  private isTool = false;
  /** Done when what the last click selects is known. */
  settled: Promise<unknown> = Promise.resolve();

  static async open(place: Place, kind: Kind, editable: boolean): Promise<Space> {
    const [info, scene] = await Promise.all([api.pageInfo(place), api.pageScene(place)]);
    return new Space(place, kind, info, scene, editable);
  }

  /** Reads the page again after a change, and selects some objects on it. */
  async reload(objects: readonly number[]) {
    [this.info, this.scene] = await Promise.all([
      api.pageInfo(this.place),
      api.pageScene(this.place),
    ]);
    const description = objects.length > 0 ? await api.describe(this.place, [...objects]) : null;
    // The first object on a layer adds it. The user's choice of layers stays.
    const shown = new Map(this.layers.map((l) => [l.id, l.shown]));
    this.layers = this.info.layers.map((l) => ({ ...l, shown: shown.get(l.id) ?? l.shown }));
    this.renderer?.load(this.scene);
    // Objects have other numbers now. The next check knows them.
    this.violations.value = this.violations.value.map((v) => ({ ...v, objects: [] }));
    this.under = [];
    this.selected = [...objects];
    this.highlight.value = null;
    this.selection.value = description;
    this.updateStates();
    this.redraw();
    this.bump();
  }

  private constructor(
    readonly place: Place,
    readonly kind: Kind,
    public info: PageInfo,
    private scene: ArrayBuffer,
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
    this.snapPitch = new Signal(this.editor === "sch" ? sheetSnap : snap);
  }

  private bump() {
    this.version.value++;
  }

  // The canvas.

  attach(canvas: HTMLCanvasElement): () => void {
    const renderer = new Renderer(canvas);
    renderer.onLoad = () => this.redraw();
    renderer.load(this.scene);
    this.renderer = renderer;
    this.updateStates();
    const resize = () => {
      if (canvas.clientWidth === 0 || canvas.clientHeight === 0) return;
      canvas.width = Math.round(canvas.clientWidth * devicePixelRatio);
      canvas.height = Math.round(canvas.clientHeight * devicePixelRatio);
      if (!this.fitted) this.fit();
      this.redraw();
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
      this.drawNow();
    });
  }

  drawNow() {
    const { renderer } = this;
    if (!renderer) return;
    this.drawOverlay(renderer);
    renderer.draw(this.view, this.styles(), {
      background: this.editor === "sch" ? this.paper() : [0.2, 0.2, 0.2],
      grid: this.gridShown ? this.grid() : null,
      dim: this.highlight.value ? 0.8 : 0,
      whiten: this.editor === "pcb",
    });
  }

  private paper(): [number, number, number] {
    // Symbols have no sheet of their own, so the whole design space is the paper.
    return this.kind === "schematic" ? [0.44, 0.44, 0.44] : [1, 0.988, 0.972];
  }

  private grid(): Grid {
    const area = this.kind === "schematic" ? this.info.area : null;
    if (this.editor === "sch") {
      const above = this.kind === "schematic" ? 0 : null;
      return { above, area, offset: [0, 0], pitch: 100, color: [0.55, 0.55, 0.6, 0.35] };
    }
    const offset: Point = [
      this.info.datum[0] - this.info.origin[0],
      this.info.datum[1] - this.info.origin[1],
    ];
    const pitch = this.units.value === "mm" ? 1 / 0.0254 : 50;
    const above = this.layers.some((l) => l.id === 0 && l.used) ? 0 : null;
    return { above, area, offset, pitch, color: [0.55, 0.55, 0.6, 0.35] };
  }

  /** Every layer on show, bottom first, with the current one brought to the front. */
  private styles(): LayerStyle[] {
    if (this.editor === "sch") {
      const layers = new DataView(this.scene).getUint32(0, true);
      return Array.from({ length: layers }, (_, id) => ({ id, opacity: 1, tint: 0 }));
    }
    const front = this.currentLayer === BOTTOM ? [BOTTOM, BOTTOM_LABELS] : [this.currentLayer];
    const shown = this.layers.filter((l) => l.shown);
    const isFront = (l: LayerInfo) => front.includes(l.id) && !ALWAYS_ABOVE.has(l.id);
    const order = [
      ...shown.filter((l) => !isFront(l) && !ALWAYS_ABOVE.has(l.id)),
      ...shown.filter(isFront),
      ...shown.filter((l) => ALWAYS_ABOVE.has(l.id)),
    ];
    const labels = this.view.scale / devicePixelRatio > 0.35;
    return order
      .filter((l) => l.group !== "labels" || labels)
      .flatMap((l): LayerStyle[] => {
        const plain = l.id === 0 || front.includes(l.id) || ALWAYS_ABOVE.has(l.id);
        if (this.singleLayer === "off" || plain) return [{ id: l.id, opacity: 1, tint: 0 }];
        if (this.singleLayer === "hide") return [];
        return [{ id: l.id, opacity: 1, tint: this.singleLayer === "gray" ? 1 : 2 }];
      });
  }

  /** Ids of the layers that can be clicked, from the one that is drawn first. */
  clickable(): number[] {
    // Labels are above everything, and lie on their pads, which can be under other copper.
    const labels = new Set(this.layers.filter((l) => l.group === "labels").map((l) => l.id));
    const ids = this.styles().map((s) => s.id);
    return this.editor === "sch" ? ids : ids.filter((id) => !labels.has(id));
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
    if (this.editor === "sch" && this.selection.value && !pick?.hide) {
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
    if (this.editable && !pick) {
      const { handles = [], sides = 0 } = this.selection.value ?? {};
      // Its copper may be somewhere else, or there may be none, so the border of a polygon is shown.
      for (let i = 0; i < sides; i++) {
        const [corner, middle] = [handles[i], handles[sides + i]];
        lines.line(corner, middle, pixel, WHITE);
        lines.line(middle, handles[(i + 1) % sides], pixel, WHITE);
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
      const far = 1e6;
      const cross = this.editor === "sch" ? [90, 90, 90, 255] : WHITE;
      lines.line([at[0] - far, at[1]], [at[0] + far, at[1]], pixel, cross);
      lines.line([at[0], at[1] - far], [at[0], at[1] + far], pixel, cross);
      if (this.hot) {
        const size = 6 * pixel;
        lines.line([at[0] - size, at[1] - size], [at[0] + size, at[1] + size], 2 * pixel, RED);
        lines.line([at[0] - size, at[1] + size], [at[0] + size, at[1] - size], 2 * pixel, RED);
      }
      any = true;
    }
    const ghost = pick?.ghost?.(at);
    const under = ghost?.shapes.at(at[0] - ghost.from[0], at[1] - ghost.from[1]);
    if (any || this.overlayDrawn) renderer.setOverlay(lines.pack(under));
    this.overlayDrawn = any;
  }

  // Looking around.

  private get size(): { width: number; height: number } {
    return this.renderer?.canvas ?? { width: 1400, height: 900 };
  }

  /** How many mils a pixel on the page takes. */
  get pixel(): number {
    return devicePixelRatio / this.view.scale;
  }

  private visible(): Rect {
    const { width, height } = this.size;
    const { x, y, scale } = this.view;
    const [across, up] = [width / 2 / scale, height / 2 / scale];
    return [x - across, y - up, x + across, y + up];
  }

  private toScene(x: number, y: number): Point {
    const { width, height } = this.size;
    const { view } = this;
    const across = (x * devicePixelRatio - width / 2) / view.scale;
    const up = (height / 2 - y * devicePixelRatio) / view.scale;
    return [view.x + (view.mirrored ? -across : across), view.y + up];
  }

  /** Shows all of an area, or the whole document. */
  fit(area: Rect = this.info.area) {
    const { width, height } = this.size;
    const across = Math.max(area[2] - area[0], 1);
    const up = Math.max(area[3] - area[1], 1);
    this.view.x = (area[0] + area[2]) / 2;
    this.view.y = (area[1] + area[3]) / 2;
    this.setScale(Math.min(width / across, height / up));
    this.fitted = true;
  }

  private setScale(scale: number) {
    this.view.scale = Math.min(500, Math.max(0.002, scale));
    this.redraw();
  }

  /** Zooms while keeping what is under the pointer in place. */
  zoom(factor: number, at: Point = this.pointer.value) {
    const before = this.view.scale;
    this.setScale(before * factor);
    const keep = before / this.view.scale;
    this.view.x = at[0] - (at[0] - this.view.x) * keep;
    this.view.y = at[1] - (at[1] - this.view.y) * keep;
  }

  /** Shows the document at its real size, times `times`. */
  zoomTo(times: number) {
    this.zoom(((96 * devicePixelRatio) / 1000) * times / this.view.scale);
  }

  center(at: Point = this.pointer.value) {
    [this.view.x, this.view.y] = at;
    this.redraw();
  }

  private pan(dx: number, dy: number) {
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
    this.view.mirrored = !this.view.mirrored;
    this.redraw();
    this.bump();
  }

  get mirrored(): boolean {
    return this.view.mirrored;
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
    this.snapPitch.value = SNAPS[(at + 1) % SNAPS.length];
    this.redraw();
  }

  /** Where a click at a point would go for the tool in use. */
  private aimed(at: Point): Point {
    if (this.pick?.electrical && this.hot) return this.hot;
    return this.pick?.snap ? this.snapped(at) : at;
  }

  /** Looks for something to connect to near the pointer. */
  private async lookForConnection(at: Point) {
    if (this.hovering) return;
    this.hovering = true;
    try {
      // Altium's electrical grid reaches 40 mils.
      const found = await api.connection(this.place, at, 40);
      if (this.pick?.electrical) this.hot = found;
    } finally {
      this.hovering = false;
    }
    this.redraw();
    // The pointer may have moved on in the meantime.
    if (this.pick?.electrical && this.pointer.value !== at) {
      void this.lookForConnection(this.pointer.value);
    }
  }

  setSnap(mils: number) {
    this.snapPitch.value = mils;
    this.redraw();
  }

  /** The nearest point on the snap grid, which starts at the document's origin. */
  snapped(at: Point): Point {
    const pitch = this.snapPitch.value;
    const [x, y] = this.toUser(at);
    return this.fromUser([Math.round(x / pitch) * pitch, Math.round(y / pitch) * pitch]);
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
    const modes: SingleLayer[] = ["off", "gray", "mono", "hide"];
    this.singleLayer = modes[(modes.indexOf(this.singleLayer) + 1) % modes.length];
    this.redraw();
    this.bump();
  }

  // Selecting.

  get selectedObjects(): readonly number[] {
    return this.selected;
  }

  async select(objects: readonly number[]): Promise<Description | null> {
    this.selected = [...new Set(objects)];
    const wanted = this.selected;
    const description = wanted.length > 0 ? await api.describe(this.place, wanted) : null;
    // Something else may have been selected in the meantime.
    if (this.selected !== wanted) return null;
    this.selection.value = description;
    this.updateStates();
    this.redraw();
    return description;
  }

  selectAll() {
    void this.selectIn([-1e9, -1e9, 1e9, 1e9], true);
  }

  /** Selects what an area touches, or only what is completely in it. */
  async selectIn(area: Rect, touching: boolean, add = false) {
    const found = await api.selectArea(this.place, area, touching, this.clickable());
    await this.select(add ? [...this.selected, ...found] : found);
  }

  /** Selects a group of objects, as far as they are on layers on show. */
  async selectGroup(group: Group) {
    await this.select(await api.selectGroup(this.place, group, this.clickable()));
  }

  /** Selects the next object where the last click was. */
  selectNext() {
    if (this.under.length === 0) return;
    const at = this.under.findIndex((o) => o.object === this.selected[0]);
    void this.select([this.under[(at + 1) % this.under.length].object]);
  }

  setHighlight(highlight: Highlight | null) {
    this.highlight.value = highlight;
    this.updateStates();
    this.redraw();
  }

  async highlightNet(name: string, zoom = false) {
    const objects = await api.netObjects(this.place, name);
    if (objects.length === 0) return;
    this.setHighlight({ name, objects });
    if (zoom) {
      const { bounds } = await api.describe(this.place, objects);
      if (bounds) this.show(bounds);
    }
  }

  private updateStates() {
    const selected = this.selection.value?.members ?? [];
    const hidden = this.pick?.hide ?? [];
    const highlighted = this.highlight.value?.objects ?? [];
    this.renderer?.setStates(selected, highlighted, hidden, covered(this.violations.value));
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
    this.prompt.value = prompt;
    this.redraw();
    return new Promise((resolve) => {
      this.pick = { ...options, resolve };
      if (options.hide) this.updateStates();
      while (this.pick && this.early.length > 0) {
        const next = this.early.shift()!;
        if ("key" in next) next.act();
        else this.finishPick(next.at);
      }
    });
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

  /** Ends whatever is waiting for a point. Returns whether the new tool may still go on. */
  startTool(): () => boolean {
    this.stopTool();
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
    this.pending.value = null;
    this.mode.value = null;
  }

  /** Lets the tool in use handle a key. Returns whether it did. */
  toolKey(key: string): boolean {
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
    const aimed = at && this.aimed(at);
    // The next distances are from here, as after any other click.
    if (aimed) this.mark = aimed;
    this.pick = null;
    this.hot = null;
    this.prompt.value = null;
    if (pick.hide) this.updateStates();
    this.redraw();
    pick.resolve(aimed);
  }

  // The mouse, as in Altium: drag the right button to pan, Ctrl and the wheel to zoom, the wheel
  // to scroll, Shift and the wheel to scroll sideways, drag the middle button to zoom. A pinch on
  // a trackpad arrives as Ctrl and the wheel.

  private listen(canvas: HTMLCanvasElement): () => void {
    let down: {
      button: number;
      x: number;
      y: number;
      moved: boolean;
      /** What is under the pointer, for dragging it. */
      found?: Promise<Summary[]>;
    } | null = null;
    const stop = new AbortController();
    const on = <K extends keyof HTMLElementEventMap>(
      name: K,
      handle: (event: HTMLElementEventMap[K]) => void,
    ) => canvas.addEventListener(name, handle, { signal: stop.signal, passive: false });

    on("pointerdown", (event) => {
      canvas.focus();
      canvas.setPointerCapture(event.pointerId);
      down = { button: event.button, x: event.offsetX, y: event.offsetY, moved: false };
      this.pointer.value = this.toScene(down.x, down.y);
      const handle = this.pick || event.button !== 0 ? -1 : this.handleAt(this.pointer.value);
      if (handle >= 0) {
        down.moved = true;
        const control = event.ctrlKey || event.metaKey;
        this.follow(this.onHandle(this.selected[0], handle, control), true);
      } else if (this.editable && !this.pick && event.button === 0 && !event.shiftKey) {
        down.found = this.hit(this.toScene(down.x, down.y));
      }
    });
    on("pointermove", (event) => {
      const at = this.toScene(event.offsetX, event.offsetY);
      this.pointer.value = at;
      if (!down) {
        if (this.pick?.electrical) void this.lookForConnection(at);
        if (this.pick) this.redraw();
        void this.lookUnder(at);
        return;
      }
      const far = Math.hypot(event.offsetX - down.x, event.offsetY - down.y) > CLICK_SLACK;
      if (!down.moved && !far) return;
      const first = !down.moved;
      down.moved = true;
      if (down.button === 2) {
        this.pan(-event.movementX, -event.movementY);
      } else if (down.button === 1) {
        this.zoom(Math.exp(-event.movementY / 100), this.toScene(down.x, down.y));
      } else if (!this.pick) {
        const from = this.toScene(down.x, down.y);
        const start = down;
        // As in Altium, Ctrl drags wires along.
        const keepWires = event.ctrlKey || event.metaKey;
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
    });
    on("pointerup", (event) => {
      const start = down;
      down = null;
      if (!start) return;
      const at = this.toScene(event.offsetX, event.offsetY);
      if (this.band) {
        const { from, to } = this.band;
        const touching = this.touching();
        this.band = null;
        this.redraw();
        void this.selectIn(rect(from, to), touching, event.shiftKey);
      } else if (this.pick && start.button === 0) {
        this.finishPick(at);
      } else if (this.working && start.button === 0) {
        this.early.push({ at, event, moved: start.moved });
      } else if (!start.moved && start.button === 0) {
        this.settled = this.click(at, event);
      } else if (!start.moved && start.button === 2) {
        if (this.pick) this.cancelPick();
        else this.onMenu({ x: event.clientX, y: event.clientY });
      }
    });
    on("pointercancel", () => {
      down = null;
      this.band = null;
      this.redraw();
    });
    on("dblclick", (event) => {
      if (!this.pick && !event.ctrlKey && !event.metaKey) this.onOpen();
    });
    // macOS sends this for Ctrl and click as well, which Altium uses for nets.
    on("contextmenu", (event) => event.preventDefault());
    on("wheel", (event) => {
      event.preventDefault();
      if (event.ctrlKey || event.metaKey) {
        const at = this.toScene(event.offsetX, event.offsetY);
        this.zoom(Math.exp(-event.deltaY / 200), at);
        return;
      }
      // macOS already turns Shift and a mouse wheel sideways.
      const sideways = event.shiftKey && event.deltaX === 0;
      if (sideways) this.pan(event.deltaY, 0);
      else this.pan(event.deltaX, event.deltaY);
    });
    return () => stop.abort();
  }

  private touching(): boolean {
    if (!this.band || !settings.value.leftRightSelection) return false;
    const left = this.band.to[0] < this.band.from[0];
    return left !== this.view.mirrored;
  }

  /** Which of the selected object's handles is at a point, or -1. */
  private handleAt(at: Point): number {
    const reach = (6 * devicePixelRatio) / this.view.scale;
    const handles = (this.editable && this.selection.value?.handles) || [];
    const away = handles.map(([x, y]) => Math.hypot(x - at[0], y - at[1]));
    const nearest = Math.min(...away);
    return nearest <= reach ? away.indexOf(nearest) : -1;
  }

  async objectAt(at: Point): Promise<number | null> {
    return (await this.hit(at))[0]?.object ?? null;
  }

  /** The objects at a point, with the one a click selects first. */
  hit(at: Point): Promise<Summary[]> {
    const reach = (REACH * devicePixelRatio) / this.view.scale;
    return api.hit(this.place, at, reach, this.clickable());
  }

  private async click(at: Point, event: PointerEvent) {
    this.mark = at;
    const found = await this.hit(at);
    this.under = found;
    const wire = found.find((o) => o.net !== null);
    const control = event.ctrlKey || event.metaKey;
    if (control || event.altKey) {
      if (wire?.net) await this.highlightNet(wire.net);
      else this.setHighlight(null);
      return;
    }
    if (found.length === 0) {
      if (!event.shiftKey && settings.value.clickClears) await this.select([]);
      return;
    }
    const { object } = found[0];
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
      this.hover.value = await this.hit(at);
      // Give the pointer time to move on before asking again.
      await new Promise((resolve) => setTimeout(resolve, 60));
    } finally {
      this.looking = false;
    }
  }

  // For measuring, see bench.ts.

  get measuring() {
    return { renderer: this.renderer!, view: this.view, styles: this.styles() };
  }
}

/** The area between two opposite corners. */
export function rect(a: Point, b: Point): Rect {
  return [
    Math.min(a[0], b[0]),
    Math.min(a[1], b[1]),
    Math.max(a[0], b[0]),
    Math.max(a[1], b[1]),
  ];
}
