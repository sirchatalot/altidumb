// What is on the Active Bar. Commands that belong together share a button, which has the one that was used last.

import { t } from "./language.ts";
import { bars, splitLabel, type Entry, type Item, type MenuSet } from "./menus.ts";

/** Commands of one button. The first is there at the beginning. */
export type Group = readonly string[];

const SELECT = ["select.inside", "select.lasso", "select.outside", "select.touching", "select.line"];
const ALIGN = [
  "align.left",
  "align.right",
  "align.horizontalCenters",
  "align.distributeHorizontally",
  "align.top",
  "align.bottom",
  "align.verticalCenters",
  "align.distributeVertically",
  "align.grid",
  "align.dialog",
];
const MOVE_ON_SHEETS = [
  "edit.move",
  "edit.drag",
  "edit.moveSelection",
  "edit.dragSelection",
  "edit.moveBy",
  "edit.rotate",
  "edit.bringToFront",
  "edit.sendToBack",
];
const DRAW = [
  "place.line",
  "place.rectangle",
  "place.polygon",
  "place.arc",
  "place.fullCircle",
  "place.ellipse",
  "place.bezier",
];

export const GROUPS: Record<Exclude<MenuSet, "none">, readonly Group[]> = {
  sch: [
    MOVE_ON_SHEETS,
    [...SELECT, "select.net"],
    ALIGN,
    ["view.area"],
    ["place.part"],
    ["place.wire", "place.bus", "place.busEntry", "place.junction"],
    ["place.netLabel"],
    ["place.powerPort"],
    ["place.port", "place.offSheetConnector"],
    ["place.sheetSymbol", "place.sheetEntry"],
    ["place.signalHarness", "place.harnessConnector", "place.harnessEntry"],
    ["place.noErc", "place.differentialPair", "place.parameterSet", "place.blanket"],
    ["place.text", "place.textFrame", "place.note"],
    [...DRAW, "place.graphic"],
  ],
  schlib: [
    MOVE_ON_SHEETS,
    SELECT,
    ALIGN,
    ["view.area"],
    ["place.pin"],
    [...DRAW, "place.roundRectangle", "place.pie"],
    ["place.text", "place.textFrame"],
    ["tools.newPart"],
  ],
  pcb: [
    [
      "edit.move",
      "edit.drag",
      "edit.moveComponent",
      "edit.breakTrack",
      "edit.dragTrackEnd",
      "edit.moveSelection",
      "edit.moveBy",
      "edit.rotateBy",
      "edit.flipSelection",
    ],
    [...SELECT, "select.net", "select.copper", "select.layer"],
    ALIGN,
    ["view.area"],
    ["place.component"],
    ["route.interactive", "route.pairs", "route.tune"],
    ["place.via"],
    ["place.pad"],
    ["place.polygonPour", "place.polygonCutout", "place.fill", "place.region"],
    ["place.keepoutTrack", "place.keepoutFill", "place.keepoutRegion"],
    ["place.dimension", "reports.measure", "reports.measureObjects"],
    ["place.string"],
    ["place.body"],
    ["place.lines", "place.arc", "place.arcEdge", "place.fullCircle"],
  ],
  pcblib: [
    ["edit.move", "edit.drag", "edit.moveSelection", "edit.moveBy", "edit.rotateBy", "edit.flipSelection"],
    [...SELECT, "select.layer"],
    ALIGN,
    ["view.area"],
    ["place.pad"],
    ["place.via"],
    ["place.track", "place.arc", "place.arcEdge", "place.fullCircle"],
    ["place.fill", "place.region"],
    ["place.string"],
    ["place.body"],
  ],
  draft: [
    MOVE_ON_SHEETS,
    SELECT,
    ALIGN,
    ["view.area"],
    ["draft.assemblyView", "draft.fabricationView", "draft.drillView", "draft.detailView", "draft.componentView"],
    ["draft.billOfMaterials", "draft.drillTable", "draft.layerStackLegend", "draft.table"],
    [
      "draft.linearDimension",
      "draft.radialDimension",
      "draft.diametralDimension",
      "draft.angularDimension",
      "draft.ordinateDimension",
    ],
    ["draft.callout", "draft.note", "draft.centerMark", "draft.surfaceFinish"],
    ["place.text"],
    ["place.line", "place.rectangle", "place.arc", "place.fullCircle", "place.polygon", "place.graphic"],
  ],
};

/** The item of a command in the menus, so that it has the same name on the bar. */
export function itemOf(set: MenuSet, command: string): Item | undefined {
  const find = (entries: readonly Entry[]): Item | undefined => {
    for (const entry of entries) {
      if (entry === "-") continue;
      if (entry.command === command) return entry;
      const inside = entry.items && find(entry.items);
      if (inside) return inside;
    }
    return undefined;
  };
  return find(bars[set]);
}

/** Names that say more than those in the menus, which have the name of the menu before them. */
const NAMES: Record<string, string> = {
  "edit.move": t("Move"),
  "place.arc": t("Place Arc"),
  "place.bus": t("Place Bus"),
  "place.ellipse": t("Place Ellipse"),
  "place.fill": t("Place Fill"),
  "place.fullCircle": t("Place Full Circle"),
  "place.line": t("Place Line"),
  "place.netLabel": t("Place Net Label"),
  "place.noErc": t("Place Generic No ERC"),
  "place.pad": t("Place Pad"),
  "place.part": t("Place Part"),
  "place.pin": t("Place Pin"),
  "place.polygon": t("Place Polygon"),
  "place.port": t("Place Port"),
  "place.powerPort": t("Place Power Port"),
  "place.rectangle": t("Place Rectangle"),
  "place.region": t("Place Solid Region"),
  "place.sheetSymbol": t("Place Sheet Symbol"),
  "place.string": t("Place String"),
  "place.text": t("Place Text String"),
  "place.track": t("Place Track"),
  "place.via": t("Place Via"),
  "place.wire": t("Place Wire"),
  "tools.newPart": t("New Part"),
  "view.area": t("Zoom to Area"),
  "place.lines": t("Place Line"),
};

/** What a command is called on the bar. */
export const nameOf = (command: string, item: Item): string => NAMES[command] ?? splitLabel(item.label).join("");

/** The command that a button has: the one of its group that was used last. */
export const shownOf = (group: Group, last: ReadonlySet<string>): string =>
  group.find((command) => last.has(command)) ?? group[0];

/** Notes that a command was used, and that the others of its group weren't. */
export const used = (group: Group, command: string, last: ReadonlySet<string>): Set<string> =>
  new Set([...[...last].filter((other) => !group.includes(other)), command]);
