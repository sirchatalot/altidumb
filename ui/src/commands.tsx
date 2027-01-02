// Everything the menus and shortcuts can do, by name.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import type { ReactNode } from "react";
import { CartesianGridDialog } from "./CartesianGridDialog";
import { api, type Along, type Annotation, type Comparison, type Edit, type ItemKind, type Kind, type Point, type Reach, type Rect } from "./api";
import {
  active,
  attempt,
  change,
  closeActive,
  closeProject,
  compiledPath,
  isLibrary,
  crossProbe,
  dialog,
  documents,
  goTo,
  makeOutput,
  checkComponents,
  fileName,
  newDocument,
  openDocument,
  openPath,
  panelIsOpen,
  PANELS,
  project,
  save,
  saveAll,
  showPanel,
  spaceFor,
  step,
  stepDocument,
  stepPart,
  show,
  togglePanel,
  type PanelId,
  validate,
} from "./app";
import { askForText, askYesNo, FindDialog, findNext, JumpDialog, LocationDialog, MeasureDialog, tell } from "./dialogs";
import { AlignDialog } from "./AlignDialog";
import { BillDialog } from "./BillDialog";
import { ArrayDialog } from "./ArrayDialog";
import { OutlineDialog } from "./OutlineDialog";
import { ChangeOrderDialog } from "./ChangeOrderDialog";
import { boardOrder, sheetOrder } from "./differences";
import { DifferencesDialog } from "./DifferencesDialog";
import { candidates, ClassesDialog } from "./ClassesDialog";
import { PartDialog } from "./PartDialog";
import { PasteArrayDialog, PasteSpecialDialog } from "./PasteSpecialDialog";
import { PdfDialog } from "./PdfDialog";
import { PolygonDialog } from "./PolygonDialog";
import { VariantsDialog } from "./VariantsDialog";
import { variantFor } from "./variants";
import { ProjectOptionsDialog } from "./ProjectOptionsDialog";
import { needsLook, OrderDialog } from "./OrderDialog";
import { compareWithLast, fetchRevisions, push, refreshVersions, showStorage } from "./versions";
import { askForBranch, askToRestore, pullAndAsk, showCommit } from "./VersionDialogs";
import { PreferencesDialog } from "./PreferencesDialog";
import { RuleCheckDialog } from "./RuleCheckDialog";
import { RulesDialog } from "./RulesDialog";
import { SimilarDialog } from "./SimilarDialog";
import { SmartPasteDialog } from "./SmartPasteDialog";
import { StackDialog } from "./StackDialog";
import { TeardropsDialog } from "./TeardropsDialog";
import { rect, type Space } from "./space";
import * as tools from "./tools";
import { length, parseLength } from "./units";
import { FootprintWizard } from "./FootprintWizard";
import { addExisting, addNew, importDesign, newProject, removeFile, sheetFromSymbol, symbolFromSheet } from "./projectfiles";
import { AboutDialog, BoardInformationDialog, ShortcutsDialog } from "./HelpDialogs";
import { unrouteAll, unrouteComponent, unrouteConnection, unrouteNet } from "./unroute";
import { forgetAll, recentDocuments, recentProjects } from "./recent";
import { placePicture } from "./pictures";
import { StepDialog } from "./StepDialog";
import { set as setPreferences, settings } from "./settings";
import { BodyDialog } from "./BodyDialog";
import { importChanges, NewDrawingDialog } from "./drawings";
import { PartsManager } from "./PartsManager";
import { ReplaceDialog } from "./ReplaceDialog";
import { PinsDialog } from "./PinsDialog";
import { SymbolWizard } from "./SymbolWizard";
import { PrivacyDialog } from "./PrivacyDialog";
import { askForColor, clearNetColors, colorNets, toggleNetColors } from "./ColorDialog";
import { NET_COLORS } from "./colors";
import { areColorsShown } from "./netcolors";
import { lastPlace, openAt } from "./menu";
import { showViolation, violationsHere } from "./violations";
import { plural, t } from "./language";

export interface Command {
  /** Works only in this kind of editor. */
  editor?: "sch" | "pcb";
  /** Works only in documents that can be changed, of this kind if one is given. */
  edits?: true | "library" | "shapes" | "copper" | "design" | Kind | Kind[];
  /** Works only while a board is shown in 3D. */
  in3d?: true;
  /** Works without an open document. */
  always?: boolean;
  /** Whether a check mark shows next to it. */
  checked?: (space: Space | null) => boolean;
  run: (space: Space) => void | Promise<unknown>;
}

const DESIGNS = ["PrjPcb", "SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib", "PCBDwf"];

async function openFiles(extensions: string[], name: string) {
  const filters = [{ name, extensions }];
  const paths = await open({ multiple: true, filters });
  for (const path of paths ?? []) await openPath(path);
}

const EVERYWHERE: Rect = [-1e9, -1e9, 1e9, 1e9];

/** Asks for two opposite corners. Gives null if the user cancels. */
async function chooseArea(space: Space): Promise<Rect | null> {
  const a = await space.choose(t("Choose First Corner"));
  if (!a) return null;
  const b = await space.choose(t("Choose Second Corner"), { corner: a });
  return b && rect(a, b);
}

async function zoomArea(space: Space) {
  const area = await chooseArea(space);
  if (area) space.fit(area);
}

async function selectInside(space: Space) {
  const area = await chooseArea(space);
  if (area) await space.selectIn(area, false);
}

async function selectTouching(space: Space) {
  const area = await chooseArea(space);
  if (area) await space.selectIn(area, true);
}

/** Asks for the two ends of a line. */
async function chooseLine(space: Space): Promise<Point[] | null> {
  const from = await space.choose(t("Choose Line Start"));
  if (!from) return null;
  const to = await space.choose(t("Choose Line End"), { preview: (at) => [[from, at]] });
  return to && [from, to];
}

/** Asks for a line around something, which follows the pointer from one click to the next. */
async function chooseLasso(space: Space): Promise<Point[] | null> {
  const from = await space.choose(t("Choose Lasso Start"));
  if (!from) return null;
  const line = [from];
  const follow = (at: Point) => {
    const last = line[line.length - 1];
    // A few pixels are enough for a smooth line.
    if (Math.hypot(at[0] - last[0], at[1] - last[1]) > 3 * space.pixel) line.push(at);
  };
  const stop = space.pointer.subscribe(() => follow(space.pointer.value));
  try {
    const end = await space.choose(t("Choose Lasso End"), {
      preview: (at) => [...line, at].map((p, i, all) => [p, all[(i + 1) % all.length]]),
    });
    return end && line.length > 2 ? [...line, end] : null;
  } finally {
    stop();
  }
}

type Chooser = (space: Space) => Promise<Point[] | null>;

async function selectByLine(space: Space, choose: Chooser) {
  const line = await choose(space);
  if (line) {
    const categories = space.allowedSelectionCategories();
    await space.select(await api.selectByLine(space.place, line, null, space.clickable(), categories));
  }
}

/** Takes what a line touches or goes around out of the selection. */
async function deselectByLine(space: Space, choose: Chooser) {
  const line = await choose(space);
  if (!line) return;
  const objects = [...space.selectedObjects];
  const found = await api.selectByLine(space.place, line, objects, space.clickable());
  await space.select(objects.filter((o) => !found.includes(o)));
}

async function selectOutside(space: Space) {
  const area = await chooseArea(space);
  if (area) await space.selectGroup({ type: "outside", area });
}

async function zoomAroundPoint(space: Space) {
  const middle = await space.choose(t("Choose Center Point"));
  if (!middle) return;
  const mirrored = (p: Point): Point => [2 * middle[0] - p[0], 2 * middle[1] - p[1]];
  const b = await space.choose(t("Choose Corner"), {
    preview: (at) => {
      const [x1, y1] = mirrored(at);
      const [x2, y2] = at;
      return [
        [[x1, y1], [x2, y1]],
        [[x2, y1], [x2, y2]],
        [[x2, y2], [x1, y2]],
        [[x1, y2], [x1, y1]],
      ];
    },
  });
  if (!b) return;
  const a = mirrored(b);
  space.fit([
    Math.min(a[0], b[0]),
    Math.min(a[1], b[1]),
    Math.max(a[0], b[0]),
    Math.max(a[1], b[1]),
  ]);
}

