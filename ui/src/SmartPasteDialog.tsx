// Edit, Smart Paste: signals as other kinds of object, and copies in rows and columns.

import { useState } from "react";
import type { Copied, PasteArray, SmartPaste } from "./api";
import { attempt, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { smartPaste } from "./tools";
import { length, parseLength } from "./units";

type Choices<T> = [T, string][];

const PASTE_AS: Choices<SmartPaste["pasteAs"]> = [
  ["themselves", "Themselves"],
  ["netLabels", "Net Labels"],
  ["ports", "Ports"],
  ["portsAndLabels", "Ports, Wires and Net Labels"],
  ["textStrings", "Text Strings"],
  ["textFrame", "Text Frame"],
];
const SORT: Choices<SmartPaste["sort"]> = [
  ["location", "By Location"],
  ["alphaNumeric", "Alpha-Numeric"],
];
const NAMES: Choices<SmartPaste["names"]> = [
  ["keep", "Keep"],
  ["expandBuses", "Expand Buses"],
  ["groupLowerFirst", "Group Nets - Lower First"],
  ["groupHigherFirst", "Group Nets - Higher First"],
];
const WIDTHS: Choices<SmartPaste["portWidth"]> = [
  ["default", "Use Default Size"],
  ["widest", "Set Width To Widest"],
  ["fit", "Set Width To Fit"],
];
const INCREMENTS: Choices<PasteArray["increment"]> = [
  ["none", "None"],
  ["horizontalFirst", "Horizontal First"],
  ["verticalFirst", "Vertical First"],
];

export function SmartPasteDialog({ space, copied }: { space: Space; copied: Copied[] }) {
  const units = space.units.value;
  const kinds = [...new Set(copied.map((c) => c.kind))];
  const signals = new Set(copied.filter((c) => c.is_signal).map((c) => c.kind));
  const [chosen, setChosen] = useState(kinds);
  const [text, setText] = useState("");
  const [now, setNow] = useState<Omit<SmartPaste, "kinds" | "lines" | "array">>({
    pasteAs: kinds.length > 0 ? "themselves" : "netLabels",
    sort: "location",
    names: "keep",
    portWidth: "default",
    wireLength: 300,
  });
  const [isArray, setIsArray] = useState(false);
  const [grid, setGrid] = useState({ columns: "2", rows: "1", step: "1" });
  const [spacing, setSpacing] = useState([length(1000, units), length(-1000, units)]);
  const [increment, setIncrement] = useState<PasteArray["increment"]>("none");
  const [removeZeros, setRemoveZeros] = useState(false);

  const lines = text.split("\n").filter((line) => line.trim() !== "");
  const isText = lines.length > 0;
  const change = (changed: Partial<typeof now>) => setNow({ ...now, ...changed });
  const converts = now.pasteAs !== "themselves";
  const hasPorts = now.pasteAs === "ports" || now.pasteAs === "portsAndLabels";

  const accept = () => {
    const [x, y] = spacing.map((s) => parseLength(s, units));
    const [columns, rows, step] = [grid.columns, grid.rows, grid.step].map(Number);
    if (![columns, rows, step].every(Number.isInteger) || columns < 1 || rows < 1) return;
    if (x === null || y === null) return;
    const array = isArray ? { columns, rows, spacing: [x, y], increment, step, removeZeros } : null;
    const how = { ...now, kinds: chosen, lines, array } as SmartPaste;
    dialog.value = null;
    attempt(smartPaste(space, how), "Smart Paste");
  };
  const choice = <T extends string>(
    label: string,
    value: T,
    choices: Choices<T>,
    set: (value: T) => void,
    disabled = false,
  ) => (
    <label>
      {label}
      <select value={value} disabled={disabled} onChange={(e) => set(e.target.value as T)}>
        {choices.map(([key, name]) => (
          <option key={key} value={key}>
            {name}
          </option>
        ))}
      </select>
    </label>
  );
  const input = (label: string, value: string, set: (value: string) => void) => (
    <label>
      {label}
      <input value={value} disabled={!isArray} onChange={(event) => set(event.target.value)} />
    </label>
  );
  return (
    <Dialog title="Smart Paste" wide accept={accept}>
      <div className="smart-paste">
        <section>
          <h3>Choose the objects to paste</h3>
          {kinds.map((kind) => {
            const names = copied.filter((c) => c.kind === kind).map((c) => c.name);
            const shown = names.filter(Boolean).slice(0, 4).join(", ");
            return (
              <label className="option" key={kind}>
                <input
                  type="checkbox"
                  checked={chosen.includes(kind)}
                  disabled={isText || (converts && !signals.has(kind))}
                  onChange={(event) =>
                    setChosen(event.target.checked ? [...chosen, kind] : chosen.filter((k) => k !== kind))
                  }
                />
                {kind} ({names.length}){shown && `: ${shown}${names.length > 4 ? ", ..." : ""}`}
              </label>
            );
          })}
          <h3>Or text, a signal on each line</h3>
          <textarea rows={4} value={text} onChange={(event) => setText(event.target.value)} />
        </section>
        <section>
          <h3>Choose Paste Action</h3>
          {choice(
            "Paste As",
            isText && !converts ? "netLabels" : now.pasteAs,
            isText ? PASTE_AS.slice(1) : PASTE_AS,
            (pasteAs) => change({ pasteAs }),
          )}
          {choice("Sort Order", now.sort, SORT, (sort) => change({ sort }), !converts && !isText)}
          {choice("Signal Names", now.names, NAMES, (names) => change({ names }), !converts && !isText)}
          {choice("Port Width", now.portWidth, WIDTHS, (portWidth) => change({ portWidth }), !hasPorts)}
        </section>
        <section>
          <h3>Paste Array</h3>
          <label className="option">
            <input type="checkbox" checked={isArray} onChange={() => setIsArray(!isArray)} />
            Enable Paste Array
          </label>
          {input("Columns", grid.columns, (columns) => setGrid({ ...grid, columns }))}
          {input("Spacing", spacing[0], (x) => setSpacing([x, spacing[1]]))}
          {input("Rows", grid.rows, (rows) => setGrid({ ...grid, rows }))}
          {input("Spacing", spacing[1], (y) => setSpacing([spacing[0], y]))}
          {choice("Text Increment", increment, INCREMENTS, setIncrement, !isArray)}
          {input("Primary", grid.step, (step) => setGrid({ ...grid, step }))}
          <label className="option">
            <input
              type="checkbox"
              checked={removeZeros}
              disabled={!isArray}
              onChange={() => setRemoveZeros(!removeZeros)}
            />
            Remove Leading Zeroes
          </label>
        </section>
      </div>
    </Dialog>
  );
}
