// PCB Selection Filter: controls which object categories can be clicked or box-selected.

import { t } from "./language";

export type SelectionCategory =
  | "components"
  | "tracks"
  | "arcs"
  | "pads"
  | "vias"
  | "polygons"
  | "regions"
  | "fills"
  | "texts"
  | "bodies"
  | "rooms"
  | "other";

export type SelectionFilter = Record<SelectionCategory, boolean>;

export const SELECTION_CATEGORIES: readonly [SelectionCategory, string][] = [
  ["components", t("Components")],
  ["tracks", t("Tracks")],
  ["arcs", t("Arcs")],
  ["pads", t("Pads")],
  ["vias", t("Vias")],
  ["polygons", t("Polygons")],
  ["regions", t("Regions")],
  ["fills", t("Fills")],
  ["texts", t("Texts")],
  ["bodies", t("3D Bodies")],
  ["rooms", t("Rooms")],
  ["other", t("Other")],
];

export function allSelectable(): SelectionFilter {
  return {
    components: true,
    tracks: true,
    arcs: true,
    pads: true,
    vias: true,
    polygons: true,
    regions: true,
    fills: true,
    texts: true,
    bodies: true,
    rooms: true,
    other: true,
  };
}

export function categoryOfKind(kind: string): SelectionCategory {
  switch (kind) {
    case "Component":
      return "components";
    case "Track":
      return "tracks";
    case "Arc":
      return "arcs";
    case "Pad":
      return "pads";
    case "Via":
      return "vias";
    case "Polygon":
    case "Polygon Pour":
    case "Polygon Cutout":
      return "polygons";
    case "Region":
    case "Board Cutout":
      return "regions";
    case "Fill":
      return "fills";
    case "Text":
    case "Designator":
    case "Comment":
    case "Dimension":
      return "texts";
    case "3D Body":
      return "bodies";
    case "Room":
      return "rooms";
    default:
      return "other";
  }
}

export function isKindSelectable(filter: SelectionFilter, kind: string): boolean {
  return filter[categoryOfKind(kind)];
}

export function isAllSelected(filter: SelectionFilter): boolean {
  return SELECTION_CATEGORIES.every(([key]) => filter[key]);
}

export function isAnySelected(filter: SelectionFilter): boolean {
  return SELECTION_CATEGORIES.some(([key]) => filter[key]);
}

export function toggleAll(filter: SelectionFilter): SelectionFilter {
  const next = !isAllSelected(filter);
  const out = allSelectable();
  for (const [key] of SELECTION_CATEGORIES) out[key] = next;
  return out;
}

export function toggleCategory(filter: SelectionFilter, key: SelectionCategory): SelectionFilter {
  return { ...filter, [key]: !filter[key] };
}