function showMeasurement(space: Space, from: Point, to: Point) {
  space.measure(from, to);
  return new Promise<void>((done) => {
    const close = () => {
      dialog.value = null;
      done();
    };
    dialog.value = <MeasureDialog from={from} to={to} close={close} />;
  });
}

/** Keeps measuring until the user cancels, as Altium does. */
async function measure(space: Space) {
  for (;;) {
    const from = await space.choose(t("Select Measure Start Point"), { snap: true, electrical: true });
    if (!from) return;
    const to = await space.choose(t("Select Measure End Point"), {
      snap: true,
      electrical: true,
      preview: (at) => [[from, at]],
    });
    if (!to) return;
    await showMeasurement(space, from, to);
  }
}

async function probe(space: Space) {
  let object = space.selectedObjects[0];
  if (object === undefined) {
    const at = await space.choose(t("Choose Object to Cross Probe"));
    if (!at) return;
    const shown = space.layers.filter((l) => l.shown).map((l) => l.id);
    const [found] = await api.hit(space.place, at, 5, shown);
    if (!found) return;
    object = found.object;
    await space.select([object]);
  }
  await crossProbe(space, object);
}

function selectNet(space: Space) {
  const net = space.selection.value?.objects.find((o) => o.net)?.net;
  if (!net) return askForNet(space, (objects) => space.select(objects));
  return api.netObjects(space.place, net).then((objects) => space.select(objects));
}

function askForNet(space: Space, use: (objects: number[], name: string) => unknown) {
  const items = space.info.nets.map((n) => n.name);
  const chosen = async (name: string) => use(await api.netObjects(space.place, name), name);
  dialog.value = <JumpDialog title={t("Net Name")} items={items} choose={(n) => attempt(chosen(n))} />;
}

function jumpToComponent(space: Space) {
  const { components } = space.info;
  const choose = (name: string) => {
    const wanted = name.toLowerCase();
    const objects = components.filter((c) => c.name.toLowerCase() === wanted).map((c) => c.object);
    attempt(goTo(space.place, objects));
  };
  const items = components.map((c) => c.name);
  dialog.value = <JumpDialog title={t("Component Designator")} items={items} choose={choose} />;
}

/** Lets the user choose among objects of some kinds by their names, and goes to it. */
async function jumpToNamed(space: Space, title: string, kinds: string[]) {
  const found = await api.named(space.place, kinds);
  const choose = (name: string) =>
    attempt(goTo(space.place, found.filter((f) => f[1] === name).map((f) => f[0])));
  const items = [...new Set(found.map((f) => f[1]))];
  dialog.value = <JumpDialog title={title} items={items} choose={choose} />;
}

/** Which error marker was shown last. */
const lastMarkers = new WeakMap<Space, string>();

/** Goes to an error marker, and to the next one each time. */
async function jumpToMarker(space: Space) {
  const marked = space.violations.value.filter((v) => v.objects.length > 0 || v.mark);
  if (marked.length === 0) return tell(t("Jump to Error Marker"), t("There are no error markers."));
  const last = marked.findIndex((v) => v.text === lastMarkers.get(space));
  const next = marked[(last + 1) % marked.length];
  lastMarkers.set(space, next.text);
  await showViolation(space, next);
}

function jumpToOrigin(space: Space, absolute: boolean) {
  const { origin } = space.info;
  space.center(absolute ? [-origin[0], -origin[1]] : space.fromUser([0, 0]));
}

/** What the user is asked to click for each way to follow a connection. */
const CONNECTED: Record<Reach, string> = {
  copper: t("Choose Connected Copper"),
  physical: t("Choose Physical Connection"),
  physicalOnLayer: t("Choose Physical Connection"),
  physicalWithPads: t("Choose Physical Connection"),
  component: t("Choose Component"),
  componentNets: t("Choose Component"),
};

/**
 * Selects what is connected to the selected objects. If there are none, the user clicks one after
 * the other, and all that is found stays selected.
 */
async function selectConnected(space: Space, reach: Reach) {
  const find = (objects: number[]) => {
    const group = { type: "connected", objects, reach } as const;
    return api.selectGroup(space.place, group, space.clickable());
  };
  if (space.selectedObjects.length > 0) {
    await space.select(await find([...space.selectedObjects]));
    return;
  }
  for (;;) {
    const at = await space.choose(CONNECTED[reach]);
    if (!at) return;
    const object = await space.objectAt(at);
    if (object !== null) await space.select([...space.selectedObjects, ...(await find([object]))]);
  }
}

/** Takes objects in an area out of the selection, or those outside it. */
async function deselectArea(space: Space, touching: boolean, outside = false) {
  const area = await chooseArea(space);
  if (!area) return;
  const objects = [...space.selectedObjects];
  const found = await api.selectAmong(space.place, objects, area, touching, space.clickable());
  await space.select(objects.filter((o) => found.includes(o) === outside));
}

async function deselectLayer(space: Space) {
  const objects = [...space.selectedObjects];
  const layers = [space.currentLayer];
  const found = await api.selectAmong(space.place, objects, EVERYWHERE, true, layers);
  await space.select(objects.filter((o) => !found.includes(o)));
}

async function deselectFree(space: Space) {
  const free = await api.selectGroup(space.place, { type: "free" }, space.clickable());
  await space.select(space.selectedObjects.filter((o) => !free.includes(o)));
}

/** Selects what isn't, and the other way around. */
async function toggleSelection(space: Space) {
  const all = await api.selectArea(space.place, EVERYWHERE, true, space.clickable());
  await space.select(all.filter((o) => !space.selectedObjects.includes(o)));
}

/** Whole layers can't be selected by area alone, so this looks only at the current one. */
async function selectLayer(space: Space) {
  await space.select(await api.selectArea(space.place, EVERYWHERE, true, [space.currentLayer]));
}

async function chooseSnap(space: Space) {
  const units = space.units.value;
  const now = length(space.snapPitch.value, units);
  const [text] = (await askForText(t("Snap Grid"), [{ label: t("Grid"), text: now }])) ?? [];
  const pitch = text === undefined ? null : parseLength(text, units);
  if (pitch && pitch > 0) space.setSnap(pitch);
}

const rotate = (space: Space, way: 1 | -1) =>
  tools.transformSelection(space, (around) => tools.spaceTurn(space, way, around));

async function manageVariants() {
  const open = project.value;
  if (!open) throw t("Open a project first");
  const [parts, all] = await Promise.all([
    api.projectParts(open.path),
    api.projectVariants(open.path),
  ]);
  dialog.value = <VariantsDialog path={open.path} parts={parts} variants={all} />;
}

async function projectOptions() {
  const open = project.value;
  if (!open) throw t("Open a project first");
  const [settings, usual] = await api.projectSettings(open.path);
  dialog.value = <ProjectOptionsDialog path={open.path} settings={settings} usual={usual} />;
}

/** Kept for the next time. */
let lastAngle = "90";

async function rotateBy(space: Space) {
  if (space.selectedObjects.length === 0) return;
  const title = t("Rotation Angle (Degrees)");
  const answer = await askForText(title, [{ label: t("Angle"), text: lastAngle }]);
  const degrees = Number(answer?.[0].replace(",", "."));
  // Altium turns by whole circles at most, clockwise if the angle is negative.
  if (!Number.isFinite(degrees) || degrees === 0 || Math.abs(degrees) > 360) return;
  lastAngle = String(degrees);
  await tools.rotateSelection(space, degrees);
}

