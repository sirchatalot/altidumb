// Tools, Preferences. The pages and names are Altium's, as far as we have what they are about.

import { useState, type ReactNode } from "react";
import { active, attempt, dialog, openSpaces } from "./app";
import { Dialog } from "./dialogs";
import { CURSORS, DEFAULTS, set, settings, type Settings } from "./settings";
import { CONFLICTS } from "./tools";
import { length, parseLength, type Units } from "./units";
import { watch } from "./violations";

type Flag = { [K in keyof Settings]: Settings[K] extends boolean ? K : never }[keyof Settings];

/** Lengths, and an angle. */
type Size = "sheetSnap" | "boardSnap" | "rotationStep";

interface Form {
  flag: (key: Flag, label: string) => ReactNode;
  choice: <K extends "conflicts" | "units" | "cursor">(
    key: K,
    label: string,
    choices: [Settings[K], string][],
  ) => ReactNode;
  size: (key: Size, label: string) => ReactNode;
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

const PAGES: PageOf[] = [
  {
    name: "System - General",
    keys: ["leftRightSelection", "clickClears", "units"],
    show: ({ flag, choice }) => (
      <>
        {flag("leftRightSelection", "Use Left/Right Selection")}
        {flag("clickClears", "Click Clears Selection")}
        {choice("units", "Units of documents", UNITS)}
      </>
    ),
  },
  {
    name: "Schematic - Grids",
    keys: ["sheetSnap"],
    show: ({ size }) => size("sheetSnap", "Snap Grid"),
  },
  {
    name: "PCB Editor - General",
    keys: ["onlineCheck", "snapToCenter", "protectLocked", "rotationStep", "cursor", "boardSnap"],
    show: ({ flag, choice, size }) => (
      <>
        {flag("onlineCheck", "Online DRC")}
        {flag("snapToCenter", "Snap To Center")}
        {flag("protectLocked", "Protect Locked Objects")}
        {size("rotationStep", "Rotation Step")}
        {choice("cursor", "Cursor Type", CURSORS)}
        {size("boardSnap", "Snap Grid")}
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
  const [at, setAt] = useState(isBoard ? 2 : 0);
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
