// Tools, Preferences. The pages and names are Altium's, as far as we have what they are about.

import { api } from "./api";
import { FINISHES, MASK_COLORS } from "./looks";
import { useState, type ReactNode } from "react";
import { active, attempt, dialog, openSpaces } from "./app";
import { Dialog, tell } from "./dialogs";
import { BOARD_KINDS, SHEET_KINDS } from "./defaults";
import { DefaultsPage } from "./DefaultsPage";
import { LAYER_KINDS, moved, type LayerKind } from "./layerorder";
import {
  BOARD_PAN_STYLES,
  COMP_DRAGS,
  CURSORS,
  DEFAULTS,
  isDigits,
  isIncrement,
  isMargin,
  isSingleLayerEnabled,
  set,
  settings,
  type Settings,
  SHEET_CURSORS,
  SHEET_GRID_STYLES,
  SHEET_PAN_STYLES,
  sheetDisplay,
} from "./settings";
import { CONFLICTS } from "./tools";
import { length, parseLength, parseNumber, type Units } from "./units";
import { watch } from "./violations";
import { clashes, has, KEYS, toggled, WHEEL } from "./wheel";
import { language, languageNeedsRestart, LANGUAGES, t, type Language } from "./language";

type Flag = { [K in keyof Settings]: Settings[K] extends boolean ? K : never }[keyof Settings];

/** Lengths, an angle, and integer counts. */
type Size =
  | "sheetSnap"
  | "sheetVisibleGrid"
  | "boardSnap"
  | "rotationStep"
  | "autoIncrement"
  | "secondaryIncrement"
  | "designatorMarginX"
  | "designatorMarginY"
  | "nameMarginX"
  | "nameMarginY"
  | "sheetPanStep"
  | "sheetPanShiftStep"
  | "boardPanSpeed"
  | "boardPanStep"
  | "boardPanShiftStep";

/** What is a number and not a length. */
const NUMBERS: readonly Size[] = ["rotationStep", "autoIncrement", "secondaryIncrement", "boardPanSpeed"];

interface Form {
  flag: (key: Flag, label: string) => ReactNode;
  choice: <
    K extends
      | "language"
      | "conflicts"
      | "units"
      | "cursor"
      | "sheetCursor"
      | "sheetGridStyle"
      | "sheetPanStyle"
      | "boardPanStyle"
      | "compDrag"
      | "maskColor"
      | "finish",
  >(
    key: K,
    label: string,
    choices: [Settings[K], string][],
  ) => ReactNode;
  size: (key: Size, label: string) => ReactNode;
  color: (key: "sheetGridColor" | "cursorColor", label: string) => ReactNode;
  now: Settings;
  units: Units;
  change: (changed: Partial<Settings>) => void;
}

const UNITS: [Settings["units"], string][] = [
  ["document", t("As in the document")],
  ["mil", t("Mils")],
  ["mm", t("Millimeters")],
];

interface PageOf {
  name: string;
  keys: (keyof Settings)[];
  show: (form: Form) => ReactNode;
}