async function moveBy(space: Space) {
  if (space.selectedObjects.length === 0) return;
  const units = space.units.value;
  const distances = await askForText(t("Move Selection by X, Y"), [
    { label: "X", text: "0" },
    { label: "Y", text: "0" },
  ]);
  const [x, y] = distances?.map((text) => parseLength(text, units)) ?? [];
  if (x == null || y == null) return;
  await tools.transformSelection(space, () => ({ type: "move", by: [x, y] }));
}

/** Changes the component after asking for texts. */
async function ask(
  space: Space,
  title: string,
  fields: Parameters<typeof askForText>[1],
  edit: (texts: string[]) => Edit,
) {
  const texts = await askForText(title, fields);
  if (texts) await change(space, () => edit(texts));
}

const newComponent = (space: Space) =>
  ask(space, t("New Component"), [{ label: t("Name"), text: space.editor === "sch" ? "Component" : "PCBCOMPONENT" }], ([name]) => {
    return { type: "addComponent", name };
  });

const renameComponent = (space: Space) =>
  ask(space, t("Rename Component"), [{ label: t("Name"), text: space.info.component }], ([name]) => {
    return { type: "rename", name };
  });

const duplicateComponent = (space: Space) =>
  ask(space, t("Copy Component"), [{ label: t("Name"), text: `${space.info.component}_1` }], ([name]) => {
    return { type: "duplicateComponent", name };
  });

const addParameter = (space: Space) =>
  ask(
    space,
    t("Add Parameter"),
    [{ label: t("Name") }, { label: t("Value"), optional: true }],
    ([name, value]) => {
      const object = space.kind === "schematic" ? space.selectedObjects[0] : undefined;
      return { type: "addParameter", name, value, object };
    },
  );

const addFootprint = (space: Space) =>
  ask(space, t("Add Footprint"), [{ label: t("Name") }], ([name]) => ({ type: "addFootprint", name }));

/** Numbers the parts of the project, or takes their numbers away. */
async function annotate(how: Annotation) {
  const sheets = await api.annotate(compiledPath(), how);
  const count = sheets.reduce((sum, sheet) => sum + sheet.designators.length, 0);
  if (count === 0) return tell(t("Annotate"), t("There are no designators to update."));
  const question = plural(
    count,
    "There is {n} designator requiring update. Proceed with changes?",
    "There are {n} designators requiring update. Proceed with changes?",
  );
  if (!(await askYesNo(t("Annotate"), question))) return;
  const front = active.value;
  for (const { path, designators } of sheets) {
    // Opened, so that nothing changes out of sight.
    const { info } = await openDocument(path);
    const space = await spaceFor({ path, page: 0 }, info);
    await change(space, () => ({ type: "annotate", designators }), false);
  }
  if (front) await goTo(front.place);
}

/** Looks for objects like the selected one, or like one the user clicks. */
async function findSimilar(space: Space) {
  let object: number | undefined = space.selectedObjects[0];
  if (object === undefined) {
    const at = await space.choose(t("Choose Object"));
    if (!at) return;
    object = (await space.objectAt(at)) ?? undefined;
    if (object === undefined) return;
    await space.select([object]);
  }
  const { objects, sections } = await api.describe(space.place, [object]);
  dialog.value = <SimilarDialog space={space} model={objects[0]} sections={sections} />;
}

/** What is drawn of the symbols in the library in front. */
const shownOf = () =>
  documents.value.find((d) => d.path === active.value?.place.path)?.info.state?.shown;

/** The open project, and its board that is in front, or open, or the first one. */
function boardOfProject(): [project: string, board: string] {
  const open = project.value;
  if (!open) throw t("Open the project first, so that the board and its sheets are known");
  const boards = open.documents.filter((d) => d.kind === "board" && d.exists).map((d) => d.path);
  const front = active.value?.place.path;
  const isOpen = (path: string) => documents.value.some((d) => d.path === path);
  const board = boards.find((path) => path === front) ?? boards.find(isOpen) ?? boards[0];
  if (!board) throw t("The project has no PCB document");
  return [open.path, board];
}

/** Shows how a board of the project differs from its schematic, if it does. */
async function compare(show: (board: string, found: Comparison) => ReactNode) {
  const [path, board] = boardOfProject();
  const found = await api.compareBoard(path, board);
  const shown = show(board, found);
  if (!shown) return tell(t("Engineering Change Order"), t("No differences were detected."));
  await goTo({ path: board, page: 0 });
  dialog.value = shown;
}

const compareBoard = () =>
  compare((board, { differences }) => {
    const orders = differences.map((difference) => boardOrder(board, difference));
    return orders.length > 0 && <ChangeOrderDialog board={board} orders={orders} />;
  });

const compareSchematic = () =>
  compare((board, { back }) => {
    const orders = back.map(sheetOrder);
    return orders.length > 0 && <ChangeOrderDialog board={board} orders={orders} />;
  });

const showDifferences = () =>
  compare(
    (board, found) =>
      found.differences.length > 0 && <DifferencesDialog board={board} found={found} />,
  );

async function showBill() {
  const path = compiledPath();
  const variant = variantFor(path);
  const lines = await api.billOfMaterials(path, variant);
  dialog.value = <BillDialog path={path} variant={variant} lines={lines} />;
}

const align = (horizontal: Along | null, vertical: Along | null): Command => ({
  edits: true,
  run: (space) => {
    // Pins that are off the grid of a sheet can't be wired.
    const isEven = [horizontal, vertical].includes("distribute");
    const grid = space.editor === "sch" && isEven ? { grid: space.snapPitch.value } : {};
    return tools.arrange(space, { horizontal, vertical, ...grid });
  },
});

/** The layer of connection lines: see crates/engine/src/layers.rs. */
const CONNECTIONS = 85;

/** Measures between the edges of objects, until the user cancels. */
async function measureObjects(space: Space) {
  for (;;) {
    const ask = async (prompt: string) => {
      const at = await space.choose(prompt);
      return at && space.objectAt(at);
    };
    const one = await ask(t("Select First Primitive to Measure"));
    if (one === null) return;
    const other = await ask(t("Select Second Primitive to Measure"));
    if (other === null) return;
    const [from, to] = await api.nearest(space.place, one, other);
    await showMeasurement(space, from, to);
  }
}

/** Says how long the selected tracks and arcs are together. */
async function measureSelected(space: Space) {
  const [mils, count] = await api.lengthOf(space.place, space.selectedObjects);
  if (count === 0) return tell(t("Measure Selected Objects"), t("Select tracks or arcs first."));
  const long = `${length(mils, "mil")} (${length(mils, "mm")})`;
  const said = plural(count, "The selected object is {long} long.", "The {n} selected tracks and arcs are {long} long.", { long });
  tell(t("Measure Selected Objects"), said);
}

/** Makes a board darker or lighter around what is highlighted, in tenths. */
function dim(space: Space, by: 1 | -1) {
  const dimming = Math.round(settings.value.dimming * 10 + by) / 10;
  setPreferences({ dimming: Math.max(0.1, Math.min(1, dimming)) });
  space.redraw();
}

async function setOrigin(space: Space) {
  const at = await space.choose(t("Choose Origin"), { snap: true, electrical: true });
  if (at) await change(space, () => ({ type: "origin", at }));
}

const shape = (kind: ItemKind) => (space: Space) => tools.placeShape(space, kind);

const panels = Object.fromEntries(
  (Object.keys(PANELS) as PanelId[]).map((id): [string, Command] => [
    `panel.${id}`,
    { always: true, checked: () => panelIsOpen(id), run: () => togglePanel(id) },
  ]),
);

const withoutEnding = (path: string) => fileName(path).replace(/\.[^.]*$/, "");

/** The sheets of the project, or this one if it is in none. */
function sheetsOf({ place }: Space): string[] {
  const own = project.value?.documents.some((d) => d.path === place.path) ? project.value : null;
  const sheets = own?.documents.filter((d) => d.exists && d.kind === "schematic");
  return sheets?.map((d) => d.path) ?? [place.path];
}

