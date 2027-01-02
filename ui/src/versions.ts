// What Git knows about the files of the project, and what can be done with their repository. The dialogs are in
// `VersionDialogs.tsx`.

import { api, type Compared, type Earlier, type Pulled, type Side, type VersionState, type VersionStatus } from "./api";
import {
  askAboutChanges,
  documents,
  fileName,
  noticeOutside,
  openAnew,
  openDocument,
  project,
  report,
  reread,
  showPanel,
} from "./app";
import { t } from "./language";
import { set, settings } from "./settings";
import { Signal } from "./signal";

/** Nothing if the project is in no repository, or Git isn't installed. */
export const versions = new Signal<VersionStatus | null>(null);

/** The file whose revisions the Storage Manager shows, or nothing for all files of the project. */
export const inStorage = new Signal<string | null>(null);

/** Counts up when revisions may have changed. */
export const versionsRead = new Signal(0);

/** What Altium calls the states, with a mark for each. Its icons are its own. */
export const STATES: Record<VersionState, { name: string; mark: string }> = {
  noModification: { name: t("No modification"), mark: "\u2713" },
  scheduledForAddition: { name: t("Scheduled for Addition"), mark: "+" },
  modified: { name: t("Modified"), mark: "\u25cf" },
  scheduledForDeletion: { name: t("Scheduled for Deletion"), mark: "\u2212" },
  unversioned: { name: t("Not in version control"), mark: "?" },
  conflict: { name: t("Conflict"), mark: "!" },
  aheadOfServer: { name: t("Ahead of Server"), mark: "\u2191" },
  outOfDate: { name: t("Out of date"), mark: "\u2193" },
};

/** A document that was never saved has a name only, and so has an old revision. */
const isFile = (path: string) => /[\\/]/.test(path);

/** The project and its files, and what else is open. The first says which repository it is. */
function watched(): string[] {
  const own = project.value ? [project.value.path, ...project.value.documents.map((d) => d.path)] : [];
  return [...new Set([...own, ...documents.value.map((d) => d.path).filter(isFile)])];
}

let last = 0;

/** Asks Git again. An answer that comes after a later question doesn't count. */
export async function refreshVersions(): Promise<void> {
  const own = ++last;
  const paths = settings.value.vcsStatus ? watched() : [];
  const found = paths.length > 0 ? await api.versionStatus(paths) : null;
  if (own !== last) return;
  versions.value = found;
  versionsRead.value++;
}

let timer: ReturnType<typeof setTimeout> | undefined;

/** Soon, and once for what happens at the same time. Nobody asked for it, so nothing is said if it fails. */
function refreshSoon() {
  clearTimeout(timer);
  timer = setTimeout(() => void refreshVersions().catch(() => (versions.value = null)), 200);
}

/** Keeps the states up to date: after files were opened or saved, and when someone comes back from another program. */
export function watchVersions() {
  let before = "";
  const look = () => {
    // Most changes of a document don't reach its file.
    const unsaved = documents.value.filter((d) => d.info.state?.modified).map((d) => d.path);
    const now = [settings.value.vcsStatus, ...watched(), "", ...unsaved].join("\n");
    if (now !== before) refreshSoon();
    before = now;
  };
  for (const signal of [project, documents, settings]) signal.subscribe(look);
  window.addEventListener("focus", () => {
    refreshSoon();
    void noticeOutside().catch(() => {});
  });
  // What belongs to a comparison goes with its document.
  documents.subscribe(() => {
    const open = new Set(documents.value.map((d) => d.path));
    const kept = Object.entries(comparisons.value).filter(([path]) => open.has(path));
    if (kept.length < Object.keys(comparisons.value).length) comparisons.value = Object.fromEntries(kept);
  });
  look();
}

/** Opens the Storage Manager for a file, or for the whole project. */
export function showStorage(path: string | null = null) {
  inStorage.value = path;
  showPanel("storage");
}

/** Opens a file as it was at a revision. */
export async function openRevision(near: string, id: string, name: string) {
  await openDocument(await api.openRevision(near, id, name));
}

/** What differs in the documents that show two revisions, by the names of those documents. */
export const comparisons = new Signal<Record<string, Compared>>({});

/** Shows what changed in a file between two revisions, or up to how it is here, saved or not. */
export async function compareRevisions(path: string, before: Earlier, after: Earlier | null = null) {
  const found = await api.compareRevisions(path, before, after);
  await openAnew(found.path);
  comparisons.value = { ...comparisons.value, [found.path]: found };
  showPanel("differences");
}

