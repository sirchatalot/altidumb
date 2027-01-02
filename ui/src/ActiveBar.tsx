import { useRef, type ReactNode } from "react";
import { GROUPS, itemOf, nameOf, shownOf, used, type Group } from "./bargroups";
import { isEnabled, run } from "./commands";
import { keysFor } from "./keymap";
import { t } from "./language";
import { openAt, menuOf } from "./menu";
import type { Entry, MenuSet } from "./menus";
import { settings } from "./settings";
import { Signal } from "./signal";
import type { Space } from "./space";

/** Our own icons, 16 units wide. Filled parts use `f`. */
const ICONS: Record<string, ReactNode> = {
  move: <path d="M8 1v14M1 8h14M8 1 6 3M8 1l2 2M8 15l-2-2M8 15l2-2M1 8l2-2M1 8l2 2M15 8l-2-2M15 8l-2 2" />,
  area: <path d="M2 2h12v12H2z" strokeDasharray="2 2" />,
  pin: (
    <>
      <path d="M1 8h9" />
      <path className="f" d="M10 5h5v6h-5z" />
    </>
  ),
  line: <path d="M2 14V7h7V2h5" />,
  rectangle: <path d="M2 4h12v8H2z" />,
  polygon: <path d="M3 2v12l11-6z" />,
  arc: <path d="M2 13A11 11 0 0 1 13 2" />,
  circle: <circle cx="8" cy="8" r="6" />,
  ellipse: <ellipse cx="8" cy="8" rx="7" ry="4" />,
  text: <path d="M3 13 8 2l5 11M5 9h6" />,
  part: <path d="M2 2h7v7H2zM9 6h5v8H6v-5" />,
  pad: (
    <>
      <circle className="f" cx="8" cy="8" r="6.5" />
      <circle className="hole" cx="8" cy="8" r="2.5" />
    </>
  ),
  via: (
    <>
      <circle cx="8" cy="8" r="5" />
      <circle className="f" cx="8" cy="8" r="2" />
    </>
  ),
  track: <path d="M2 13h5l6-6V2" strokeWidth="3" />,
  fill: <path className="f" d="M2 4h12v8H2z" />,
  bus: <path d="M2 13V6h12" strokeWidth="3" />,
  label: <path d="M2 13h12M4 10l3-7 3 7M5 8h4" />,
  power: <path d="M8 14V5M3 5h10" />,
  port: <path d="M2 5h9l3 3-3 3H2z" />,
  sheet: <path d="M2 3h12v10H2zM2 6h3M2 9h3" />,
  cross: <path d="M3 3l10 10M13 3 3 13" />,
  region: <path className="f" d="M2 6l5-4 7 3-2 9H4z" />,
  drag: <path d="M1 12h5l4-5h5M8 1v4M6 3l2-2 2 2" />,
  front: (
    <>
      <path d="M6 6h8v8H6z" />
      <path className="f" d="M2 2h8v8H2z" />
    </>
  ),
  back: (
    <>
      <path className="f" d="M6 6h8v8H6z" />
      <path className="hole" d="M2 2h8v8H2z" />
      <path d="M2 2h8v8H2z" />
    </>
  ),
  turn: <path d="M13 8a5 5 0 1 1-2-4M11 1v3.5H7.5" />,
  flip: <path d="M8 1v14M6 4v8L1 12zM10 4v8l5 0z" />,
  cut: <path d="M1 8h5M10 8h5M6 4l4 8" />,
  inside: (
    <>
      <path d="M2 2h12v12H2z" strokeDasharray="2 2" />
      <path className="f" d="M6 6h4v4H6z" />
    </>
  ),
  outside: (
    <>
      <path d="M6 6h8v8H6z" strokeDasharray="2 2" />
      <path className="f" d="M1 1h4v4H1z" />
    </>
  ),
  lasso: <path d="M5 10C0 8 2 2 8 2s8 6 3 8-7 0-6 2 3 1 2 3" strokeDasharray="2 1.5" />,
  touching: (
    <>
      <path d="M2 2h9v9H2z" strokeDasharray="2 2" />
      <path className="f" d="M9 9h5v5H9z" />
    </>
  ),
  crossing: (
    <>
      <path d="M1 15 15 1" strokeDasharray="2 2" />
      <path className="f" d="M6 6h4v4H6z" />
    </>
  ),
  net: (
    <>
      <path d="M3 13h5V3h5" />
      <circle className="f" cx="3" cy="13" r="2" />
      <circle className="f" cx="13" cy="3" r="2" />
    </>
  ),
  layers: <path d="M8 2l6 3-6 3-6-3zM2 8l6 3 6-3M2 11l6 3 6-3" />,
  left: <path d="M2 1v14M4 3h9v3H4zM4 10h5v3H4z" />,
  right: <path d="M14 1v14M3 3h9v3H3zM7 10h5v3H7z" />,
  top: <path d="M1 2h14M3 4h3v9H3zM10 4h3v5h-3z" />,
  bottom: <path d="M1 14h14M3 3h3v9H3zM10 7h3v5h-3z" />,
  centers: <path d="M8 1v14M3 3h10v3H3zM5 10h6v3H5z" />,
  middles: <path d="M1 8h14M3 3h3v10H3zM10 5h3v6h-3z" />,
  across: <path d="M1 1v14M15 1v14M6 4h4v8H6z" />,
  down: <path d="M1 1h14M1 15h14M4 6h8v4H4z" />,
  grid: <path d="M5 1v14M11 1v14M1 5h14M1 11h14" />,
  entry: <path d="M3 13 13 3" strokeWidth="2" />,
  junction: (
    <>
      <path d="M1 8h14M8 8v7" />
      <circle className="f" cx="8" cy="8" r="2.5" />
    </>
  ),
  offSheet: <path d="M2 5h6l3 3-3 3H2l3-3zM11 8h4" />,
  sheetEntry: <path d="M5 2h9v12H5zM1 8h8M7 6l2 2-2 2" />,
  harness: <path d="M1 8h5M6 8l4-5h5M6 8h9M6 8l4 5h5" />,
  harnessEntry: <path d="M15 2H9v12h6M1 8h8M4 6v4" />,
  pair: <path d="M1 4h4l4 3h6M1 12h4l4-3h6" />,
  parameters: <path d="M2 2h12v12H2zM5 6h6M5 10h6" />,
  blanket: <path d="M2 4l6-2 6 3-1 8-9 1z" strokeDasharray="2 1.5" />,
  frame: <path d="M1 2h14v12H1zM4 5h8M4 8h8M4 11h5" />,
  note: <path d="M2 2h12v8l-4 4H2zM14 10h-4v4" />,
  curve: <path d="M1 13C5-4 11 20 15 3" />,
  picture: <path d="M1 3h14v10H1zM1 11l4-4 4 4 2-2 4 4" />,
  tuning: <path d="M1 8h2V4h3v8h3V4h3v8h1V8h2" />,
  cutout: (
    <>
      <path className="f" d="M1 2h14v12H1z" />
      <path className="hole" d="M5 5h6v6H5z" />
    </>
  ),
  pour: (
    <>
      <path className="f" d="M1 2h14v12H1z" />
      <circle className="hole" cx="6" cy="8" r="3" />
      <circle className="f" cx="6" cy="8" r="1.5" />
    </>
  ),
  keepout: (
    <>
      <circle cx="8" cy="8" r="6.5" />
      <path d="M3.5 3.5l9 9" />
    </>
  ),
  dimension: <path d="M1 2v12M15 2v12M1 8h14M4 5 1 8l3 3M12 5l3 3-3 3" />,
  measure: <path d="M1 11 11 1l4 4L5 15zM4 8l2 2M7 5l2 2" />,
  assembly: <path d="M1 2h14v12H1zM3 5h5v3H3zM10 5h3v6h-3zM3 10h5v2H3z" />,
  drills: (
    <>
      <path d="M1 2h14v12H1z" />
      <circle cx="5" cy="6" r="1.5" />
      <path d="M9 4.5h3v3H9zM8 9.5l2 3H6z" />
    </>
  ),
  table: <path d="M1 2h14v12H1zM1 6h14M1 10h14M6 2v12" />,
  callout: <path d="M1 14l6-7h8M1 14l1-4M1 14l4-1M8 5h6" />,
  body: <path d="M8 1l6 3v8l-6 3-6-3V4zM2 4l6 3 6-3M8 7v8" />,
};