async function manageParts(space: Space, withFootprints: boolean) {
  const sheets = await api.partRows(sheetsOf(space));
  let footprints: string[] | null = null;
  if (withFootprints) {
    const libraries = project.value?.documents.filter((d) => d.exists && d.kind === "footprintLibrary") ?? [];
    // One that can't be read has no names to offer.
    const found = await Promise.all(libraries.map((d) => api.openDocument(d.path).catch(() => null)));
    footprints = [...new Set(found.flatMap((info) => info?.pages.map((p) => p.name) ?? []))].sort();
  }
  dialog.value = <PartsManager space={space} sheets={sheets} footprints={footprints} />;
}

/** Design, Make Schematic Library: from all sheets of the project, or from this one if it is in none. */
async function makeSymbols(space: Space) {
  const { place } = space;
  const own = project.value?.documents.some((d) => d.path === place.path) ? project.value : null;
  await openDocument(await api.makeLibrary(sheetsOf(space), withoutEnding(own?.path ?? place.path)));
}

async function makeFootprints({ place }: Space) {
  await openDocument(await api.makeLibrary([place.path], withoutEnding(place.path)));
}

/** Colors nets on sheets with one of those that the menu has. */
const inNetColor = (at: number): Command => ({
  edits: "schematic",
  run: (space) => colorNets(space, NET_COLORS[at][1]),
});

