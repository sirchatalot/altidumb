import type { ReactNode } from "react";
import { isEnabled, run } from "./commands";
import { keysFor } from "./keymap";
import type { Space } from "./space";
import { t } from "./language";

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
};

const SHEET: Button[] = [
  ["move", "edit.move", t("Move")],
  ["area", "view.area", t("Zoom to Area")],
  ["part", "place.part", t("Place Part")],
  ["line", "place.wire", t("Place Wire")],
  ["bus", "place.bus", t("Place Bus")],
  ["label", "place.netLabel", t("Place Net Label")],
  ["power", "place.powerPort", t("Place Power Port")],
  ["port", "place.port", t("Place Port")],
  ["sheet", "place.sheetSymbol", t("Place Sheet Symbol")],
  ["cross", "place.noErc", t("Place Generic No ERC")],
  ["text", "place.text", t("Place Text String")],
];

type Button = [icon: string, command: string, label: string];

const SYMBOL: Button[] = [
  ["move", "edit.move", t("Move")],
  ["area", "view.area", t("Zoom to Area")],
  ["pin", "place.pin", t("Place Pin")],
  ["line", "place.line", t("Place Line")],
  ["rectangle", "place.rectangle", t("Place Rectangle")],
  ["polygon", "place.polygon", t("Place Polygon")],
  ["arc", "place.arc", t("Place Arc")],
  ["circle", "place.fullCircle", t("Place Full Circle")],
  ["ellipse", "place.ellipse", t("Place Ellipse")],
  ["text", "place.text", t("Place Text String")],
  ["part", "tools.newPart", t("New Part")],
];

const FOOTPRINT: Button[] = [
  ["move", "edit.move", t("Move")],
  ["area", "view.area", t("Zoom to Area")],
  ["pad", "place.pad", t("Place Pad")],
  ["via", "place.via", t("Place Via")],
  ["track", "place.track", t("Place Track")],
  ["arc", "place.arc", t("Place Arc")],
  ["circle", "place.fullCircle", t("Place Full Circle")],
  ["fill", "place.fill", t("Place Fill")],
  ["region", "place.region", t("Place Solid Region")],
  ["text", "place.string", t("Place String")],
];

/** Altium's Active Bar: the most used commands, at the top of the design space. */
export function ActiveBar({ space }: { space: Space }) {
  if (!space.editable) return null;
  const buttons =
    space.kind === "schematic" ? SHEET : space.editor === "sch" ? SYMBOL : FOOTPRINT;
  return (
    <div className="active-bar" role="toolbar" aria-label={t("Active Bar")}>
      {buttons.map(([icon, command, label]) => {
        const keys = keysFor(command, space.editor);
        return (
          <button
            key={command}
            title={keys ? `${label} (${keys})` : label}
            aria-label={label}
            // Keeps the keyboard with the drawing.
            onPointerDown={(event) => event.preventDefault()}
            onClick={() => isEnabled(command) && run(command)}
          >
            <svg viewBox="0 0 16 16">{ICONS[icon]}</svg>
          </button>
        );
      })}
    </div>
  );
}
