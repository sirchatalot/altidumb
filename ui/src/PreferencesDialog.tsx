// Tools, Preferences. The pages and names are Altium's, as far as we have what they are about.

import { FINISHES, MASK_COLORS } from "./looks";
import { useState, type ReactNode } from "react";
import { active, attempt, dialog, openSpaces } from "./app";
import { Dialog } from "./dialogs";
import { LAYER_KINDS, moved, type LayerKind } from "./layerorder";
import { CURSORS, DEFAULTS, set, settings, type Settings } from "./settings";
import { CONFLICTS } from "./tools";
import { length, parseLength, type Units } from "./units";
import { watch } from "./violations";
import { clashes, has, KEYS, toggled, WHEEL } from "./wheel";

type Flag = { [K in keyof Settings]: Settings[K] extends boolean ? K : never }[keyof Settings];

/** Lengths, and an angle. */
type Size = "sheetSnap" | "boardSnap" | "rotationStep";

interface Form {
  flag: (key: Flag, label: string) => ReactNode;
  choice: <K extends "conflicts" | "units" | "cursor" | "maskColor" | "finish">(
    key: K,
    label: string,
    choices: [Settings[K], string][],
  ) => ReactNode;
  size: (key: Size, label: string) => ReactNode;
  now: Settings;
  change: (changed: Partial<Settings>) => void;
}

const UNITS: [Settings["units"], string][] = [
  ["document", "As in the document"],
  ["mil", "Mils"],
  ["mm", "Millimeters"],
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
            <th rowSpan={2}>Action</th>
            <th colSpan={4}>Button Configuration</th>
          </tr>
          <tr>
            <th>Ctrl</th>
            <th>Shift</th>
            <th>Alt</th>
            <th>Mouse</th>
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
              <td>{click ? "Wheel Click" : "Wheel"}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {both.map(([a, b]) => (
        <p key={a + b} className="wrong">
          {a} and {b} have the same keys, so only the first works.
        </p>
      ))}
      <p className="hint">Command works like Ctrl. Changing the channel has no effect yet.</p>
    </>
  );
}

function LayerDrawingOrder({ now, change }: Pick<Form, "now" | "change">) {
  const [chosen, setChosen] = useState<LayerKind>("current");
  const kinds = now.layerOrder.split(",") as LayerKind[];
  const move = (by: -1 | 1) => change({ layerOrder: moved(now.layerOrder, chosen, by) });
  return (
    <>
      <p>Layer Drawing Order</p>
      <ul className="choices" aria-label="Layer Drawing Order">
        {kinds.map((kind) => (
          <li key={kind} className={kind === chosen ? "chosen" : ""} onClick={() => setChosen(kind)}>
            {LAYER_KINDS[kind]}
          </li>
        ))}
      </ul>
      <p>
        <button type="button" disabled={kinds[0] === chosen} onClick={() => move(-1)}>
          Promote
        </button>{" "}
        <button type="button" disabled={kinds.at(-1) === chosen} onClick={() => move(1)}>
          Demote
        </button>
      </p>
      <p className="hint">What is further up in the list is drawn over the rest.</p>
    </>
  );
}

