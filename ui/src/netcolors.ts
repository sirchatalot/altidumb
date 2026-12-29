// Colors of nets. A board has its own. Those of sheets are in their project, by the names of the nets there.

import { api, type Colored, type Kind, type Place, type Rgb } from "./api";
import { settings } from "./settings";

/** The project that is open, whose sheets can have colors. */
export let project: string | null = null;
/** Colors that were chosen and aren't written yet. */
export const pending = new Map<string, Rgb | null>();

export function setColorProject(path: string | null) {
  project = path;
}

export async function coloredNets(place: Place, kind: Kind): Promise<Colored[]> {
  if (kind !== "schematic" && kind !== "board") return [];
  return api.coloredNets(place, project, [...pending]);
}

/** The setting for whether they are shown. */
export const colorSetting = (editor: "sch" | "pcb") =>
  editor === "sch" ? "sheetNetColors" : "boardNetColors";

export const areColorsShown = (editor: "sch" | "pcb") => settings.value[colorSetting(editor)];
