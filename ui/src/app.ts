// What is open, and what can be done with it as a whole.

import type { DockviewApi } from "dockview-react";
import { save as askWhere } from "@tauri-apps/plugin-dialog";
import type { ReactNode } from "react";
import { forget as forgetRecent, remember } from "./recent";
import { settings } from "./settings";
import {
  api,
  type BackChange,
  type Change,
  type Changed,
  type DocumentInfo,
  type DrawingStart,
  type Edit,
  type Kind,
  type OutputKind,
  type PartUpdate,
  type Shown,
  type Place,
  type Project,
  type Rect,
  type Violation,
} from "./api";
import { Signal } from "./signal";
import { Space } from "./space";
import { inUnits } from "./units";
import { setColorProject } from "./netcolors";
import { clearVariants, loadVariants, markLeftOut, variant, variantFor } from "./variants";
import { areaOf, forgetViolations, showFound, watch } from "./violations";
import { fileName } from "./paths";
import { t, told } from "./language.ts";

export interface Message {
  kind: "Fatal Error" | "Error" | "Warning" | "Info";
  text: string;
  source: string;
  /** The file it is about, by name. */
  document?: string;
  /** What double-clicking the message shows. */
  place?: Place;
  objects?: number[];
  /** What to show of the document, if that isn't all of the objects. */
  area?: Rect;
  /** Whether the document has changed since, so that the objects aren't known any more. */
  old?: boolean;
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
/** Shows on the sheet in front what the current variant leaves out. */
const showLeftOut = () => {
  if (active.value) void attempt(markLeftOut(active.value));
};
active.subscribe(showLeftOut);
// Its project may have been opened or changed since it was last in front.
active.subscribe(() => {
  if (active.value) void attempt(active.value.readColors());
});
variant.subscribe(showLeftOut);
/** Shows again what the document in front has from elsewhere in the project, if that is something else now. */
async function refreshFront() {
  const space = active.value;
  if (!space || isLibrary(space.kind) || !project.value) return;
  if (await api.refreshDocument(space.place.path)) await space.reload(space.selectedObjects);
}
// A sheet shows values that its sheet symbol gives it, which may have changed on the sheet above.
active.subscribe(() => void attempt(inTurn(refreshFront)));
// Texts can have the name of the variant.
variant.subscribe(() => {
  const name = variant.value;
  void attempt(inTurn(async () => {
    await api.setVariant(name);
    await refreshFront();
  }));
});
/** A dialog on top of everything. */
export const dialog = new Signal<ReactNode>(null);

const spaces = new Map<string, Promise<Space>>();
let layout: DockviewApi | null = null;

export function setLayout(api: DockviewApi) {
  layout = api;
}

export { fileName };

/** The path of a file in a folder, with the separator that the folder has. */
export const inFolder = (folder: string, name: string) =>
  `${folder}${folder.includes("\\") ? "\\" : "/"}${name}`;

/** Whether a document has components to choose from, and isn't part of a design itself. */
export const isLibrary = (kind: Kind) => kind !== "schematic" && kind !== "board" && kind !== "drawing";

export function kindOf(path: string): Kind | null {
  const kinds: Record<string, Kind> = {
    schdoc: "schematic",
    schlib: "symbolLibrary",
    pcbdoc: "board",
    pcblib: "footprintLibrary",
    intlib: "integratedLibrary",
    pcbdwf: "drawing",
  };
  return kinds[path.split(".").pop()?.toLowerCase() ?? ""] ?? null;
}

export function report(...added: Message[]) {
  messages.value = [...messages.value, ...added];
}

/** Makes files for manufacturers, and says where they are. */
export async function makeOutput(space: Space, kind: OutputKind) {
  const { path } = space.place;
  const own = project.value?.documents.some((d) => d.path === path) ? project.value.path : null;
  const { folder, files, warnings } = await api.makeOutput(path, own, variantFor(own), kind);
  const source = t("Fabrication Outputs");
  report(
    ...warnings.map((text): Message => ({ kind: "Warning", text, source })),
    ...files.map((name): Message => ({ kind: "Info", text: t("Generated {file}", { file: inFolder(folder, name) }), source })),
  );
  showPanel("messages");
}

/** What went wrong, as text. */
export function reason(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  return told(text.replace(/^"|"$/g, ""));
}

/** Runs something the user asked for, and shows a message if it fails. */
export async function attempt(work: Promise<unknown>, source = t("Altidumb")): Promise<void> {
  await work.catch((error) => {
    report({ kind: "Error", text: reason(error), source });
    showPanel("messages");
  });
}

/** The design spaces of all open documents. */
export const openSpaces = () => Promise.all(spaces.values());

/** The design space for a page, which is kept until its document is closed. */
export function spaceFor(place: Place, info: DocumentInfo): Promise<Space> {
  const key = `${place.path}\n${place.page}`;
  let space = spaces.get(key);
  if (!space) {
    space = Space.open(place, info.kind, info.state !== null);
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

/** Reads the project again after its options were changed, and updates open documents in it. */
export const reopenProject = async () => {
  if (!project.value) return;
  const opened = await api.openProject(project.value.path);
  project.value = opened;
  await loadVariants(opened.path);
  await reloadDocuments(opened);
};

/** Shows the open documents of a project again, because they show its parameters. */
async function reloadDocuments({ documents }: Project) {
  const own = new Set(documents.map((d) => d.path));
  for (const space of await openSpaces()) {
    if (own.has(space.place.path)) await space.reload(space.selectedObjects);
  }
}

async function openProject(path: string) {
  const opened = await openOrForget(path, api.openProject);
  remember(path);
  project.value = opened;
  setColorProject(path);
  void active.value?.readColors();
  await loadVariants(path);
  hierarchy.value = new Map();
  showPanel("projects");
  await reloadDocuments(opened);
  const missing = opened.documents.filter((d) => !d.exists);
  report(
    ...missing.map((d): Message => {
      return { kind: "Warning", text: t("{name} is missing", { name: d.name }), source: fileName(path) };
    }),
  );
  const sheets = opened.documents.filter((d) => d.exists && d.kind === "schematic");
  const found = await api.hierarchy(sheets.map((d) => d.path));
  if (project.value === opened) {
    hierarchy.value = new Map(found.map((s) => [s.path, s.children]));
  }
}

export async function openDocument(path: string): Promise<OpenDocument> {
  const existing = documents.value.find((d) => d.path === path);
  if (existing) {
    layout?.getPanel(path)?.api.setActive();
    return existing;
  }
  // Twice at once, as with a double click, is once.
  const started = opening.get(path) ?? showDocument(path).finally(() => opening.delete(path));
  opening.set(path, started);
  return started;
}

const opening = new Map<string, Promise<OpenDocument>>();

/** A file that can't be opened any more leaves the list of recent ones. */
async function openOrForget<T>(path: string, open: (path: string) => Promise<T>): Promise<T> {
  return open(path).catch((error) => {
    forgetRecent(path);
    throw error;
  });
}

async function showDocument(path: string): Promise<OpenDocument> {
  const info = await openOrForget(path, api.openDocument);
  remember(path);
  const document = { path, name: fileName(path), info, page: new Signal(0) };
  documents.value = [...documents.value, document];
  report(
    ...info.warnings.map((text): Message => ({ kind: "Warning", text, source: document.name })),
  );
  const fonts = info.missing_fonts;
  if (fonts.length > 0) {
    const text = t("These fonts are neither in the file nor on this computer: {what}. Other letters are used instead, also in files for manufacturing.", { what: fonts.join(", ") });
    report({ kind: "Warning", text, source: document.name });
    showPanel("messages");
  }
  layout?.addPanel({
    id: path,
    component: "document",
    title: titleOf(document),
    params: { path },
    position: { referenceGroup: documentGroup() },
  });
  if (isLibrary(info.kind)) showPanel("library");
  // The tab can't tell, if a panel came to the front before the page was read.
  if (info.pages.length > 0) {
    const space = await spaceFor({ path, page: 0 }, info);
    active.value = space;
    // Later checks only show what wasn't wrong before.
    void attempt(watch(space));
  }
  return document;
}

/** Documents open in the middle, next to each other. */
function documentGroup() {
  const open = documentPanels()[0]?.group ?? layout?.groups.find((g) => g.panels.length === 0);
  return (open ?? layout!.addGroup({ id: "documents", direction: "right" })).id;
}

const documentPanels = () =>
  layout?.panels.filter((p) => p.view.contentComponent === "document") ?? [];

/** Closes a document's tab. The middle stays empty after the last one, and the panels stay put. */
function closeTab(path: string) {
  const panel = layout?.getPanel(path);
  if (!panel) return;
  const isLast = documentPanels().length === 1;
  layout!.removePanel(panel, isLast ? { removeEmptyGroup: false } : undefined);
}

/** Drops the design spaces of a document, so that they are read again. */
function forget(path: string, except?: string) {
  for (const key of [...spaces.keys()]) {
    if (key.startsWith(`${path}\n`) && key !== except) spaces.delete(key);
  }
}

/** Called when a document's tab has closed. */
export function closed(path: string) {
  documents.value = documents.value.filter((d) => d.path !== path);
  forget(path);
  forgetViolations(path);
  if (active.value?.place.path === path) active.value = null;
  void api.closeDocument(path);
}

export function closeActive() {
  const path = active.value?.place.path;
  return path ? close(path) : undefined;
}

export function stepDocument(step: 1 | -1) {
  const open = documents.value;
  const at = open.findIndex((d) => d.path === active.value?.place.path);
  if (open.length > 0) {
    layout?.getPanel(open[(at + step + open.length) % open.length].path)?.api.setActive();
  }
}

// Changing documents.

let queue: Promise<unknown> = Promise.resolve();

/** Runs changes one after another, because each one can give objects new numbers. */
function inTurn<T>(work: () => Promise<T>): Promise<T> {
  const result = queue.then(work);
  queue = result.catch(() => {});
  return result;
}

/**
 * Makes a change to a page. `edit` is asked for it once earlier changes are done. What changed is
 * selected, unless `select` is false.
 */
export function change(
  space: Space,
  edit: () => Edit | null | Promise<Edit | null>,
  select = true,
): Promise<void> {
  return inTurn(async () => {
    // A click just before this may still be selecting something.
    await space.settled;
    const wanted = await edit();
    if (!wanted) return;
    const changed = await api.edit(space.place, wanted, settings.value.repour);
    await showChange(select ? changed : { ...changed, objects: [] });
  });
}

/** Makes changes on the sheets that they are about. Each sheet can undo its own. */
export async function updateSchematics(changes: BackChange[]) {
  const sheets = new Map<string, PartUpdate[]>();
  for (const [path, part] of changes.flatMap((c) => c.parts)) {
    sheets.set(path, [...(sheets.get(path) ?? []), part]);
  }
  const front = active.value;
  for (const [path, parts] of sheets) {
    // Opened, so that nothing changes out of sight.
    const { info } = await openDocument(path);
    const space = await spaceFor({ path, page: 0 }, info);
    await change(space, () => ({ type: "updateParts", parts }), false);
  }
  if (front) await goTo(front.place);
}

/** Makes changes to a board so that it matches the project's schematic. */
export function updateBoard(board: string, changes: Change[]): Promise<void> {
  return inTurn(async () => {
    if (project.value) await showChange(await api.updateBoard(project.value.path, board, changes));
  });
}

/** Shows the next part of a component with several, or the previous one. */
export function stepPart(step: 1 | -1) {
  const document = documents.value.find((d) => d.path === active.value?.place.path);
  if (!document) return;
  const { pages } = document.info;
  const page = document.page.value;
  const component = (index: number) => pages[index]?.name.replace(/ \(Part \d+\)$/, "");
  if (component(page + step) === component(page)) document.page.value = page + step;
}

/** Shows or hides the designator and comment of a library's symbols. */
export function show(space: Space, part: Partial<Shown>): Promise<void> {
  return inTurn(async () => {
    const document = documents.value.find((d) => d.path === space.place.path);
    const state = document?.info.state;
    if (state) await showChange(await api.show(space.place, { ...state.shown, ...part }));
  });
}

/** Takes back the last change of the active document, or makes it again. */
export function step(back: boolean): Promise<void> {
  return inTurn(async () => {
    const path = active.value?.place.path;
    const changed = path ? await api.step(path, back) : null;
    if (changed) await showChange(changed);
  });
}

/** A star marks changes that aren't saved. */
const titleOf = ({ name, info }: OpenDocument) => (info.state?.modified ? `${name} *` : name);

function update(info: DocumentInfo): OpenDocument | undefined {
  documents.value = documents.value.map((d) => (d.path === info.path ? { ...d, info } : d));
  const document = documents.value.find((d) => d.path === info.path);
  if (document) {
    layout?.getPanel(info.path)?.api.setTitle(titleOf(document));
  }
  return document;
}

async function showChange({ document: info, page, objects }: Changed) {
  const before = documents.value.find((d) => d.path === info.path);
  const names = (d?: DocumentInfo) => d?.pages.map((p) => p.name).join("\n");
  // Pages have other numbers now if components came or went.
  if (names(before?.info) !== names(info)) forget(info.path);
  const document = update(info);
  // Objects have other numbers now, so messages about them would lead to the wrong ones.
  messages.value = messages.value.map((message): Message => {
    const isAbout = message.objects && message.place?.path === info.path;
    return isAbout ? { ...message, objects: undefined, old: true } : message;
  });
  if (!document) return;
  const space = await spaceFor({ path: info.path, page }, info);
  // Other pages can look different too, but only this one is on screen.
  forget(info.path, `${info.path}\n${page}`);
  await space.reload(objects);
  void attempt(markLeftOut(space));
  document.page.value = page;
  if (active.value?.place.path === info.path) active.value = space;
  void attempt(watch(space));
}

/** Shows a document again after all of it changed, and not by an edit. */
function showAgain(info: DocumentInfo): Promise<void> {
  const page = documents.value.find((d) => d.path === info.path)?.page.value ?? 0;
  forget(info.path);
  // As with a document that is opened, later checks only show what wasn't wrong before.
  forgetViolations(info.path);
  return showChange({ document: info, page: Math.max(0, Math.min(page, info.pages.length - 1)), objects: [] });
}

/** Reads a document from its file again. Changes that aren't saved are lost. */
export const reread = (path: string) => inTurn(async () => showAgain(await api.reloadDocument(path)));

/** Opens a document that was made under a name that may be open already. */
export async function openAnew(path: string): Promise<void> {
  const isOpen = documents.value.some((d) => d.path === path);
  await openDocument(path);
  if (isOpen) await inTurn(async () => showAgain(await api.openDocument(path)));
}

/** Files that the user knows about: what they have here isn't what is on the disk. */
const warned = new Set<string>();
let noticing: Promise<void> | null = null;

/** Reads again what other programs changed. What has changes here stays, and the user hears of it once. */
export function noticeOutside(): Promise<void> {
  noticing ??= notice().finally(() => (noticing = null));
  return noticing;
}

async function notice() {
  const found = await api.changedOutside();
  const paths = new Set(found.map((f) => f.path));
  for (const path of warned) if (!paths.has(path)) warned.delete(path);
  for (const { path, is_gone: isGone } of found) {
    const document = documents.value.find((d) => d.path === path);
    const isProject = path === project.value?.path;
    if (!document && !isProject) {
      // It was only read for what others show of it.
      await api.closeDocument(path);
      continue;
    }
    const isChanged = document?.info.state?.modified ?? false;
    if (!isGone && !isChanged) {
      await attempt(isProject ? reopenProject() : reread(path), fileName(path));
      continue;
    }
    if (warned.has(path)) continue;
    warned.add(path);
    const text = isGone
      ? t("The file isn't there any more. Another program moved or deleted it.")
      : t("Another program changed the file, and it has changes here that aren't saved. Saving asks which one to keep.");
    report({ kind: "Warning", text, source: fileName(path) });
    showPanel("messages");
  }
}

/** Whether a file may be written: not without asking if somebody else changed it since it was read. */
async function mayReplace(path: string): Promise<boolean> {
  const found = (await api.changedOutside()).find((f) => f.path === path);
  if (!found || found.is_gone) return true;
  const question = t("Another program changed {name} since it was opened here. Save over it? The other version goes to the History folder.", { name: fileName(path) });
  return askYesNo(t("Save"), question);
}

/** Asks about changes that aren't saved, before something is done with the files. Returns false if the user cancels. */
export async function askAboutChanges(isWanted: (path: string) => boolean): Promise<boolean> {
  await queue;
  for (const { path, name, info } of documents.value) {
    if (!info.state?.modified || info.state.is_new || !isWanted(path)) continue;
    const answer = await askToSave(name);
    if (answer === null || (answer && !(await save(path)))) return false;
  }
  return true;
}

/** Saves a document, asking where if it has to. Returns its path, or null if it wasn't saved. */
export async function save(path: string, elsewhere = false): Promise<string | null> {
  const document = documents.value.find((d) => d.path === path);
  if (!document?.info.state) return null;
  if (!elsewhere && !document.info.state.is_new) {
    if (!(await mayReplace(path))) return null;
    update(await inTurn(() => api.save(path, null)));
    return path;
  }
  const extension = path.split(".").pop() ?? "";
  const to = await askWhere({
    defaultPath: path,
    filters: [{ name: t("Altium document"), extensions: [extension] }],
  });
  if (!to) return null;
  if (to !== path && documents.value.some((d) => d.path === to)) {
    throw new Error(t("{to} is already open. Close it first, or choose another name.", { to: fileName(to) }));
  }
  const info = await inTurn(() => api.save(path, to));
  if (info.path === path) {
    update(info);
    return path;
  }
  // Tabs are known by their paths, so the document gets a new one.
  const page = document.page.value;
  closeTab(path);
  (await openDocument(info.path)).page.value = page;
  return info.path;
}

/** Starts a new sheet or library. */
export async function newDocument(kind: Kind) {
  await openDocument(await api.newDocument(kind));
}

/** Starts a drawing of a board, or an empty one. Returns the name it has until it is saved. */
export async function newDrawing(start: DrawingStart, board: string | null) {
  const own = projectOf(board);
  const made = await api.newDrawing(start, board, own, variantFor(own));
  await openDocument(made);
  return made;
}

/** The open project, if a document is in it. */
export const projectOf = (path: string | null) =>
  project.value?.documents.some((d) => d.path === path) ? project.value.path : null;

/** The boards that a drawing can be of: those of the project, and those that are open. */
export function boards(): string[] {
  const own = project.value?.documents.filter((d) => d.kind === "board" && d.exists).map((d) => d.path) ?? [];
  const open = documents.value.filter((d) => d.info.kind === "board").map((d) => d.path);
  // The one that was looked at last comes first.
  const front = active.value?.kind === "board" ? [active.value.place.path] : [];
  return [...new Set([...front, ...own, ...open])];
}

export function importBoard({ place }: Space, board: string): Promise<void> {
  return inTurn(async () => {
    const own = projectOf(board);
    await showChange(await api.importBoard(place, board, own, variantFor(own)));
  });
}

export async function saveAll() {
  for (const { path, info } of documents.value) if (info.state?.modified) await save(path);
}

/** Closes a document's tab, after asking about changes. Returns false if the user cancels. */
export async function close(path: string): Promise<boolean> {
  // A change that is still being made counts.
  await queue;
  const document = documents.value.find((d) => d.path === path);
  if (document?.info.state?.modified) {
    layout?.getPanel(path)?.api.setActive();
    const answer = await askToSave(document.name);
    if (answer === null) return false;
    if (answer) {
      const saved = await save(path);
      if (!saved) return false;
      // Under another name it has another tab.
      path = saved;
    }
  }
  closeTab(path);
  return true;
}

/** Close only this project's tabs, using the same save questions as File, Close. */
export async function closeProject() {
  const opened = project.value;
  if (!opened) return;
  const own = new Set(opened.documents.map((d) => d.path));
  for (const { path } of documents.value) {
    if (opened !== project.value) return;
    if (own.has(path) && !(await close(path))) return;
  }
  if (opened !== project.value) return;
  await api.closeProject();
  project.value = null;
  hierarchy.value = new Map();
  clearVariants();
  setColorProject(null);
  await active.value?.readColors();
}

/** Asks about every changed document, before the window closes. */
export async function closeAll(): Promise<boolean> {
  await queue;
  for (const { path, info } of documents.value) {
    if (info.state?.modified && !(await close(path))) return false;
  }
  return true;
}

/** Asks whether to save. Set by the dialogs, which need this file themselves. */
let askToSave: (name: string) => Promise<boolean | null> = async () => null;
export function setAskToSave(ask: typeof askToSave) {
  askToSave = ask;
}

let askYesNo: (title: string, question: string) => Promise<boolean> = async () => false;
export function setAskYesNo(ask: typeof askYesNo) {
  askYesNo = ask;
}

/** Shows a page, and selects and zooms to some objects on it. */
export async function goTo(
  place: Place,
  objects: number[] = [],
  highlight?: string,
  area?: Rect,
) {
  const document = await openDocument(place.path);
  document.page.value = place.page;
  const space = await spaceFor(place, document.info);
  active.value = space;
  if (objects.length === 0) return;
  if (highlight) {
    space.setHighlight({ name: highlight, objects });
    const { bounds } = await api.describe(place, objects);
    if (bounds) space.show(bounds);
  } else {
    const description = await space.select(objects);
    const shown = area ?? description?.bounds;
    if (shown) space.show(shown);
  }
}

/** Every document of the project, and everything else that is open. */
export function searchablePaths(): string[] {
  const inProject = project.value?.documents.filter((d) => d.exists && d.kind) ?? [];
  const designs = inProject.filter((d) => d.kind === "schematic" || d.kind === "board");
  return [...new Set([...designs.map((d) => d.path), ...documents.value.map((d) => d.path)])];
}

/** The project, or the sheet in front if it belongs to none. */
export function compiledPath(): string {
  const sheet = active.value?.kind === "schematic" ? active.value.place.path : null;
  const open = project.value;
  if (open && (!sheet || open.documents.some((d) => d.path === sheet))) return open.path;
  if (sheet) return sheet;
  throw t("Open a project or a schematic sheet first");
}

/** Shows what a check found, instead of what it found the last time. */
function showViolations(found: Violation[], path: string, source: string, none: string) {
  const about = found.map((v): Message => {
    const place = v.path ? { path: v.path, page: 0 } : undefined;
    const document = fileName(v.path ?? path);
    const area = areaOf(v) ?? undefined;
    return { kind: v.level, text: v.text, source, document, place, objects: v.objects, area };
  });
  const isError = about.some((message) => /Error/.test(message.kind));
  const done: Message = { kind: "Info", text: none, source, document: fileName(path) };
  const others = messages.value.filter((m) => m.source !== source);
  messages.value = [...about, ...(isError ? [] : [done]), ...others];
  return isError;
}

/** Checks the project, and shows what its rules don't allow. */
export async function validate() {
  const path = compiledPath();
  const none = t("Compile successful, no errors found.");
  // As in Altium, warnings alone don't open the panel.
  if (showViolations(await api.validate(path), path, t("Compiler"), none)) showPanel("messages");
}

/** Reports, Component Rule Check: looks for what is missing or twice in the symbols of a library. */
export async function checkComponents({ place: { path } }: Space) {
  const source = t("Component Rule Check");
  const names = documents.value.find((d) => d.path === path)?.info.pages.map((p) => p.name) ?? [];
  const found = await api.componentProblems(path);
  const about = found.map(([page, text]): Message => {
    const place = { path, page };
    return { kind: "Warning", text: `${names[page]}: ${told(text)}`, source, document: fileName(path), place };
  });
  const none: Message = { kind: "Info", text: t("No problems were found."), source, document: fileName(path) };
  messages.value = [...(about.length > 0 ? about : [none]), ...messages.value.filter((m) => m.source !== source)];
  showPanel("messages");
}

/** Checks the board in front against its design rules. */
export async function checkRules(space: Space) {
  const { path } = space.place;
  const [rules] = await api.rules(path);
  const none = rules.some((rule) => rule.enabled)
    ? t("No rule violations were found.")
    : t("This board has no design rules, so nothing was checked.");
  const found = await api.checkRules(path, "batch");
  const units = space.units.value;
  const said = found.map((v) => ({ ...v, text: inUnits(v.text, units) }));
  showViolations(said, path, t("Design Rule Checker"), none);
  showFound(space, found);
  showPanel("messages");
}

/** More objects than this are an area, and not something to look for elsewhere. */
const MOST_TO_FIND = 500;

/** Cross Select Mode: what is selected in front is selected in the other open documents of the design, too. */
async function selectElsewhere(space: Space) {
  if (!settings.value.crossSelect || space !== active.value) return;
  const other = space.kind === "schematic" ? "board" : space.kind === "board" ? "schematic" : null;
  const objects = [...space.selectedObjects];
  if (!other || objects.length > MOST_TO_FIND) return;
  const inProject = new Set(searchablePaths());
  for (const there of await openSpaces()) {
    if (there.kind !== other || !inProject.has(there.place.path)) continue;
    const found = objects.length > 0 ? await api.counterparts(space.place, objects, there.place) : [];
    // Something else may have been selected meanwhile.
    if (space !== active.value || String(objects) !== String(space.selectedObjects)) return;
    if (found.length > 0 || there.selectedObjects.length > 0) await there.select(found);
  }
}
Space.selected = (space) => void attempt(selectElsewhere(space), t("Cross Select"));

/** Shows what a selected object is on the other side of the design. */
export async function crossProbe(space: Space, object: number) {
  const name = space.selection.value?.objects[0]?.name ?? "";
  const found = await api.crossProbe(space.place, object, searchablePaths());
  if (!found) {
    report({ kind: "Info", text: name ? t("Nothing matches {name}", { name }) : t("Nothing matches that"), source: t("Cross Probe") });
    showPanel("messages");
    return;
  }
  const many = found.objects.length > 1;
  await goTo(found.place, found.objects, many ? name || "net" : undefined);
}

export const PANELS = {
  projects: { title: t("Projects"), side: "left" },
  navigator: { title: t("Navigator"), side: "left" },
  pcb: { title: t("PCB"), side: "left" },
  library: { title: t("Library"), side: "left" },
  list: { title: t("List"), side: "below" },
  properties: { title: t("Properties"), side: "right" },
  layers: { title: t("View Configuration"), side: "right" },
  messages: { title: t("Messages"), side: "below" },
  storage: { title: t("Storage Manager"), side: "below" },
  differences: { title: t("Differences"), side: "below" },
} as const;

export type PanelId = keyof typeof PANELS;

/** At which side of the documents a group of panels is, or nothing if it has documents. */
export const sideOf = (group: { panels: { id: string }[] }) =>
  group.panels.map((panel) => PANELS[panel.id as PanelId]?.side).find((side) => side);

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
      : { position: { direction: side }, initialWidth: 300, initialHeight: 240 }),
  });
}

/** The library panel goes by the kind of library it shows, as Altium's two panels do. */
export function nameLibraryPanel(space: Space | null) {
  const title = { sch: t("SCH Library"), pcb: t("PCB Library") };
  layout?.getPanel("library")?.api.setTitle(space ? title[space.editor] : PANELS.library.title);
}

/** What Altium calls the List panel for each kind of document. */
export function nameListPanel(space: Space | null) {
  const names: Partial<Record<Kind, string>> = {
    schematic: t("SCH List"),
    symbolLibrary: t("SCHLIB List"),
    board: t("PCB List"),
    footprintLibrary: t("PCBLIB List"),
  };
  const title = (space && names[space.kind]) ?? PANELS.list.title;
  layout?.getPanel("list")?.api.setTitle(title);
}

export function panelIsOpen(id: PanelId): boolean {
  return layout?.getPanel(id) !== undefined;
}

export function togglePanel(id: PanelId) {
  const open = layout?.getPanel(id);
  if (open) open.api.close();
  else showPanel(id);
}
