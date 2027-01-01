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
    case "Polygon Pour Cutout":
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

export function isKindSelectable(
  filter: SelectionFilter,
  kind: string,
  isPolygon = false,
): boolean {
  return filter[isPolygon ? "polygons" : categoryOfKind(kind)];
}

export function enabledCategories(filter: SelectionFilter): SelectionCategory[] {
  return SELECTION_CATEGORIES.filter(([key]) => filter[key]).map(([key]) => key);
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

// PCB Objects for Snapping: controls which object hotspots attract the pointer.

export type SnapTarget =
  | "pads"
  | "vias"
  | "tracks"
  | "arcs"
  | "regions"
  | "polygons"
  | "fills"
  | "components"
  | "texts";

export type SnapTargets = Record<SnapTarget, boolean>;

export const SNAP_TARGETS: readonly [SnapTarget, string][] = [
  ["pads", t("Pads")],
  ["vias", t("Vias")],
  ["tracks", t("Tracks")],
  ["arcs", t("Arcs")],
  ["regions", t("Regions")],
  ["polygons", t("Polygons")],
  ["fills", t("Fills")],
  ["components", t("Components")],
  ["texts", t("Texts")],
];

export function defaultSnapTargets(): SnapTargets {
  return {
    pads: true,
    vias: true,
    tracks: true,
    arcs: true,
    regions: true,
    polygons: true,
    fills: true,
    components: true,
    texts: true,
  };
}

export function enabledSnapTargets(targets: SnapTargets): SnapTarget[] {
  return SNAP_TARGETS.filter(([key]) => targets[key]).map(([key]) => key);
}

export function toggleSnapTarget(targets: SnapTargets, key: SnapTarget): SnapTargets {
  return { ...targets, [key]: !targets[key] };
}

// Schematic Selection Filter: controls which object categories can be clicked or box-selected.

export type SchSelectionCategory =
  | "components"
  | "wires"
  | "ports"
  | "netLabels"
  | "pins"
  | "texts"
  | "sheetSymbols"
  | "graphics"
  | "other";

export type SchSelectionFilter = Record<SchSelectionCategory, boolean>;

export const SCH_SELECTION_CATEGORIES: readonly [SchSelectionCategory, string][] = [
  ["components", t("Components")],
  ["wires", t("Wires")],
  ["ports", t("Ports")],
  ["netLabels", t("Net Labels")],
  ["pins", t("Pins")],
  ["texts", t("Texts")],
  ["sheetSymbols", t("Sheet Symbols")],
  ["graphics", t("Graphics")],
  ["other", t("Other")],
];

export function allSchSelectable(): SchSelectionFilter {
  return {
    components: true,
    wires: true,
    ports: true,
    netLabels: true,
    pins: true,
    texts: true,
    sheetSymbols: true,
    graphics: true,
    other: true,
  };
}

export function schCategoryOfKind(kind: string): SchSelectionCategory {
  switch (kind) {
    case "Part":
      return "components";
    case "Wire":
    case "Bus":
    case "Bus Entry":
    case "Signal Harness":
      return "wires";
    case "Port":
    case "Power Port":
    case "Off Sheet Connector":
    case "Sheet Entry":
    case "Harness Entry":
      return "ports";
    case "Net Label":
      return "netLabels";
    case "Pin":
      return "pins";
    case "Designator":
    case "Parameter":
    case "Text String":
    case "Text Frame":
    case "Note":
    case "Sheet Name":
    case "Sheet File Name":
      return "texts";
    case "Sheet Symbol":
    case "Harness Connector":
      return "sheetSymbols";
    case "Line":
    case "Polygon":
    case "Rectangle":
    case "Round Rectangle":
    case "Arc":
    case "Full Circle":
    case "Ellipse":
    case "Pie Chart":
    case "Bezier":
    case "Image":
    case "Blanket":
      return "graphics";
    default:
      return "other";
  }
}

export function isSchKindSelectable(filter: SchSelectionFilter, kind: string): boolean {
  return filter[schCategoryOfKind(kind)];
}

export function enabledSchCategories(filter: SchSelectionFilter): SchSelectionCategory[] {
  return SCH_SELECTION_CATEGORIES.filter(([key]) => filter[key]).map(([key]) => key);
}

export function isAllSchSelected(filter: SchSelectionFilter): boolean {
  return SCH_SELECTION_CATEGORIES.every(([key]) => filter[key]);
}

export function isAnySchSelected(filter: SchSelectionFilter): boolean {
  return SCH_SELECTION_CATEGORIES.some(([key]) => filter[key]);
}

export function toggleAllSch(filter: SchSelectionFilter): SchSelectionFilter {
  const next = !isAllSchSelected(filter);
  const out = allSchSelectable();
  for (const [key] of SCH_SELECTION_CATEGORIES) out[key] = next;
  return out;
}

export function toggleSchCategory(
  filter: SchSelectionFilter,
  key: SchSelectionCategory,
): SchSelectionFilter {
  return { ...filter, [key]: !filter[key] };
}