/** The icon of each command. What has none gets that of the first command in its group. */
const ICON_OF: Record<string, string> = {
  "edit.move": "move",
  "edit.drag": "drag",
  "edit.dragSelection": "drag",
  "edit.dragTrackEnd": "drag",
  "edit.moveComponent": "part",
  "edit.breakTrack": "cut",
  "edit.rotate": "turn",
  "edit.rotateBy": "turn",
  "edit.flipSelection": "flip",
  "edit.bringToFront": "front",
  "edit.sendToBack": "back",
  "select.inside": "inside",
  "select.lasso": "lasso",
  "select.outside": "outside",
  "select.touching": "touching",
  "select.line": "crossing",
  "select.net": "net",
  "select.copper": "track",
  "select.layer": "layers",
  "align.left": "left",
  "align.right": "right",
  "align.horizontalCenters": "centers",
  "align.distributeHorizontally": "across",
  "align.top": "top",
  "align.bottom": "bottom",
  "align.verticalCenters": "middles",
  "align.distributeVertically": "down",
  "align.grid": "grid",
  "view.area": "area",
  "place.part": "part",
  "place.component": "part",
  "tools.newPart": "part",
  "place.pin": "pin",
  "place.wire": "line",
  "place.bus": "bus",
  "place.busEntry": "entry",
  "place.junction": "junction",
  "place.netLabel": "label",
  "place.powerPort": "power",
  "place.port": "port",
  "place.offSheetConnector": "offSheet",
  "place.sheetSymbol": "sheet",
  "place.sheetEntry": "sheetEntry",
  "place.signalHarness": "harness",
  "place.harnessConnector": "harness",
  "place.harnessEntry": "harnessEntry",
  "place.noErc": "cross",
  "place.differentialPair": "pair",
  "place.parameterSet": "parameters",
  "place.blanket": "blanket",
  "place.text": "text",
  "place.string": "text",
  "place.textFrame": "frame",
  "place.note": "note",
  "place.line": "line",
  "place.lines": "line",
  "place.rectangle": "rectangle",
  "place.polygon": "polygon",
  "place.arc": "arc",
  "place.arcEdge": "arc",
  "place.fullCircle": "circle",
  "place.ellipse": "ellipse",
  "place.pie": "ellipse",
  "place.roundRectangle": "rectangle",
  "place.bezier": "curve",
  "place.graphic": "picture",
  "place.track": "track",
  "route.interactive": "track",
  "route.pairs": "pair",
  "route.tune": "tuning",
  "place.via": "via",
  "place.pad": "pad",
  "place.polygonPour": "pour",
  "place.polygonCutout": "cutout",
  "place.fill": "fill",
  "place.region": "region",
  "place.keepoutTrack": "keepout",
  "place.dimension": "dimension",
  "reports.measure": "measure",
  "place.body": "body",
  "draft.assemblyView": "assembly",
  "draft.fabricationView": "track",
  "draft.drillView": "drills",
  "draft.billOfMaterials": "table",
  "draft.drillTable": "table",
  "draft.layerStackLegend": "layers",
  "draft.detailView": "assembly",
  "draft.componentView": "assembly",
  "draft.table": "table",
  "draft.linearDimension": "dimension",
  "draft.radialDimension": "dimension",
  "draft.diametralDimension": "dimension",
  "draft.angularDimension": "dimension",
  "draft.ordinateDimension": "dimension",
  "draft.centerMark": "note",
  "draft.surfaceFinish": "note",
  "draft.callout": "callout",
  "draft.note": "note",
};

