// Projects and documents that were open lately. The list stays on this computer.

import { Signal } from "./signal.ts";

const REMEMBERED = "recent";
const MOST = 30;
/** How many the menus show of each kind. */
const SHOWN = 9;

const storage = typeof localStorage === "undefined" ? null : localStorage;

function read(): string[] {
  try {
    const kept: unknown = JSON.parse(storage?.getItem(REMEMBERED) ?? "[]");
    return Array.isArray(kept) ? kept.filter((path) => typeof path === "string") : [];
  } catch {
    return [];
  }
}

export const recent = new Signal<string[]>(read());

function keep(paths: string[]) {
  recent.value = paths.slice(0, MOST);
  storage?.setItem(REMEMBERED, JSON.stringify(recent.value));
}

/** The list with a path at the front. What has never been saved has no folder, and isn't on it. */
export function withFront(paths: readonly string[], path: string): string[] {
  if (!/[\\/]/.test(path)) return [...paths];
  return [path, ...paths.filter((other) => other !== path)];
}

export const remember = (path: string) => keep(withFront(recent.value, path));

/** For files that aren't there any more. */
export const forget = (path: string) => keep(recent.value.filter((other) => other !== path));

export const forgetAll = () => keep([]);

const isProject = (path: string) => /\.prjpcb$/i.test(path);

export const recentProjects = () => recent.value.filter(isProject).slice(0, SHOWN);
export const recentDocuments = () => recent.value.filter((path) => !isProject(path)).slice(0, SHOWN);
