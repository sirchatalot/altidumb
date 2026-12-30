// Edit, Smart Paste: signals as other kinds of object, and copies in rows and columns.

import { useState } from "react";
import type { Copied, PasteArray, SmartPaste } from "./api";
import { attempt, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { smartPaste } from "./tools";
import { length, parseLength } from "./units";
import { t } from "./language";

type Choices<T> = [T, string][];

const PASTE_AS: Choices<SmartPaste["pasteAs"]> = [
  ["themselves", t("Themselves")],
  ["netLabels", t("Net Labels")],
  ["ports", t("Ports")],
  ["portsAndLabels", t("Ports, Wires and Net Labels")],
  ["textStrings", t("Text Strings")],
  ["textFrame", t("Text Frame")],
];
const SORT: Choices<SmartPaste["sort"]> = [
  ["location", t("By Location")],
  ["alphaNumeric", t("Alpha-Numeric")],
];
const NAMES: Choices<SmartPaste["names"]> = [
  ["keep", t("Keep")],
  ["expandBuses", t("Expand Buses")],
  ["groupLowerFirst", t("Group Nets - Lower First")],
  ["groupHigherFirst", t("Group Nets - Higher First")],
];
const WIDTHS: Choices<SmartPaste["portWidth"]> = [
  ["default", t("Use Default Size")],
  ["widest", t("Set Width To Widest")],
  ["fit", t("Set Width To Fit")],
];
const INCREMENTS: Choices<PasteArray["increment"]> = [
  ["none", t("None")],
  ["horizontalFirst", t("Horizontal First")],
  ["verticalFirst", t("Vertical First")],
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
    attempt(smartPaste(space, how), t("Smart Paste"));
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
    <Dialog title={t("Smart Paste")} wide accept={accept}>
      <div className="smart-paste">
        <section>
          <h3>{t("Choose the objects to paste")}</h3>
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
                {t(kind)} ({names.length}){shown && `: ${shown}${names.length > 4 ? ", ..." : ""}`}
              </label>
            );
          })}
          <h3>{t("Or text, a signal on each line")}</h3>
          <textarea rows={4} value={text} onChange={(event) => setText(event.target.value)} />
        </section>
        <section>
          <h3>{t("Choose Paste Action")}</h3>
          {choice(
            t("Paste As"),
            isText && !converts ? "netLabels" : now.pasteAs,
            isText ? PASTE_AS.slice(1) : PASTE_AS,
            (pasteAs) => change({ pasteAs }),
          )}
          {choice(t("Sort Order"), now.sort, SORT, (sort) => change({ sort }), !converts && !isText)}
          {choice(t("Signal Names"), now.names, NAMES, (names) => change({ names }), !converts && !isText)}
          {choice(t("Port Width"), now.portWidth, WIDTHS, (portWidth) => change({ portWidth }), !hasPorts)}
        </section>
        <section>
          <h3>{t("Paste Array")}</h3>
          <label className="option">
            <input type="checkbox" checked={isArray} onChange={() => setIsArray(!isArray)} />
            {t("Enable Paste Array")}
          </label>
          {input(t("Columns"), grid.columns, (columns) => setGrid({ ...grid, columns }))}
          {input(t("Spacing"), spacing[0], (x) => setSpacing([x, spacing[1]]))}
          {input(t("Rows"), grid.rows, (rows) => setGrid({ ...grid, rows }))}
          {input(t("Spacing"), spacing[1], (y) => setSpacing([spacing[0], y]))}
          {choice(t("Text Increment"), increment, INCREMENTS, setIncrement, !isArray)}
          {input(t("Primary"), grid.step, (step) => setGrid({ ...grid, step }))}
          <label className="option">
            <input
              type="checkbox"
              checked={removeZeros}
              disabled={!isArray}
              onChange={() => setRemoveZeros(!removeZeros)}
            />
            {t("Remove Leading Zeroes")}
          </label>
        </section>
      </div>
    </Dialog>
  );
}
