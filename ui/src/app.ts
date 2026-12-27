// What is open, and what can be done with it as a whole.

import type { DockviewApi } from "dockview-react";
import type { ReactNode } from "react";
import { api, type DocumentInfo, type Kind, type Place, type Project } from "./api";
import { Signal } from "./signal";
import { Space } from "./space";

export interface Message {
  kind: "Error" | "Warning" | "Info";
  text: string;
  source: string;
  /** What double-clicking the message shows. */
  place?: Place;
  object?: number;
}

export interface OpenDocument {
  path: string;
  name: string;
  info: DocumentInfo;
  /** The page on show, for libraries. */
  page: Signal<number>;
}

export const project = new Signal<Project | null>(null);
/** File names of the sheets inside each sheet of the project, by path. */
export const hierarchy = new Signal<Map<string, string[]>>(new Map());
export const documents = new Signal<OpenDocument[]>([]);
/** The design space the user is working in. */
export const active = new Signal<Space | null>(null);
export const messages = new Signal<Message[]>([]);
/** A dialog on top of everything. */
export const dialog = new Signal<ReactNode>(null);

const spaces = new Map<string, Promise<Space>>();
let layout: DockviewApi | null = null;

export function setLayout(api: DockviewApi) {
  layout = api;
}

export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

export function kindOf(path: string): Kind | null {
  const kinds: Record<string, Kind> = {
    schdoc: "schematic",
    schlib: "symbolLibrary",
    pcbdoc: "board",
    pcblib: "footprintLibrary",
    intlib: "integratedLibrary",
  };
  return kinds[path.split(".").pop()?.toLowerCase() ?? ""] ?? null;
}

export function report(...added: Message[]) {
  messages.value = [...messages.value, ...added];
}

/** Runs something the user asked for, and shows a message if it fails. */
export function attempt(work: Promise<unknown>, source = "Altidumb") {
  work.catch((error) => {
    const text = typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
    report({ kind: "Error", text: text.replace(/^"|"$/g, ""), source });
    showPanel("messages");
  });
}

/** The design space for a page, which is kept until its document is closed. */
export function spaceFor(place: Place, kind: Kind): Promise<Space> {
  const key = `${place.path}\n${place.page}`;
  let space = spaces.get(key);
  if (!space) {
    space = Space.open(place, kind);
    spaces.set(key, space);
    space.catch(() => spaces.delete(key));
  }
  return space;
}

/** Opens a project or document, or brings it to the front. */
export async function openPath(path: string): Promise<void> {
  if (/\.prjpcb$/i.test(path)) await openProject(path);
  else await openDocument(path);
}

async function openProject(path: string) {
  const opened = await api.openProject(path);
  project.value = opened;
  hierarchy.value = new Map();
  showPanel("projects");
  const missing = opened.documents.filter((d) => !d.exists);
  report(
    ...missing.map((d): Message => {
      return { kind: "Warning", text: `${d.name} is missing`, source: fileName(path) };
    }),
  );
  const sheets = opened.documents.filter((d) => d.exists && d.kind === "schematic");
  const found = await api.hierarchy(sheets.map((d) => d.path));
  if (project.value === opened) {
    hierarchy.value = new Map(found.map((s) => [s.path, s.children]));
  }
}

async function openDocument(path: string): Promise<OpenDocument> {
  const existing = documents.value.find((d) => d.path === path);
  if (existing) {
    layout?.getPanel(path)?.api.setActive();
    return existing;
  }
  const info = await api.openDocument(path);
  const document = { path, name: fileName(path), info, page: new Signal(0) };
  documents.value = [...documents.value, document];
  report(
    ...info.warnings.map((text): Message => ({ kind: "Warning", text, source: document.name })),
  );
  layout?.addPanel({
    id: path,
    component: "document",
    title: document.name,
    params: { path },
    position: { referenceGroup: documentGroup() },
  });
  if (info.kind !== "schematic" && info.kind !== "board") showPanel("library");
  return document;
}