function WheelTable({ now, change }: Pick<Form, "now" | "change">) {
  const both = clashes(now);
  return (
    <>
      <table className="wheel">
        <thead>
          <tr>
            <th rowSpan={2}>{t("Action")}</th>
            <th colSpan={4}>{t("Button Configuration")}</th>
          </tr>
          <tr>
            <th>{t("Ctrl")}</th>
            <th>{t("Shift")}</th>
            <th>{t("Alt")}</th>
            <th>{t("Mouse")}</th>
          </tr>
        </thead>
        <tbody>
          {WHEEL.map(({ key, name, click }) => (
            <tr key={key}>
              <td>{name}</td>
              {KEYS.map((k) => (
                <td key={k}>
                  <input
                    type="checkbox"
                    aria-label={`${name}: ${k}`}
                    checked={has(now[key], k)}
                    onChange={() => change({ [key]: toggled(now[key], k) })}
                  />
                </td>
              ))}
              <td>{click ? t("Wheel Click") : t("Wheel")}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {both.map(([a, b]) => (
        <p key={a + b} className="wrong">
          {t("{a} and {b} have the same keys, so only the first works.", { a, b })}
        </p>
      ))}
      <p className="hint">{t("Command works like Ctrl. Changing the channel has no effect yet.")}</p>
    </>
  );
}

function LayerDrawingOrder({ now, change }: Pick<Form, "now" | "change">) {
  const [chosen, setChosen] = useState<LayerKind>("current");
  const kinds = now.layerOrder.split(",") as LayerKind[];
  const move = (by: -1 | 1) => change({ layerOrder: moved(now.layerOrder, chosen, by) });
  return (
    <>
      <p>{t("Layer Drawing Order")}</p>
      <ul className="choices" aria-label={t("Layer Drawing Order")}>
        {kinds.map((kind) => (
          <li key={kind} className={kind === chosen ? "chosen" : ""} onClick={() => setChosen(kind)}>
            {LAYER_KINDS[kind]}
          </li>
        ))}
      </ul>
      <p>
        <button type="button" disabled={kinds[0] === chosen} onClick={() => move(-1)}>
          {t("Promote")}
        </button>{" "}
        <button type="button" disabled={kinds.at(-1) === chosen} onClick={() => move(1)}>
          {t("Demote")}
        </button>
      </p>
      <p className="hint">{t("What is further up in the list is drawn over the rest.")}</p>
    </>
  );
}

const PERMANENT = t("Without Permanent, what you choose with Tab while placing an object is the default for the next one.");

const PAGES: PageOf[] = [
  {
    name: t("System - General"),
    keys: ["language", "leftRightSelection", "clickClears", "activeBar", "units", "sounds", "nyanCat"],
    show: ({ now, flag, choice }) => (
      <>
        {choice("language", t("Language"), [["", t("Same as the system")], ...LANGUAGES.map(([code, name]): [Language, string] => [code, name])])}
        {languageNeedsRestart(now.language, language(), navigator.languages) && (
          <p className="hint">{t("The language changes when Altidumb is started again.")}</p>
        )}
        {flag("leftRightSelection", t("Use Left/Right Selection"))}
        {flag("clickClears", t("Click Clears Selection"))}
        {flag("activeBar", t("Active Bar"))}
        {choice("units", t("Units of documents"), UNITS)}
        {/* Not in Altium. */}
        {flag("sounds", t("Sound effects while routing"))}
        {flag("nyanCat", t("Nyan Cat"))}
      </>
    ),
  },
  {
    name: t("System - Projects Panel"),
    keys: ["vcsStatus"],
    show: ({ flag }) => flag("vcsStatus", t("Show VCS status")),
  },
  {
    name: t("System - Mouse Wheel Configuration"),
    keys: [...WHEEL.map((action) => action.key), "trackpad", "pinch", "pinchSpeed"],
    show: ({ flag, now, change }) => (
      <>
        <WheelTable now={now} change={change} />
        {flag("trackpad", t("Two fingers on a trackpad scroll, whatever the wheel does"))}
        {flag("pinch", t("Pinching on a trackpad zooms"))}
        <label>
          {t("Pinch Zoom Speed")}
          <input
            type="range"
            min={1}
            max={5}
            value={now.pinchSpeed}
            disabled={!now.pinch}
            onChange={(event) => change({ pinchSpeed: Number(event.target.value) })}
          />
        </label>
      </>
    ),
  },
  {
    name: t("Schematic - General"),
    keys: [
      "displayCrossOvers",
      "optimizeWires",
      "pinDirection",
      "sheetEntryDirection",
      "portDirection",
      "unconnectedLeftToRight",
      "designatorMarginX",
      "designatorMarginY",
      "nameMarginX",
      "nameMarginY",
      "autoIncrement",
      "secondaryIncrement",
      "copyNoErc",
      "copyParameterSets",
      "copyNotes",
    ],
    show: ({ flag, size }) => (
      <>
        <h4>{t("Options")}</h4>
        {flag("displayCrossOvers", t("Display Cross-Overs"))}
        {flag("optimizeWires", t("Optimize Wires & Buses"))}
        {flag("pinDirection", t("Pin Direction"))}
        {flag("sheetEntryDirection", t("Sheet Entry Direction"))}
        {flag("portDirection", t("Port Direction"))}
        {flag("unconnectedLeftToRight", t("Unconnected Left To Right"))}
        <h4>{t("Include with Clipboard")}</h4>
        {flag("copyNoErc", t("No-ERC Markers"))}
        {flag("copyParameterSets", t("Parameter Sets"))}
        {flag("copyNotes", t("Notes"))}
        <h4>{t("Pin Settings")}</h4>
        <p className="subgroup">{t("Designator")}</p>
        {size("designatorMarginX", t("Margin X"))}
        {size("designatorMarginY", t("Margin Y"))}
        <p className="subgroup">{t("Name")}</p>
        {size("nameMarginX", t("Margin X"))}
        {size("nameMarginY", t("Margin Y"))}
        <h4>{t("Auto-Increment During Placement")}</h4>
        {size("autoIncrement", t("Primary"))}
        {size("secondaryIncrement", t("Secondary"))}
      </>
    ),
  },
  {
    name: t("Schematic - Graphical Editing"),
    keys: [
      "alwaysDrag",
      "resetDesignatorsOnPaste",
      "useHarnessColor",
      "sheetNetColors",
      "showPinDesignators",
      "sheetAutoPan",
      "sheetPanStyle",
      "sheetPanSpeed",
      "sheetPanStep",
      "sheetPanShiftStep",
      "sheetCursor",
    ],
    show: ({ now, change, flag, choice, size }) => (
      <>
        <h4>{t("Options")}</h4>
        {flag("alwaysDrag", t("Always Drag"))}
        {flag("resetDesignatorsOnPaste", t("Reset Parts Designators On Paste"))}
        {flag("useHarnessColor", t("Sheet Entries and Ports use Harness Color"))}
        {flag("sheetNetColors", t("Net Color Override"))}
        {flag("showPinDesignators", t("Show Pin Designators"))}
        <h4>{t("Auto Pan Options")}</h4>
        {flag("sheetAutoPan", t("Enable Auto Pan"))}
        {choice("sheetPanStyle", t("Style"), SHEET_PAN_STYLES)}
        <label>
          {t("Speed")}
          <input
            type="range"
            min={1}
            max={10}
            value={now.sheetPanSpeed}
            onChange={(event) => change({ sheetPanSpeed: Number(event.target.value) })}
          />
        </label>
        {size("sheetPanStep", t("Step Size"))}
        {size("sheetPanShiftStep", t("Shift Step Size"))}
        <h4>{t("Cursor")}</h4>
        {choice("sheetCursor", t("Cursor Type"), SHEET_CURSORS)}
      </>
    ),
  },
  {
    name: t("Schematic - Grids"),
    keys: ["sheetGridStyle", "sheetGridColor", "sheetSnap", "sheetVisibleGrid"],
    show: ({ choice, color, size }) => (
      <>
        <h4>{t("Grid Options")}</h4>
        {choice("sheetGridStyle", t("Grid"), SHEET_GRID_STYLES)}
        {color("sheetGridColor", t("Grid Color"))}
        <h4>{t("Grid Sizes")}</h4>
        {size("sheetSnap", t("Snap Grid"))}
        {size("sheetVisibleGrid", t("Visible Grid"))}
      </>
    ),
  },
  {
    name: t("Schematic - Defaults"),
    keys: ["sheetDefaults", "sheetPermanent"],
    show: ({ now, units, change, flag }) => (
      <>
        <DefaultsPage
          kinds={SHEET_KINDS}
          editor="sch"
          defaults={now.sheetDefaults}
          units={units}
          change={(all) => change({ sheetDefaults: all })}
        />
        {flag("sheetPermanent", t("Permanent"))}
        <p className="hint">{PERMANENT}</p>
      </>
    ),
  },
  {
    name: t("PCB Editor - General"),
    keys: [
      "onlineCheck",
      "snapToCenter",
      "smartComponentSnap",
      "protectLocked",
      "rotationStep",
      "cursor",
      "cursorColor",
      "compDrag",
      "metricDigits",
      "boardAutoPan",
      "boardPanStyle",
      "boardPanSpeed",
      "boardPanStep",
      "boardPanShiftStep",
      "repour",
      "boardSnap",
    ],
    show: ({ flag, choice, color, size, now, change }) => (
      <>
        <h4>{t("Editing Options")}</h4>
        {flag("onlineCheck", t("Online DRC"))}
        <p className="subgroup">{t("Object Snap Options")}</p>
        <div className="nested">
          {flag("snapToCenter", t("Snap To Center"))}
          {flag("smartComponentSnap", t("Smart Component Snap"))}
        </div>
        {flag("protectLocked", t("Protect Locked Objects"))}
        <h4>{t("Other")}</h4>
        {size("rotationStep", t("Rotation Step"))}
        {choice("cursor", t("Cursor Type"), CURSORS)}
        {color("cursorColor", t("Cursor Color"))}
        {choice("compDrag", t("Comp Drag"), COMP_DRAGS)}
        {size("boardSnap", t("Snap Grid"))}
        <h4>{t("Metric Display Precision")}</h4>
        <label>
          {t("Digits")}
          <input
            type="number"
            min={1}
            max={6}
            value={now.metricDigits}
            onChange={(event) => {
              const digits = Number(event.target.value);
              if (isDigits(digits)) change({ metricDigits: digits });
            }}
          />
        </label>
        <h4>{t("Autopan Options")}</h4>
        {flag("boardAutoPan", t("Enable Auto Pan"))}
        {choice("boardPanStyle", t("Style"), BOARD_PAN_STYLES)}
        {size("boardPanSpeed", t("Speed (pixels per second)"))}
        {size("boardPanStep", t("Step Size"))}
        {size("boardPanShiftStep", t("Shift Step Size"))}
        <h4>{t("Polygon Rebuild")}</h4>
        {flag("repour", t("Repour Polygons After Modification"))}
      </>
    ),
  },
  {
    name: t("PCB Editor - Board Insight Display"),
    keys: [
      "liveHighlight",
      "liveWithShift",
      "liveOutline",
      "singleLayerHide",
      "singleLayerGray",
      "singleLayerMono",
    ],
    show: ({ flag, now, change }) => (
      <>
        <h4>{t("Live Highlighting")}</h4>
        {flag("liveHighlight", t("Enabled"))}
        {flag("liveWithShift", t("Live Highlighting only when Shift Key Down"))}
        <label>
          {t("Outline Strength")}
          <input
            type="range"
            min={1}
            max={5}
            value={now.liveOutline}
            onChange={(event) => change({ liveOutline: Number(event.target.value) })}
          />
        </label>
        <p className="hint">{t("The net under the pointer lights up. Hold Shift to light up poured copper as well.")}</p>
        <h4>{t("Available Single Layer Modes")}</h4>
        {flag("singleLayerHide", t("Hide Other Layers"))}
        {flag("singleLayerGray", t("Gray Scale Other Layers"))}
        {flag("singleLayerMono", t("Monochrome Other Layers"))}
      </>
    ),
  },
  {
    name: t("PCB Editor - Display"),
    keys: ["layerOrder"],
    show: ({ now, change }) => <LayerDrawingOrder now={now} change={change} />,
  },
  {
    name: t("PCB Editor - 3D View"),
    keys: ["maskColor", "finish", "perspective"],
    show: ({ choice, flag }) => (
      <>
        {choice("maskColor", t("Solder Mask"), MASK_COLORS)}
        {choice("finish", t("Surface Finish"), FINISHES)}
        {flag("perspective", t("Perspective Projection"))}
      </>
    ),
  },
  {
    name: t("PCB Editor - Interactive Routing"),
    keys: ["conflicts", "removeLoops", "pickUpWidth"],
    show: ({ flag, choice }) => (
      <>
        {choice(
          "conflicts",
          t("Routing Conflict Resolution"),
          Object.entries(CONFLICTS) as [Settings["conflicts"], string][],
        )}
        {flag("removeLoops", t("Automatically Remove Loops"))}
        {flag("pickUpWidth", t("Pickup Track Width From Existing Routes"))}
      </>
    ),
  },
  {
    name: t("PCB Editor - Defaults"),
    keys: ["boardDefaults", "boardPermanent"],
    show: ({ now, units, change, flag }) => (
      <>
        <DefaultsPage
          kinds={BOARD_KINDS}
          editor="pcb"
          defaults={now.boardDefaults}
          units={units}
          change={(all) => change({ boardDefaults: all })}
        />
        {flag("boardPermanent", t("Permanent"))}
        <p className="hint">{PERMANENT}</p>
      </>
    ),
  },
];

async function startOrStopChecks(on: boolean) {
  for (const space of await openSpaces()) {
    if (on) await watch(space);
    else space.showViolations([]);
  }
}

export function PreferencesDialog() {
  const units: Units = active.value?.units.value ?? "mil";
  const [now, setNow] = useState(settings.value);
  const isBoard = active.value?.editor === "pcb";
  const [at, setAt] = useState(
    isBoard ? PAGES.findIndex((p) => p.name === t("PCB Editor - General")) : 0,
  );
  // What was typed, until it is a length.
  const [typed, setTyped] = useState<Partial<Record<keyof Settings, string>>>({});
  const change = (changed: Partial<Settings>) => setNow({ ...now, ...changed });
  const reset = (keys: (keyof Settings)[]) => {
    change(Object.fromEntries(keys.map((key) => [key, DEFAULTS[key]])));
    setTyped({});
  };
  const wrong = Object.keys(typed).length > 0;

  /** What was typed for a length, an angle, or an integer step, or null if it makes no sense. */
  const read = (key: Size, text: string): number | null => {
    if (key === "autoIncrement" || key === "secondaryIncrement") {
      const step = text.trim() === "" ? NaN : Number(text);
      return isIncrement(step) ? step : null;
    }
    if (key === "boardPanSpeed") {
      const speed = parseNumber(text);
      return speed >= 1 && speed <= 10_000 ? speed : null;
    }
    if (key !== "rotationStep") {
      const mils = parseLength(text, units);
      return mils !== null && (mils > 0 || (isMargin(key) && mils === 0)) ? mils : null;
    }
    // Altium's own limits.
    const degrees = parseNumber(text);
    return degrees >= 0.001 && degrees <= 360 ? degrees : null;
  };

  const form: Form = {
    now,
    units,
    color: (key, label) => (
      <label>
        {label}
        <input type="color" value={now[key]} onChange={(event) => change({ [key]: event.target.value })} />
      </label>
    ),
    change,
    flag: (key, label) => (
      <label className="option">
        <input
          type="checkbox"
          checked={now[key]}
          onChange={(event) => change({ [key]: event.target.checked })}
        />
        {label}
      </label>
    ),
    choice: (key, label, choices) => (
      <label>
        {label}
        <select
          value={now[key]}
          onChange={(event) => change({ [key]: event.target.value } as Partial<Settings>)}
        >
          {choices.map(([value, text]) => (
            <option key={value} value={value}>
              {text}
            </option>
          ))}
        </select>
      </label>
    ),
    size: (key, label) => (
      <label>
        {label}
        <input
          value={
            typed[key] ??
            (NUMBERS.includes(key) ? String(now[key]) : length(now[key], units))
          }
          aria-invalid={typed[key] !== undefined}
          onChange={(event) => {
            const value = read(key, event.target.value);
            if (value !== null) change({ [key]: value });
            setTyped({ ...typed, [key]: event.target.value });
          }}
          onBlur={() => {
            const { [key]: text = "", ...others } = typed;
            if (text === "" || read(key, text) !== null) setTyped(others);
          }}
        />
      </label>
    ),
  };
  const accept = () => {
    const isWrong = ([key, text]: [string, string]) => read(key as Size, text) === null;
    if (wrong && Object.entries(typed).some(isWrong)) return;
    const before = settings.value;
    set(now);
    dialog.value = null;
    if (before.onlineCheck !== now.onlineCheck) attempt(startOrStopChecks(now.onlineCheck));
    const display = sheetDisplay(now);
    if (JSON.stringify(display) !== JSON.stringify(sheetDisplay(before))) {
      attempt(
        api.setSchematicDisplay(display).then(async () => {
          const spaces = await openSpaces();
          await Promise.all(
            spaces
              .filter((space) => space.editor === "sch")
              .map((space) => space.reload(space.selectedObjects)),
          );
        }),
      );
    }
    const looks = [
      "layerOrder",
      "maskColor",
      "finish",
      "perspective",
      "sheetGridStyle",
      "sheetGridColor",
      "sheetVisibleGrid",
    ] as const;
    if (looks.some((key) => before[key] !== now[key])) {
      attempt(openSpaces().then((spaces) => spaces.forEach((space) => space.redraw())));
    }
    if (
      before.singleLayerHide !== now.singleLayerHide ||
      before.singleLayerGray !== now.singleLayerGray ||
      before.singleLayerMono !== now.singleLayerMono
    ) {
      attempt(
        openSpaces().then((spaces) => {
          for (const space of spaces) {
            if (space.editor === "pcb" && !isSingleLayerEnabled(space.singleLayer, now)) {
              space.resetSingleLayer();
            }
          }
        }),
      );
    }
    if (
      before.language !== now.language &&
      languageNeedsRestart(now.language, language(), navigator.languages)
    ) {
      void tell(t("Language"), t("The language changes when Altidumb is started again."));
    }
  };
  const page = PAGES[at];
  return (
    <Dialog
      title={t("Preferences")}
      wide
      accept={accept}
      buttons={[
        t("OK"),
        <button key="page" type="button" onClick={() => reset(page.keys)}>
          {t("Default (Page)")}
        </button>,
        <button key="all" type="button" onClick={() => reset(PAGES.flatMap((p) => p.keys))}>
          {t("Default (All)")}
        </button>,
      ]}
    >
      <div className="preferences">
        <ul className="choices">
          {PAGES.map(({ name }, index) => (
            <li key={name} className={index === at ? "chosen" : ""} onClick={() => setAt(index)}>
              {name}
            </li>
          ))}
        </ul>
        <section>
          <h3>{page.name}</h3>
          {page.show(form)}
        </section>
      </div>
      <p className="hint">{t("Grids and units apply to documents that are opened from now on.")}</p>
    </Dialog>
  );
}
