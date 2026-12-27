// Everything the menus and shortcuts can do, by name.

import { open } from "@tauri-apps/plugin-dialog";
import { api, type Point } from "./api";
import {
  active,
  attempt,
  closeActive,
  crossProbe,
  dialog,
  goTo,
  openPath,
  PANELS,
  panelIsOpen,
  stepDocument,
  togglePanel,
  type PanelId,
} from "./app";
import { FindDialog, JumpDialog, LocationDialog, MeasureDialog } from "./dialogs";
import type { Space } from "./space";

export interface Command {
  /** Works only in this kind of editor. */
  editor?: "sch" | "pcb";
  /** Works without an open document. */
  always?: boolean;
  /** Whether a check mark shows next to it. */
  checked?: (space: Space | null) => boolean;
  run: (space: Space) => void | Promise<unknown>;
}

const DESIGNS = ["PrjPcb", "SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib"];

async function openFiles(extensions: string[], name: string) {
  const filters = [{ name, extensions }];
  const paths = await open({ multiple: true, filters });
  for (const path of paths ?? []) await openPath(path);
}

async function zoomArea(space: Space) {
  const a = await space.choose("Choose First Corner");
  if (!a) return;
  const b = await space.choose("Choose Second Corner", { corner: a });
  if (!b) return;
  space.fit([
    Math.min(a[0], b[0]),
    Math.min(a[1], b[1]),
    Math.max(a[0], b[0]),
    Math.max(a[1], b[1]),
  ]);
}

async function zoomAroundPoint(space: Space) {
  const middle = await space.choose("Choose Center Point");
  if (!middle) return;
  const mirrored = (p: Point): Point => [2 * middle[0] - p[0], 2 * middle[1] - p[1]];
  const b = await space.choose("Choose Corner", {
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

/** Keeps measuring until the user cancels, as Altium does. */
async function measure(space: Space) {
  for (;;) {
    const from = await space.choose("Select Measure Start Point");
    if (!from) return;
    const to = await space.choose("Select Measure End Point", { preview: (at) => [[from, at]] });
    if (!to) return;
    await new Promise<void>((done) => {
      const close = () => {
        dialog.value = null;
        done();
      };
      dialog.value = <MeasureDialog from={from} to={to} close={close} />;
    });
  }
}

async function probe(space: Space) {
  let object = space.selectedObjects[0];
  if (object === undefined) {
    const at = await space.choose("Choose Object to Cross Probe");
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
  dialog.value = <JumpDialog title="Net Name" items={items} choose={(n) => attempt(chosen(n))} />;
}

function jumpToComponent(space: Space) {
  const { components } = space.info;
  const choose = (name: string) => {
    const wanted = name.toLowerCase();
    const objects = components.filter((c) => c.name.toLowerCase() === wanted).map((c) => c.object);
    attempt(goTo(space.place, objects));
  };
  const items = components.map((c) => c.name);
  dialog.value = <JumpDialog title="Component Designator" items={items} choose={choose} />;
}

function jumpToOrigin(space: Space, absolute: boolean) {
  const { origin } = space.info;
  space.center(absolute ? [-origin[0], -origin[1]] : space.fromUser([0, 0]));
}

/** Whole layers can't be selected by area alone, so this looks only at the current one. */
async function selectLayer(space: Space) {
  const all: [number, number, number, number] = [-1e9, -1e9, 1e9, 1e9];
  await space.select(await api.selectArea(space.place, all, true, [space.currentLayer]));
}

const panels = Object.fromEntries(
  (Object.keys(PANELS) as PanelId[]).map((id): [string, Command] => [
    `panel.${id}`,
    { always: true, checked: () => panelIsOpen(id), run: () => togglePanel(id) },
  ]),
);

export const commands: Record<string, Command> = {
  ...panels,
  "file.open": { always: true, run: () => openFiles(DESIGNS, "Altium designs") },
  "file.openProject": { always: true, run: () => openFiles(["PrjPcb"], "PCB projects") },
  "file.close": { run: closeActive },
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
  "view.grid": { checked: (space) => space?.gridShown ?? false, run: (space) => space.toggleGrid() },
  "view.units": { run: (space) => space.toggleUnits() },
  "view.flip": {
    editor: "pcb",
    checked: (space) => space?.mirrored ?? false,
    run: (space) => space.flip(),
  },

  "layer.next": { editor: "pcb", run: (space) => space.stepLayer(1, false) },
  "layer.previous": { editor: "pcb", run: (space) => space.stepLayer(-1, false) },
  "layer.nextSignal": { editor: "pcb", run: (space) => space.stepLayer(1, true) },
  "layer.previousSignal": { editor: "pcb", run: (space) => space.stepLayer(-1, true) },
  "layer.single": { editor: "pcb", run: (space) => space.nextSingleLayer() },

  "select.all": { run: (space) => space.selectAll() },
  "select.none": { run: (space) => space.select([]) },
  "select.net": { run: selectNet },
  "select.layer": { editor: "pcb", run: selectLayer },
  "select.next": { run: (space) => space.selectNext() },
  "filter.clear": {
    run: (space) => {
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
  "jump.net": {
    run: (space) => askForNet(space, (_, name) => space.highlightNet(name, true)),
  },

  "edit.find": {
    always: true,
    run: () => {
      dialog.value = <FindDialog />;
    },
  },
  "tools.crossProbe": { run: probe },
  "reports.measure": { run: measure },
};

export function isEnabled(name: string | undefined): boolean {
  const command = name ? commands[name] : undefined;
  if (!command) return false;
  const space = active.value;
  if (command.always) return true;
  return space !== null && (!command.editor || command.editor === space.editor);
}

export function run(name: string) {
  if (!isEnabled(name)) return;
  const command = commands[name];
  // Starting a command ends the one that is waiting for a point, as in Altium.
  if (!name.startsWith("view.") && !name.startsWith("layer.")) active.value?.cancelPick();
  // Commands marked `always` don't use the design space.
  const result = command.run(active.value as Space);
  if (result) attempt(Promise.resolve(result));
}