/** Documents open in the middle, next to each other. */
function documentGroup() {
  const open = layout?.panels.find((p) => p.view.contentComponent === "document");
  const group = open?.group.id ?? layout?.getGroup("documents")?.id;
  return group ?? layout!.addGroup({ id: "documents", direction: "right" }).id;
}

/** Called when the user closes a document's tab. */
export function closed(path: string) {
  documents.value = documents.value.filter((d) => d.path !== path);
  for (const key of [...spaces.keys()]) if (key.startsWith(`${path}\n`)) spaces.delete(key);
  if (active.value?.place.path === path) active.value = null;
  void api.closeDocument(path);
}

export function closeActive() {
  const path = active.value?.place.path;
  if (path) layout?.getPanel(path)?.api.close();
}

export function stepDocument(step: 1 | -1) {
  const open = documents.value;
  const at = open.findIndex((d) => d.path === active.value?.place.path);
  if (open.length > 0) {
    layout?.getPanel(open[(at + step + open.length) % open.length].path)?.api.setActive();
  }
}

/** Shows a page, and selects and zooms to some objects on it. */
export async function goTo(place: Place, objects: number[] = [], highlight?: string) {
  const document = await openDocument(place.path);
  document.page.value = place.page;
  const space = await spaceFor(place, document.info.kind);
  active.value = space;
  if (objects.length === 0) return;
  if (highlight) {
    space.setHighlight({ name: highlight, objects });
    const { bounds } = await api.describe(place, objects);
    if (bounds) space.show(bounds);
  } else {
    const description = await space.select(objects);
    if (description?.bounds) space.show(description.bounds);
  }
}

/** Every document of the project, and everything else that is open. */
export function searchablePaths(): string[] {
  const inProject = project.value?.documents.filter((d) => d.exists && d.kind) ?? [];
  const designs = inProject.filter((d) => d.kind === "schematic" || d.kind === "board");
  return [...new Set([...designs.map((d) => d.path), ...documents.value.map((d) => d.path)])];
}

/** Shows what a selected object is on the other side of the design. */
export async function crossProbe(space: Space, object: number) {
  const name = space.selection.value?.objects[0]?.name ?? "";
  const found = await api.crossProbe(space.place, object, searchablePaths());
  if (!found) {
    report({ kind: "Info", text: `Nothing matches ${name || "that"}`, source: "Cross Probe" });
    showPanel("messages");
    return;
  }
  const many = found.objects.length > 1;
  await goTo(found.place, found.objects, many ? name || "net" : undefined);
}

export const PANELS = {
  projects: { title: "Projects", side: "left" },
  navigator: { title: "Navigator", side: "left" },
  pcb: { title: "PCB", side: "left" },
  library: { title: "Library", side: "left" },
  properties: { title: "Properties", side: "right" },
  layers: { title: "View Configuration", side: "right" },
  messages: { title: "Messages", side: "below" },
} as const;

export type PanelId = keyof typeof PANELS;

/** Opens a panel or brings it to the front. */
export function showPanel(id: PanelId) {
  if (!layout) return;
  const open = layout.getPanel(id);
  if (open) {
    open.api.setActive();
    return;
  }
  const { title, side } = PANELS[id];
  // Next to another panel of the same side, or at that edge of the window.
  const near = (Object.keys(PANELS) as PanelId[]).filter((p) => PANELS[p].side === side);
  const group = near.map((p) => layout!.getPanel(p)?.group).find((g) => g);
  layout.addPanel({
    id,
    component: id,
    title,
    ...(group
      ? { position: { referenceGroup: group.id } }
      : { position: { direction: side }, initialWidth: 300, initialHeight: 180 }),
  });
}

export function panelIsOpen(id: PanelId): boolean {
  return layout?.getPanel(id) !== undefined;
}

export function togglePanel(id: PanelId) {
  const open = layout?.getPanel(id);
  if (open) open.api.close();
  else showPanel(id);
}