/** The name of a file in its last revision, if it has one. */
async function lastOf(path: string): Promise<Earlier> {
  const [last] = await api.revisions(path, false);
  const file = last?.files[0];
  if (!file) throw new Error(t("{name} was never committed", { name: fileName(path) }));
  return { id: last.id, name: file.path };
}

export const compareWithLast = async (path: string) => compareRevisions(path, await lastOf(path));

/** Any file of the repository, which says which one it is. */
export function repositoryFile(): string {
  const [path] = watched();
  if (!path || !versions.value) {
    throw new Error(t("The open files are in no Git repository, or Git isn't installed on this computer."));
  }
  return path;
}

let askYesNo: (title: string, question: string, lines?: string[]) => Promise<boolean> = async () => false;
export function setAskAboutPrograms(ask: typeof askYesNo) {
  askYesNo = ask;
}

/**
 * Asks once for each program that a repository would start. They can come with a project that somebody sent. Returns what
 * is allowed, or nothing if the user doesn't want that.
 */
async function allowedFor(near: string): Promise<string[] | null> {
  const { root, list } = await api.repositoryPrograms(near);
  const key = (program: string) => `${root}\n${program}`;
  const known = new Set(settings.value.allowedPrograms);
  const unknown = list.filter((program) => !known.has(key(program)));
  if (unknown.length > 0) {
    const question = t("This repository has programs and settings of its own, which Git uses when something is changed. They can do anything on this computer. Only go on if you know who made them.");
    if (!(await askYesNo(t("Version Control"), question, unknown))) return null;
    set({ allowedPrograms: [...known, ...unknown.map(key)] });
  }
  return list;
}

/** Changes something in the repository, and shows what came of it. Returns nothing if the user doesn't want to. */
async function inRepository<T>(near: string, work: (allowed: string[]) => Promise<T>): Promise<T | null> {
  const allowed = await allowedFor(near);
  if (!allowed) return null;
  try {
    return await work(allowed);
  } finally {
    await noticeOutside();
    await refreshVersions();
  }
}

const say = (text: string) => {
  report({ kind: "Info", text, source: t("Version Control") });
};

/** Files that aren't saved would be committed as they were, and overwritten by what comes. */
const areSaved = () => askAboutChanges((path) => versions.value?.files[path] !== undefined);

/** Returns whether it was done. */
export async function commit(names: string[], message: string, author: [string, string] | null): Promise<boolean> {
  const near = repositoryFile();
  const done = await inRepository(near, async (allowed) => {
    await api.commitFiles(near, names, message, author, allowed);
    return true;
  });
  return done ?? false;
}

export async function push() {
  const near = repositoryFile();
  await inRepository(near, async (allowed) => {
    await api.pushRevisions(near, allowed);
    say(t("The server has all revisions of this branch."));
  });
}

export async function fetchRevisions() {
  const near = repositoryFile();
  await inRepository(near, (allowed) => api.fetchRevisions(near, allowed));
}

/** Gets what is new on the server. Returns what somebody has to choose first, if anything. */
export async function pull(choices: Record<string, Side> = {}): Promise<Extract<Pulled, { type: "choose" }> | null> {
  const near = repositoryFile();
  if (!(await areSaved())) return null;
  const done = await inRepository(near, (allowed) => api.pullRevisions(near, choices, allowed));
  if (done?.type === "choose") return done;
  if (done) say(done.type === "done" ? t("The files are up to date with the server.") : t("The server has nothing new."));
  return null;
}

export async function switchBranch(name: string, isNew = false) {
  const near = repositoryFile();
  if (!(await areSaved())) return;
  await inRepository(near, (allowed) => api.switchBranch(near, name, isNew, allowed));
}

export async function addTag(near: string, id: string, name: string, message: string) {
  await inRepository(near, (allowed) => api.tagRevision(near, id, name, message, allowed));
}

/** Puts a file back to what it was. The user has agreed to lose what isn't saved. */
export async function restore(path: string, before: Earlier) {
  await inRepository(path, async (allowed) => {
    await api.restoreRevision(path, before, allowed);
    if (documents.value.some((d) => d.path === path)) await reread(path);
  });
}

export const restoreLast = async (path: string) => restore(path, await lastOf(path));