/** How long a button is held down before its menu opens, in milliseconds. */
const HOLD = 400;

/** The commands that were used last, each in its group. */
const last = new Signal<ReadonlySet<string>>(new Set());

/** Altium's Active Bar: the most used commands, at the top of the design space. */
export function ActiveBar({ space }: { space: Space }) {
  const { activeBar } = settings.use();
  // What is selected decides which commands can be used.
  space.selection.use();
  if (!space.editable || !activeBar) return null;
  const set = menuOf(space);
  return (
    <div className="active-bar" role="toolbar" aria-label={t("Active Bar")}>
      {GROUPS[set].map((group) => (
        <GroupButton key={group[0]} space={space} set={set} group={group} />
      ))}
    </div>
  );
}

function GroupButton({ space, set, group }: { space: Space; set: MenuSet; group: Group }) {
  const button = useRef<HTMLButtonElement>(null);
  const hold = useRef<ReturnType<typeof setTimeout>>(undefined);
  const command = shownOf(group, last.use());
  const item = itemOf(set, command);
  if (!item) return null;
  const has = group.length > 1;
  const use = (chosen: string) => {
    last.value = used(group, chosen, last.value);
    run(chosen);
  };
  const open = () => {
    const box = button.current!.getBoundingClientRect();
    const items = group.flatMap((other): Entry[] => {
      const found = itemOf(set, other);
      return found ? [{ ...found, act: () => use(other) }] : [];
    });
    openAt(items, { x: box.left, y: box.bottom + 2 });
  };
  const keys = keysFor(command, space.editor);
  const name = nameOf(command, item);
  return (
    <button
      ref={button}
      title={keys ? `${name} (${keys})` : name}
      aria-label={name}
      aria-haspopup={has ? "menu" : undefined}
      className={isEnabled(command) ? "" : "unusable"}
      onPointerDown={(event) => {
        // Keeps the keyboard with the drawing.
        event.preventDefault();
        if (!has || event.button !== 0) return;
        hold.current = setTimeout(() => {
          hold.current = undefined;
          open();
        }, HOLD);
      }}
      onPointerLeave={() => clearTimeout(hold.current)}
      onClick={() => {
        // After its menu has opened, letting go of the button isn't a click.
        if (has && hold.current === undefined) return;
        clearTimeout(hold.current);
        hold.current = undefined;
        if (isEnabled(command)) use(command);
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        if (has) open();
      }}
    >
      <svg viewBox="0 0 16 16">{ICONS[ICON_OF[command] ?? ICON_OF[group[0]]]}</svg>
      {has && <span className="more" />}
    </button>
  );
}
