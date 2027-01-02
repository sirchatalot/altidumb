// How differences between two revisions are shown.

import type { ChangeKind, RevisionDifference } from "./api";
import { t } from "./language.ts";

export const CHANGES: Record<ChangeKind, string> = {
  added: t("Added"),
  removed: t("Removed"),
  moved: t("Moved"),
  modified: t("Modified"),
};

/** Selecting tens of thousands of objects takes long, and their place can be seen from some of them. */
const MOST = 2000;

export const placesOf = ({ objects }: RevisionDifference) => objects.slice(0, MOST);

/** The path in the project that a file of the repository has, if it is there. `name` is from the top of the repository. */
export function pathOf(name: string, paths: readonly string[]): string | null {
  const end = `/${name}`.toLowerCase();
  const found = paths.filter((path) => `/${path.replaceAll("\\", "/")}`.toLowerCase().endsWith(end));
  return found.length === 1 ? found[0] : null;
}