const PAGES: PageOf[] = [
  {
    name: "System - General",
    keys: ["leftRightSelection", "clickClears", "units", "sounds"],
    show: ({ flag, choice }) => (
      <>
        {flag("leftRightSelection", "Use Left/Right Selection")}
        {flag("clickClears", "Click Clears Selection")}
        {choice("units", "Units of documents", UNITS)}
        {/* Not in Altium. */}
        {flag("sounds", "Sound effects while routing")}
      </>
    ),
  },
  {
    name: "System - Mouse Wheel Configuration",
    keys: [...WHEEL.map((action) => action.key), "trackpad", "pinch", "pinchSpeed"],
    show: ({ flag, now, change }) => (
      <>
        <WheelTable now={now} change={change} />
        {flag("trackpad", "Two fingers on a trackpad scroll, whatever the wheel does")}
        {flag("pinch", "Pinching on a trackpad zooms")}
        <label>
          Pinch Zoom Speed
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
    name: "Schematic - Graphical Editing",
    keys: ["sheetNetColors"],
    show: ({ flag }) => flag("sheetNetColors", "Net Color Override"),
  },
  {
    name: "Schematic - Grids",
    keys: ["sheetSnap"],
    show: ({ size }) => size("sheetSnap", "Snap Grid"),
  },
  {
    name: "PCB Editor - General",
    keys: ["onlineCheck", "snapToCenter", "repour", "protectLocked", "rotationStep", "cursor", "boardSnap"],
    show: ({ flag, choice, size }) => (
      <>
        {flag("onlineCheck", "Online DRC")}
        {flag("snapToCenter", "Snap To Center")}
        {flag("repour", "Repour Polygons After Modification")}
        {flag("protectLocked", "Protect Locked Objects")}
        {size("rotationStep", "Rotation Step")}
        {choice("cursor", "Cursor Type", CURSORS)}
        {size("boardSnap", "Snap Grid")}
      </>
    ),
  },
  {
    name: "PCB Editor - Board Insight Display",
    keys: ["liveHighlight", "liveWithShift", "liveOutline"],
    show: ({ flag, now, change }) => (
      <>
        <p>Live Highlighting</p>
        {flag("liveHighlight", "Enabled")}
        {flag("liveWithShift", "Live Highlighting only when Shift Key Down")}
        <label>
          Outline Strength
          <input
            type="range"
            min={1}
            max={5}
            value={now.liveOutline}
            onChange={(event) => change({ liveOutline: Number(event.target.value) })}
          />
        </label>
        <p className="hint">The net under the pointer lights up. Hold Shift to light up poured copper as well.</p>
      </>
    ),
  },
  {
    name: "PCB Editor - Display",
    keys: ["layerOrder"],
    show: ({ now, change }) => <LayerDrawingOrder now={now} change={change} />,
  },
  {
    name: "PCB Editor - 3D View",
    keys: ["maskColor", "finish", "perspective"],
    show: ({ choice, flag }) => (
      <>
        {choice("maskColor", "Solder Mask", MASK_COLORS)}
        {choice("finish", "Surface Finish", FINISHES)}
        {flag("perspective", "Perspective Projection")}
      </>
    ),
  },
  {
    name: "PCB Editor - Interactive Routing",
    keys: ["conflicts", "removeLoops", "pickUpWidth"],
    show: ({ flag, choice }) => (
      <>
        {choice(
          "conflicts",
          "Routing Conflict Resolution",
          Object.entries(CONFLICTS) as [Settings["conflicts"], string][],
        )}
        {flag("removeLoops", "Automatically Remove Loops")}
        {flag("pickUpWidth", "Pickup Track Width From Existing Routes")}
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
    isBoard ? PAGES.findIndex((p) => p.name === "PCB Editor - General") : 0,
  );
  // What was typed, until it is a length.
  const [typed, setTyped] = useState<Partial<Record<keyof Settings, string>>>({});
  const change = (changed: Partial<Settings>) => setNow({ ...now, ...changed });
  const reset = (keys: (keyof Settings)[]) => {
    change(Object.fromEntries(keys.map((key) => [key, DEFAULTS[key]])));
    setTyped({});
  };
  const wrong = Object.keys(typed).length > 0;

  /** What was typed for a length or an angle, or null if it makes no sense. */
  const read = (key: Size, text: string): number | null => {
    if (key !== "rotationStep") {
      const mils = parseLength(text, units);
      return mils !== null && mils > 0 ? mils : null;
    }
    // Altium's own limits.
    const degrees = Number(text);
    return degrees >= 0.001 && degrees <= 360 ? degrees : null;
  };

  const form: Form = {
    now,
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
          value={typed[key] ?? (key === "rotationStep" ? String(now[key]) : length(now[key], units))}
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
    const looks = ["layerOrder", "maskColor", "finish", "perspective"] as const;
    if (looks.some((key) => before[key] !== now[key])) {
      attempt(openSpaces().then((spaces) => spaces.forEach((space) => space.redraw())));
    }
  };
  const page = PAGES[at];
  return (
    <Dialog
      title="Preferences"
      wide
      accept={accept}
      buttons={[
        "OK",
        <button key="page" type="button" onClick={() => reset(page.keys)}>
          Default (Page)
        </button>,
        <button key="all" type="button" onClick={() => reset(PAGES.flatMap((p) => p.keys))}>
          Default (All)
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
      <p className="hint">Grids and units apply to documents that are opened from now on.</p>
    </Dialog>
  );
}