export const commands: Record<string, Command> = {
  ...panels,
  "file.open": { always: true, run: () => openFiles(DESIGNS, t("Altium designs")) },
  "file.newSheet": { always: true, run: () => newDocument("schematic") },
  "file.newBoard": { always: true, run: () => newDocument("board") },
  "file.newDrawing": { always: true, run: () => void (dialog.value = <NewDrawingDialog />) },
  "file.newSymbols": { always: true, run: () => newDocument("symbolLibrary") },
  "file.newFootprints": { always: true, run: () => newDocument("footprintLibrary") },
  "file.newProject": { always: true, run: newProject },
  "file.import": { always: true, run: importDesign },
  "project.addSheet": { always: true, run: () => addNew("Sheet1", "SchDoc") },
  "project.addBoard": { always: true, run: () => addNew("PCB1", "PcbDoc") },
  "project.addDrawing": { always: true, run: () => void (dialog.value = <NewDrawingDialog joins />) },
  "draft.import": { edits: "drawing", run: importChanges },
  "draft.addSheet": { edits: "drawing", run: (space) => change(space, () => ({ type: "addSheet" })) },
  "draft.removeSheet": { edits: "drawing", run: (space) => change(space, () => ({ type: "removeSheet" })) },
  "draft.assemblyView": { edits: "drawing", run: tools.placeSimple("assemblyView") },
  "draft.fabricationView": { edits: "drawing", run: tools.placeSimple("fabricationView") },
  "draft.drillView": { edits: "drawing", run: tools.placeSimple("drillView") },
  "draft.drillTable": { edits: "drawing", run: tools.placeSimple("drillTable") },
  "draft.layerStackLegend": { edits: "drawing", run: tools.placeSimple("layerStackLegend") },
  "draft.billOfMaterials": { edits: "drawing", run: tools.placeSimple("billOfMaterials") },
  "draft.linearDimension": { edits: "drawing", run: shape("linearDimension") },
  "draft.radialDimension": { edits: "drawing", run: shape("radialDimension") },
  "draft.diametralDimension": { edits: "drawing", run: shape("diametralDimension") },
  "draft.angularDimension": { edits: "drawing", run: shape("angularDimension") },
  "draft.ordinateDimension": { edits: "drawing", run: (space) => tools.placePath(space, "ordinateDimension") },
  "draft.centerMark": { edits: "drawing", run: tools.placeSimple("centerMark") },
  "draft.surfaceFinish": { edits: "drawing", run: tools.placeSimple("surfaceFinish") },
  "draft.detailView": { edits: "drawing", run: shape("detailView") },
  "draft.componentView": { edits: "drawing", run: shape("componentView") },
  "draft.realisticView": { edits: "drawing", run: tools.placeSimple("realisticView") },
  "draft.isometricView": { edits: "drawing", run: tools.placeSimple("isometricView") },
  "draft.regionView": { edits: "drawing", run: tools.placeSimple("regionView") },
  "draft.viaTypeView": { edits: "drawing", run: tools.placeSimple("viaTypeView") },
  "draft.transmissionLineTable": { edits: "drawing", run: tools.placeSimple("transmissionLineTable") },
  "draft.table": { edits: "drawing", run: shape("table") },
  "draft.callout": { edits: "drawing", run: shape("callout") },
  "draft.note": { edits: "drawing", run: shape("note") },
  "project.addSymbols": { always: true, run: () => addNew("Schlib1", "SchLib") },
  "project.addFootprints": { always: true, run: () => addNew("PcbLib1", "PcbLib") },
  "project.addExisting": { always: true, run: addExisting },
  "project.remove": { always: true, run: removeFile },
  "file.openProject": { always: true, run: () => openFiles(["PrjPcb"], t("PCB projects")) },
  "edit.similar": { run: findSimilar },
  "edit.smartPaste": {
    edits: "schematic",
    run: async (space) => {
      dialog.value = <SmartPasteDialog space={space} copied={await api.copied()} />;
    },
  },
  "help.shortcuts": {
    always: true,
    run: () => {
      dialog.value = <ShortcutsDialog />;
    },
  },
  "help.about": {
    always: true,
    run: () => {
      dialog.value = <AboutDialog />;
    },
  },
  "reports.order": {
    edits: "board",
    run: async (space) => {
      dialog.value = <OrderDialog space={space} list={await api.beforeOrder(space.place)} wasAsked />;
    },
  },
  "reports.board": {
    editor: "pcb",
    run: async (space) => {
      dialog.value = <BoardInformationDialog facts={await api.boardInformation(space.place)} />;
    },
  },
  "reports.measureSelected": { editor: "pcb", run: measureSelected },
  "reports.measureObjects": { editor: "pcb", run: measureObjects },
  "reports.components": { edits: "library", run: checkComponents },
  "edit.setOrigin": { edits: "board", run: setOrigin },
  "edit.resetOrigin": { edits: "board", run: (space) => change(space, () => ({ type: "origin", at: null })) },
  "route.unrouteAll": { edits: "board", run: unrouteAll },
  "route.unrouteNet": { edits: "board", run: unrouteNet },
  "route.unrouteConnection": { edits: "board", run: unrouteConnection },
  "route.unrouteComponent": { edits: "board", run: unrouteComponent },
  "place.graphic": { edits: ["schematic", "drawing"], run: placePicture },
  "place.note": { edits: "schematic", run: shape("note") },
  "reports.bill": { always: true, run: showBill },
  "tools.parameterManager": { edits: "schematic", run: (space) => manageParts(space, false) },
  "tools.footprintManager": { edits: "schematic", run: (space) => manageParts(space, true) },
  "design.sheetFromSymbol": { edits: "schematic", run: sheetFromSymbol },
  "design.symbolFromSheet": { edits: "schematic", run: symbolFromSheet },
  "design.makeSymbols": { edits: "schematic", run: makeSymbols },
  "design.makeFootprints": { edits: "board", run: makeFootprints },
  "design.updateBoard": { always: true, run: compareBoard },
  "design.updateSchematics": { editor: "pcb", run: compareSchematic },
  "project.validate": { always: true, run: validate },
  "project.differences": { always: true, run: showDifferences },
  "project.variants": { always: true, run: manageVariants },
  "project.options": { always: true, run: projectOptions },
  "versions.refresh": { always: true, run: refreshVersions },
  "versions.commit": { always: true, run: () => showCommit() },
  "versions.fetch": { always: true, run: fetchRevisions },
  "versions.pull": { always: true, run: () => pullAndAsk() },
  "versions.push": { always: true, run: push },
  "versions.branch": { always: true, run: askForBranch },
  "versions.compare": { run: (space) => compareWithLast(space.place.path) },
  "versions.revert": { edits: true, run: (space) => askToRestore(space.place.path) },
  "versions.show": { always: true, run: () => showStorage() },
  "annotate.new": { always: true, run: () => annotate("new") },
  "annotate.all": { always: true, run: () => annotate("all") },
  "annotate.reset": { always: true, run: () => annotate("reset") },
  "file.smartPdf": {
    run: (space) => {
      dialog.value = <PdfDialog space={space} />;
    },
  },
  "file.print": {
    run: (space) => {
      dialog.value = <PdfDialog space={space} printing />;
    },
  },
  "file.close": { run: closeActive },
  "file.closeProject": { always: true, run: closeProject },
  "file.save": { edits: true, run: (space) => save(space.place.path) },
  "file.saveAs": { edits: true, run: (space) => save(space.place.path, true) },
  "file.saveAll": { always: true, run: saveAll },
  "window.next": { run: () => stepDocument(1) },
  "window.previous": { run: () => stepDocument(-1) },

  "view.fit": { run: (space) => space.fit() },
  "view.fitObjects": {
    run: async (space) => {
      const all: [number, number, number, number] = [-1e9, -1e9, 1e9, 1e9];
      const shown = space.layers.filter((l) => l.shown).map((l) => l.id);
      const objects = await api.selectArea(space.place, all, true, shown);
      const { bounds } = await api.describe(space.place, objects);
      if (bounds) space.fit(bounds);
    },
  },
  "view.area": { run: zoomArea },
  "view.aroundPoint": { run: zoomAroundPoint },
  "view.selected": {
    run: (space) => {
      const bounds = space.selection.value?.bounds;
      if (bounds) space.show(bounds);
    },
  },
  "view.zoomIn": { run: (space) => space.zoom(1.5) },
  "view.zoomOut": { run: (space) => space.zoom(1 / 1.5) },
  "view.zoomInFine": { run: (space) => space.zoom(1.1) },
  "view.zoomOutFine": { run: (space) => space.zoom(1 / 1.1) },
  "view.50": { run: (space) => space.zoomTo(0.5) },
  "view.100": { run: (space) => space.zoomTo(1) },
  "view.200": { run: (space) => space.zoomTo(2) },
  "view.400": { run: (space) => space.zoomTo(4) },
  "view.center": { run: (space) => space.center() },
  "view.refresh": { run: (space) => space.redraw() },
  "view.hiddenPins": {
    checked: () => shownOf()?.hiddenPins ?? false,
    run: (space) => show(space, { hiddenPins: !shownOf()?.hiddenPins }),
  },
  "view.snap": { checked: (space) => space?.snapOn.value ?? false, run: (space) => space.toggleSnap() },
  "view.objectSnap": { run: (space) => space.cycleObjectSnap() },
  "view.grid": { checked: (space) => space?.gridShown ?? false, run: (space) => space.toggleGrid() },
  "file.exportStep": {
    edits: "board",
    run: (space) => {
      dialog.value = <StepDialog space={space} />;
    },
  },
  "file.privacy": {
    run: async (space) => {
      const own = project.value;
      const isIn = own?.documents.some((d) => d.path === space.place.path);
      const paths = own && isIn ? [own.path, ...own.documents.filter((d) => d.exists).map((d) => d.path)] : [space.place.path];
      dialog.value = <PrivacyDialog files={await api.personalInformation(paths)} />;
    },
  },
  "view.netColors": {
    checked: (space) => space !== null && areColorsShown(space.editor),
    run: toggleNetColors,
  },
  "netColor.0": inNetColor(0),
  "netColor.1": inNetColor(1),
  "netColor.2": inNetColor(2),
  "netColor.3": inNetColor(3),
  "netColor.4": inNetColor(4),
  "netColor.5": inNetColor(5),
  "netColor.6": inNetColor(6),
  "netColor.custom": {
    edits: "schematic",
    run: async (space) => {
      const color = await askForColor(NET_COLORS[0][1]);
      if (color) await colorNets(space, color);
    },
  },
  "netColor.clear": { edits: "schematic", run: (space) => colorNets(space, null) },
  "netColor.clearAll": { edits: "schematic", run: clearNetColors },
  "view.units": { run: (space) => space.toggleUnits() },
  "view.flip": {
    editor: "pcb",
    checked: (space) => space?.mirrored ?? false,
    run: (space) => space.flip(),
  },

  "view.planning": {
    edits: "board",
    checked: (space) => space?.planning ?? false,
    run: (space) => space.planBoard(),
  },
  // Altium's documentation: a higher mask level dims less.
  "view.dimMore": { editor: "pcb", run: (space) => dim(space, 1) },
  "view.dimLess": { editor: "pcb", run: (space) => dim(space, -1) },
  "view.2d": {
    editor: "pcb",
    checked: (space) => !space?.camera && !space?.planning,
    run: (space) => {
      space.leavePlanning();
      space.show2d();
    },
  },
  "view.3d": {
    editor: "pcb",
    checked: (space) => !!space?.camera,
    run: (space) => space.show3d(),
  },
  "view.2dHere": {
    editor: "pcb",
    run: (space) => {
      space.leavePlanning();
      space.show2d(true);
    },
  },
  "view.3dHere": { editor: "pcb", run: (space) => space.show3d(true) },
  "view.perspective": {
    in3d: true,
    checked: () => settings.value.perspective,
    run: (space) => {
      setPreferences({ perspective: !settings.value.perspective });
      space.redraw();
    },
  },
  "view.bodies": {
    in3d: true,
    checked: (space) => space?.bodiesShown ?? false,
    run: (space) => space.toggleBodies(),
  },
  "view.zeroRotation": { in3d: true, run: (space) => space.look(0) },
  "view.90Rotation": { in3d: true, run: (space) => space.look(90) },
  "view.orthogonal": { in3d: true, run: (space) => space.look(45, 55) },
  "view.rotateLeft": { in3d: true, run: (space) => space.rotate(0, -30) },
  "view.rotateRight": { in3d: true, run: (space) => space.rotate(0, 30) },
  "view.rotateUp": { in3d: true, run: (space) => space.rotate(-30, 0) },
  "view.rotateDown": { in3d: true, run: (space) => space.rotate(30, 0) },
  "view.panLeft": { in3d: true, run: (space) => space.slide(-500, 0) },
  "view.panRight": { in3d: true, run: (space) => space.slide(500, 0) },
  "view.panUp": { in3d: true, run: (space) => space.slide(0, 500) },
  "view.panDown": { in3d: true, run: (space) => space.slide(0, -500) },

  "connections.show": { editor: "pcb", run: (space) => space.showLayers([CONNECTIONS], true) },
  "connections.hide": { editor: "pcb", run: (space) => space.showLayers([CONNECTIONS], false) },
  "layer.next": { editor: "pcb", run: (space) => space.stepLayer(1, false) },
  "layer.previous": { editor: "pcb", run: (space) => space.stepLayer(-1, false) },
  "layer.nextSignal": { editor: "pcb", run: (space) => space.stepLayer(1, true) },
  "layer.previousSignal": { editor: "pcb", run: (space) => space.stepLayer(-1, true) },
  "layer.single": { editor: "pcb", run: (space) => space.nextSingleLayer() },

  "grid.1": { editor: "pcb", run: (space) => space.setSnap(1) },
  "grid.2_5": { editor: "pcb", run: (space) => space.setSnap(2.5) },
  "grid.5": { editor: "pcb", run: (space) => space.setSnap(5) },
  "grid.10": { editor: "pcb", run: (space) => space.setSnap(10) },
  "grid.25": { editor: "pcb", run: (space) => space.setSnap(25) },
  "grid.50": { editor: "pcb", run: (space) => space.setSnap(50) },
  "grid.25um": { editor: "pcb", run: (space) => space.setSnap(0.025 / 0.0254) },
  "grid.50um": { editor: "pcb", run: (space) => space.setSnap(0.05 / 0.0254) },
  "grid.100um": { editor: "pcb", run: (space) => space.setSnap(0.1 / 0.0254) },
  "grid.250um": { editor: "pcb", run: (space) => space.setSnap(0.25 / 0.0254) },
  "grid.500um": { editor: "pcb", run: (space) => space.setSnap(0.5 / 0.0254) },
  "grid.1mm": { editor: "pcb", run: (space) => space.setSnap(1 / 0.0254) },
  "grid.set": { run: chooseSnap },
  "grid.cartesian": {
    editor: "pcb",
    run: (space) => {
      dialog.value = <CartesianGridDialog space={space} />;
    },
  },
  "view.nextSnap": { editor: "sch", run: (space) => space.nextSnap() },

  "edit.undo": { edits: true, run: () => step(true) },
  "edit.redo": { edits: true, run: () => step(false) },
  "edit.cut": { edits: true, run: tools.cutSelection },
  "edit.copy": { edits: true, run: (space) => tools.copySelection(space) },
  "edit.paste": { edits: true, run: (space) => tools.paste(space) },
  "edit.clear": { edits: true, run: tools.deleteSelection },
  "edit.delete": { edits: true, run: tools.deleteEach },
  "edit.duplicate": { edits: true, run: tools.duplicate },
  "edit.stamp": { edits: true, run: tools.stamp },
  "edit.move": { edits: true, run: (space) => tools.moveOne(space) },
  "edit.moveComponent": { edits: "board", run: (space) => tools.moveOne(space, false, "Component") },
  "edit.breakTrack": { edits: "board", run: (space) => tools.moveTrack(space, true) },
  "edit.dragTrackEnd": { edits: "copper", run: (space) => tools.moveTrack(space, false) },
  "edit.moveSelection": { edits: true, run: (space) => tools.moveSelection(space) },
  "edit.drag": { edits: "design", run: (space) => tools.moveOne(space, true) },
  "edit.dragSelection": { edits: "schematic", run: (space) => tools.moveSelection(space, true) },
  "edit.bringToFront": { editor: "sch", edits: true, run: (space) => tools.restack(space, true) },
  "edit.sendToBack": { editor: "sch", edits: true, run: (space) => tools.restack(space, false) },
  "edit.bringToFrontOf": {
    editor: "sch",
    edits: true,
    run: (space) => tools.restack(space, true, true),
  },
  "edit.sendToBackOf": {
    editor: "sch",
    edits: true,
    run: (space) => tools.restack(space, false, true),
  },
  "edit.moveBy": { edits: true, run: moveBy },
  "edit.rotateBy": { editor: "pcb", edits: true, run: rotateBy },
  "edit.flipSelection": {
    edits: "board",
    run: (space) => tools.transformSelection(space, (around) => ({ type: "flipX", around }), true),
  },
  "edit.pasteArray": {
    edits: "copper",
    run: (space) => {
      const how = { layer: null, keepNets: true, sameDesignators: false, joinClasses: false };
      dialog.value = <PasteArrayDialog space={space} how={how} />;
    },
  },
  "edit.breakWire": { edits: "schematic", run: tools.breakWire },
  "edit.sliceTracks": { edits: "board", run: tools.sliceTracks },
  "edit.pasteSpecial": {
    edits: "board",
    run: (space) => {
      dialog.value = <PasteSpecialDialog space={space} />;
    },
  },
  "edit.rotate": { edits: true, run: (space) => rotate(space, 1) },
  "edit.rotateBack": { edits: true, run: (space) => rotate(space, -1) },
  "edit.left": { edits: true, run: (space) => tools.nudge(space, -1, 0) },
  "edit.right": { edits: true, run: (space) => tools.nudge(space, 1, 0) },
  "edit.up": { edits: true, run: (space) => tools.nudge(space, 0, 1) },
  "edit.down": { edits: true, run: (space) => tools.nudge(space, 0, -1) },
  "edit.farLeft": { edits: true, run: (space) => tools.nudge(space, -10, 0) },
  "edit.farRight": { edits: true, run: (space) => tools.nudge(space, 10, 0) },
  "edit.farUp": { edits: true, run: (space) => tools.nudge(space, 0, 10) },
  "edit.farDown": { edits: true, run: (space) => tools.nudge(space, 0, -10) },

  "align.dialog": {
    edits: true,
    run: (space) => {
      if (space.selectedObjects.length > 0) dialog.value = <AlignDialog space={space} />;
    },
  },
  "align.left": align("low", null),
  "align.right": align("high", null),
  "align.horizontalCenters": align("center", null),
  "align.distributeHorizontally": align("distribute", null),
  "align.top": align(null, "high"),
  "align.bottom": align(null, "low"),
  "align.verticalCenters": align(null, "center"),
  "align.distributeVertically": align(null, "distribute"),
  "align.grid": {
    edits: true,
    run: (space) =>
      tools.arrange(space, { horizontal: null, vertical: null, grid: space.snapPitch.value }),
  },

  "place.pin": { edits: "symbolLibrary", run: tools.placePin },
  "place.text": { edits: "shapes", run: tools.placeText },
  "place.line": { edits: "shapes", run: (space) => tools.placePath(space, "line") },
  "place.polygon": { edits: "shapes", run: (space) => tools.placePath(space, "polygon") },
  "place.bezier": { edits: "shapes", run: (space) => tools.placePath(space, "bezier") },
  "place.rectangle": { edits: "shapes", run: shape("rectangle") },
  "place.roundRectangle": { edits: "shapes", run: shape("roundRectangle") },
  "place.textFrame": { edits: "shapes", run: shape("textFrame") },
  "place.dimension": { edits: "board", run: tools.placeDimension },
  "place.arcEdge": { edits: "copper", run: tools.placeArcByEdge },
  "place.arc": { edits: true, run: shape("arc") },
  "place.fullCircle": { edits: true, run: shape("fullCircle") },
  "place.ellipse": { edits: "shapes", run: shape("ellipse") },
  "place.pie": { edits: "shapes", run: shape("pie") },

  "place.wire": { edits: "schematic", run: (space) => tools.placePath(space, "wire") },
  "place.bus": { edits: "schematic", run: (space) => tools.placePath(space, "bus") },
  "place.busEntry": { edits: "schematic", run: tools.placeSimple("busEntry") },
  "place.junction": { edits: "schematic", run: tools.placeSimple("junction") },
  "place.netLabel": { edits: "schematic", run: tools.placeNetLabel },
  "place.powerPort": { edits: "schematic", run: tools.placeSimple("powerPort") },
  "place.noErc": { edits: "schematic", run: tools.placeSimple("noErc") },
  "place.port": { edits: "schematic", run: shape("port") },
  "place.sheetSymbol": { edits: "schematic", run: shape("sheetSymbol") },
  "place.sheetEntry": { edits: "schematic", run: tools.placeEntry("sheetEntry") },
  "place.offSheetConnector": { edits: "schematic", run: tools.placeSimple("offSheetConnector") },
  "place.parameterSet": { edits: "schematic", run: tools.placeSimple("parameterSet") },
  "place.differentialPair": { edits: "schematic", run: tools.placeSimple("differentialPair") },
  "place.blanket": { edits: "schematic", run: (space) => tools.placePath(space, "blanket") },
  "place.harnessConnector": { edits: "schematic", run: shape("harnessConnector") },
  "place.harnessEntry": { edits: "schematic", run: tools.placeEntry("harnessEntry") },
  "place.signalHarness": {
    edits: "schematic",
    run: (space) => tools.placePath(space, "signalHarness"),
  },
  "place.part": {
    edits: "schematic",
    run: (space) => {
      dialog.value = <PartDialog space={space} />;
    },
  },
  "place.component": {
    edits: "board",
    run: (space) => {
      dialog.value = <PartDialog space={space} />;
    },
  },
  "place.pad": { edits: "copper", run: tools.placePad },
  "place.via": { edits: "copper", run: tools.placeVia },
  "place.string": { edits: "copper", run: tools.placeString },
  "place.lines": { edits: "copper", run: (space) => tools.placeTracks(space) },
  "place.track": {
    edits: "copper",
    run: (space) => (space.kind === "board" ? tools.routeTracks(space) : tools.placeTracks(space)),
  },
  "route.interactive": { edits: "board", run: tools.routeTracks },
  "route.pairs": { edits: "board", run: tools.routePairs },
  "route.tune": { edits: "board", run: tools.tuneLength },
  "place.fill": { edits: "copper", run: shape("fill") },
  "place.body": {
    edits: "copper",
    run: (space) => {
      dialog.value = <BodyDialog space={space} />;
    },
  },
  "place.region": {
    edits: "copper",
    run: (space) => tools.placePath(space, "region"),
  },
  "place.keepoutTrack": { edits: "copper", run: (space) => tools.placeTracks(space, true) },
  "place.keepoutFill": { edits: "copper", run: (space) => tools.placeShape(space, "fill", true) },
  "place.keepoutRegion": {
    edits: "copper",
    run: (space) => tools.placePath(space, "region", true),
  },
  "place.polygonPour": { edits: "board", run: (space) => tools.placePath(space, "polygonPour") },
  "place.polygonCutout": {
    edits: "copper",
    run: (space) => tools.placePath(space, "polygonCutout"),
  },
  "polygons.repour": {
    edits: "board",
    run: (space) => change(space, () => ({ type: "repour", objects: [...space.selectedObjects] })),
  },
  "polygons.repourAll": {
    edits: "board",
    run: repourAll,
  },
  "polygons.repourViolating": { edits: "board", run: repourViolating },
  "polygons.repourModified": { edits: "board", run: repourModified },
  "polygons.shelve": { edits: "board", run: (space) => shelve(space, true, true) },
  "polygons.shelveAll": { edits: "board", run: (space) => shelve(space, true) },
  "polygons.restoreAll": { edits: "board", run: (space) => shelve(space, false) },
  "polygons.manager": {
    edits: "board",
    run: async (space) => {
      const polygons = await api.polygons(space.place);
      if (polygons.length === 0) await tell(t("Polygon Pour Manager"), t("This board has no polygons."));
      else dialog.value = <PolygonDialog space={space} polygons={polygons} />;
    },
  },
  "edit.referencePin": {
    edits: "footprintLibrary",
    run: (space) => tools.setReference(space, "pin1"),
  },
  "edit.referenceCenter": {
    edits: "footprintLibrary",
    run: (space) => tools.setReference(space, "center"),
  },
  "edit.referenceLocation": {
    edits: "footprintLibrary",
    run: (space) => tools.setReference(space, "location"),
  },

  "tools.footprintWizard": {
    edits: "footprintLibrary",
    run: (space) => {
      dialog.value = <FootprintWizard space={space} />;
    },
  },
  "tools.pins": {
    edits: "symbolLibrary",
    run: async (space) => {
      const [pins, parts] = await api.pins(space.place);
      dialog.value = <PinsDialog space={space} pins={pins} parts={parts} />;
    },
  },
  "tools.symbolWizard": {
    edits: "symbolLibrary",
    run: (space) => {
      dialog.value = <SymbolWizard space={space} />;
    },
  },
  "tools.newComponent": { edits: "library", run: newComponent },
  "tools.removeComponent": {
    edits: "library",
    run: (space) => change(space, () => ({ type: "removeComponent" })),
  },
  "tools.rename": { edits: "library", run: renameComponent },
  "tools.copyComponent": { edits: "library", run: (space) => api.copy(space.place, []) },
  "tools.pasteComponent": {
    edits: "library",
    run: (space) => change(space, () => ({ type: "pasteComponent" })),
  },
  "tools.duplicateComponent": { edits: "library", run: duplicateComponent },
  "tools.newPart": {
    edits: "symbolLibrary",
    run: (space) => change(space, () => ({ type: "addPart" })),
  },
  "tools.removePart": {
    edits: "symbolLibrary",
    run: (space) => change(space, () => ({ type: "removePart" })),
  },
  "tools.nextPart": { edits: "symbolLibrary", run: () => stepPart(1) },
  "tools.previousPart": { edits: "symbolLibrary", run: () => stepPart(-1) },
  "tools.addParameter": { edits: "shapes", run: addParameter },
  "tools.addFootprint": { edits: "symbolLibrary", run: addFootprint },

  "select.all": { run: (space) => space.selectAll() },
  "select.none": { run: (space) => space.select([]) },
  "select.inside": { run: selectInside },
  "select.touching": { run: selectTouching },
  "select.lasso": { run: (space) => selectByLine(space, chooseLasso) },
  "select.line": { run: (space) => selectByLine(space, chooseLine) },
  "select.toggle": { run: toggleSelection },
  "select.board": { editor: "pcb", run: (space) => space.selectGroup({ type: "board" }) },
  "select.copper": { editor: "pcb", run: (space) => selectConnected(space, "copper") },
  "select.physical": { editor: "pcb", run: (space) => selectConnected(space, "physical") },
  "select.physicalOnLayer": {
    editor: "pcb",
    run: (space) => selectConnected(space, "physicalOnLayer"),
  },
  "select.component": { editor: "pcb", run: (space) => selectConnected(space, "component") },
  "select.componentNets": {
    editor: "pcb",
    run: (space) => selectConnected(space, "componentNets"),
  },
  "select.outside": { run: selectOutside },
  "select.free": { editor: "pcb", run: (space) => space.selectGroup({ type: "free" }) },
  "select.locked": { editor: "pcb", run: (space) => space.selectGroup({ type: "locked" }) },
  "select.net": { run: selectNet },
  "select.layer": { editor: "pcb", run: selectLayer },
  "select.more": { editor: "pcb", run: (space) => space.selectMore() },
  "select.next": { run: (space) => space.selectNext() },
  "deselect.inside": { run: (space) => deselectArea(space, false) },
  "deselect.outside": { run: (space) => deselectArea(space, true, true) },
  "deselect.lasso": { run: (space) => deselectByLine(space, chooseLasso) },
  "deselect.line": { run: (space) => deselectByLine(space, chooseLine) },
  "deselect.touching": { run: (space) => deselectArea(space, true) },
  "deselect.layer": { editor: "pcb", run: deselectLayer },
  "deselect.free": { editor: "pcb", run: deselectFree },
  "filter.clear": {
    run: async (space) => {
      if (space.dimensions.value.length) {
        if (!(await askYesNo(t("Measure Distance"), t("Clear all measurements?")))) return;
        space.clearMeasurements();
      }
      space.setHighlight(null);
      return space.select([]);
    },
  },

  "jump.origin": { run: (space) => jumpToOrigin(space, false) },
  "jump.absoluteOrigin": { run: (space) => jumpToOrigin(space, true) },
  "jump.location": {
    run: (space) => {
      dialog.value = <LocationDialog space={space} />;
    },
  },
  "jump.component": { run: jumpToComponent },
  "jump.pad": { editor: "pcb", run: (space) => jumpToNamed(space, t("Jump To Pad Number"), ["Pad"]) },
  "jump.string": {
    editor: "pcb",
    run: (space) => jumpToNamed(space, t("Jump To String"), ["Text", "Designator", "Comment"]),
  },
  "jump.marker": { editor: "pcb", run: jumpToMarker },
  "jump.net": {
    run: (space) => askForNet(space, (_, name) => space.highlightNet(name, true)),
  },

  "tools.documentOptions": {
    run: async (space) => {
      await space.select([]);
      showPanel("properties");
    },
  },

  "edit.findNext": { always: true, run: findNext },
  "edit.replace": {
    edits: "schematic",
    run: (space) => {
      dialog.value = <ReplaceDialog space={space} />;
    },
  },
  "edit.find": {
    always: true,
    run: () => {
      dialog.value = <FindDialog />;
    },
  },
  "board.redefineShape": { edits: "board", run: tools.redrawBoard },
  "board.editShape": {
    edits: "board",
    checked: (space) => !!space?.border,
    run: (space) => space.editBorder(),
  },
  "board.modifyShape": { edits: "board", run: tools.modifyBoard },
  "board.move": { edits: "board", run: tools.moveBoard },
  "board.moveShape": { edits: "board", run: tools.moveBorder },
  "board.cutout": { edits: "board", run: (space) => tools.placePath(space, "boardCutout") },
  "board.cutoutFromSelection": {
    edits: "board",
    run: (space) =>
      change(space, () => ({ type: "boardCutout", objects: [...space.selectedObjects] })),
  },
  "board.shapeFromBody": { edits: "board", run: tools.shapeFromBody },
  "board.trace": { edits: "board", run: (space) => void (dialog.value = <OutlineDialog space={space} />) },
  "board.shapeFromSelection": {
    edits: "board",
    run: (space) =>
      change(space, () => ({ type: "boardShape", objects: [...space.selectedObjects], points: [] })),
  },
  "output.gerbers": {
    edits: "board",
    run: async (space) => {
      const list = settings.value.checkBeforeOrder ? await api.beforeOrder(space.place) : null;
      if (list && needsLook(list)) dialog.value = <OrderDialog space={space} list={list} wasAsked={false} />;
      else await makeOutput(space, "gerbers");
    },
  },
  "output.drills": { edits: "board", run: (space) => makeOutput(space, "drills") },
  "output.positions": { edits: "board", run: (space) => makeOutput(space, "positions") },
  "output.soldering": { edits: "board", run: (space) => makeOutput(space, "soldering") },
  "design.layerStack": {
    edits: "board",
    run: async (space) => {
      const stack = await api.stack(space.place.path);
      dialog.value = <StackDialog space={space} stack={stack} />;
    },
  },
  "design.classes": {
    edits: "board",
    run: async (space) => {
      const [classes, all] = await Promise.all([
        api.classes(space.place.path),
        candidates(space),
      ]);
      dialog.value = <ClassesDialog space={space} classes={classes} all={all} />;
    },
  },
  "room.rectangle": { edits: "board", run: (space) => tools.placeRoom(space, "rectangle") },
  "room.polygon": { edits: "board", run: (space) => tools.placeRoom(space, "polygon") },
  "room.fromSelection": { edits: "board", run: tools.roomFromSelection },
  "design.rules": { edits: "board", run: editRules },
  "tools.ruleCheck": { edits: "board", run: chooseChecks },
  "tools.resetMarkers": { edits: "board", run: (space) => space.showViolations([]) },
  "tools.browseViolations": {
    editor: "pcb",
    run: (space) => {
      const found = violationsHere(space);
      if (found.length > 0) openAt(found, lastPlace());
    },
  },
  "place.boardArray": {
    edits: "board",
    run: (space) => {
      dialog.value = <ArrayDialog space={space} />;
    },
  },
  "tools.teardrops": {
    edits: "board",
    run: async (space) => {
      const sizes = await api.teardropOptions(space.place.path);
      dialog.value = <TeardropsDialog space={space} sizes={sizes} />;
    },
  },
  "tools.preferences": {
    always: true,
    run: () => {
      dialog.value = <PreferencesDialog />;
    },
  },
  "tools.crossProbe": { run: probe },
  "tools.crossSelect": {
    checked: () => settings.value.crossSelect,
    run: (space) => {
      setPreferences({ crossSelect: !settings.value.crossSelect });
      void space.select(space.selectedObjects);
    },
  },
  // Asks about changes, as closing the window does.
  "file.exit": { always: true, run: () => getCurrentWindow().close() },
  "recent.clear": { always: true, run: forgetAll },
  ...Object.fromEntries(
    Array.from({ length: 9 }, (_, i): [string, Command][] => [
      [`recent.document.${i}`, { always: true, run: () => openPath(recentDocuments()[i]) }],
      [`recent.project.${i}`, { always: true, run: () => openPath(recentProjects()[i]) }],
    ]).flat(),
  ),
  "reports.measure": { run: measure },
};

