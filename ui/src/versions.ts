// What Git knows about the files of the project. It is only read: Altidumb changes nothing in a repository.

import { api, type VersionState, type VersionStatus } from "./api";
import { documents, openDocument, project, showPanel } from "./app";
import { t } from "./language";
import { settings } from "./settings";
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
  window.addEventListener("focus", refreshSoon);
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