async function chooseChecks(space: Space) {
  const { path } = space.place;
  const [[, kinds], sets] = await Promise.all([api.rules(path), api.ruleSets(path)]);
  dialog.value = <RuleCheckDialog space={space} kinds={kinds} sets={sets} />;
}

/** Puts polygons away, or back: all of them, or only the selected ones. */
async function shelve(space: Space, shelved: boolean, selected = false) {
  const wanted = selected ? [...space.selectedObjects] : null;
  const polygons = (await api.polygons(space.place, wanted)).filter((p) => p.shelved !== shelved);
  if (polygons.length === 0) return;
  const changed = polygons.map((p) => ({ ...p, shelved }));
  await change(space, () => ({ type: "polygons", polygons: changed }), false);
}

async function repourAll(space: Space) {
  const polygons = await api.polygons(space.place);
  if (polygons.length === 0) {
    await tell(t("Repour All"), t("This board has no polygons."));
    return;
  }
  if (polygons.every((p) => p.shelved)) {
    const restore = await askYesNo(
      t("Repour All"),
      t("All polygons on this board are shelved. Restore and repour them?"),
    );
    if (!restore) return;
    const restored = polygons.map((p) => ({ ...p, shelved: false }));
    await change(space, () => ({ type: "polygons", polygons: restored }), false);
    return;
  }
  await change(space, () => ({ type: "repour", objects: null }), false);
}

async function repourViolating(space: Space) {
  const found = await api.checkRules(space.place.path, "any");
  const near = found.filter((v) => v.rule === "Clearance" || v.rule === "ShortCircuit");
  const objects = near.flatMap((v) => v.objects);
  if ((await api.polygons(space.place, objects)).length === 0) return;
  await change(space, () => ({ type: "repour", objects }), false);
}

async function repourModified(space: Space) {
  const polygons = (await api.polygons(space.place)).filter((p) => p.modified);
  if (polygons.length > 0) await change(space, () => ({ type: "polygons", polygons }), false);
}

async function editRules(space: Space) {
  const [rules, kinds] = await api.rules(space.place.path);
  dialog.value = <RulesDialog space={space} rules={rules} kinds={kinds} />;
}

const SHAPES_OF_DRAWINGS = new Set(["place.text", "place.line", "place.rectangle", "place.polygon"]);

export function isEnabled(name: string | undefined): boolean {
  const command = name ? commands[name] : undefined;
  if (!command) return false;
  const space = active.value;
  if (name === "file.closeProject") return project.value !== null;
  if (command.always) return true;
  if (!space || (command.editor && command.editor !== space.editor)) return false;
  if (command.in3d && !space.camera) return false;
  if (!command.edits) return true;
  const library = isLibrary(space.kind);
  const { edits } = command;
  // Drawings of a board only have some of the shapes.
  const shapes = space.editor === "sch" && (space.kind !== "drawing" || SHAPES_OF_DRAWINGS.has(name!));
  return (
    space.editable &&
    (edits === true ||
      edits === space.kind ||
      (edits === "library" && library) ||
      (Array.isArray(edits) && edits.includes(space.kind)) ||
      (edits === "design" && !library && space.kind !== "drawing") ||
      (edits === "shapes" && shapes) ||
      (edits === "copper" && space.editor === "pcb"))
  );
}

export function run(name: string) {
  if (!isEnabled(name)) return;
  const command = commands[name];
  // Starting a command ends the one that is waiting for a point, as in Altium. Looking around, or
  // choosing another grid, doesn't.
  const space = active.value;
  const isTool = !/^(view|layer|panel|grid|jump|connections)\./.test(name);
  if (isTool) space?.stopTool();
  // Commands marked `always` don't use the design space.
  const result = command.run(space as Space);
  if (!result) return;
  const work = attempt(Promise.resolve(result));
  if (isTool) space?.follow(work);
}
