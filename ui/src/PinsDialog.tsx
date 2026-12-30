// The Component Pin Editor: all pins of a symbol in a table.

import { useState, type ClipboardEvent } from "react";
import { type PinEntry } from "./api";
import { attempt, change, dialog } from "./app";
import { Dialog } from "./dialogs";
import { merged, numbered, repeated } from "./pintable";
import { ELECTRICAL, pinsFrom } from "./pins";
import { clicked, sorted, type Key, type Sorting } from "./sorting";
import type { Space } from "./space";
import { length, parseLength } from "./units";
import { t } from "./language";

/** A row keeps its number when the table is sorted. */
type Row = PinEntry & { id: number };

type TextKey = "designator" | "name" | "description";
type FlagKey = "showDesignator" | "showName" | "hidden";

const COLUMNS: [id: string, name: string, key: (pin: Row) => Key][] = [
  ["designator", t("Designator"), (pin) => pin.designator],
  ["name", t("Name"), (pin) => pin.name],
  ["description", t("Description"), (pin) => pin.description],
  ["type", t("Type"), (pin) => ELECTRICAL[pin.electrical]],
  ["owner", t("Owner"), (pin) => pin.part],
  ["show", t("Show"), (pin) => Number(!pin.hidden)],
  ["number", t("Number"), (pin) => Number(pin.showDesignator)],
  ["nameShown", t("Name"), (pin) => Number(pin.showName)],
  ["length", t("Pin Length"), (pin) => pin.length],
];

export function PinsDialog({ space, pins, parts }: { space: Space; pins: PinEntry[]; parts: number }) {
  const units = space.units.use();
  const [rows, setRows] = useState<Row[]>(() => numbered(pins));
  const [order, setOrder] = useState<Sorting>({ column: "designator", down: false });
  const [chosen, setChosen] = useState<number | null>(null);
  const [wrong, setWrong] = useState<ReadonlySet<number>>(new Set());
  const [note, setNote] = useState("");
  const by = COLUMNS.find(([name]) => name === order.column)![2];
  /** Sorted only when a header is clicked, so that rows don't jump away while somebody types. */
  const sort = (column: string) => {
    const next = clicked(order, column);
    setOrder(next);
    setRows(sorted(rows, COLUMNS.find(([name]) => name === column)![2], next.down));
  };
  const [isFirst, setFirst] = useState(true);
  if (isFirst) {
    setFirst(false);
    setRows(sorted(rows, by));
  }

  const set = (id: number, changed: Partial<PinEntry>) =>
    setRows(rows.map((row) => (row.id === id ? { ...row, ...changed } : row)));
  const add = () => {
    const last = rows.at(-1);
    const number = Math.max(0, ...rows.map((row) => Number(row.designator) || 0)) + 1;
    const id = Math.max(0, ...rows.map((row) => row.id)) + 1;
    const pin: Row = {
      id,
      record: null,
      part: last?.part ?? 1,
      designator: String(number),
      name: String(number),
      description: "",
      electrical: 4,
      hidden: false,
      showDesignator: true,
      showName: true,
      length: last?.length ?? 200,
    };
    setRows([...rows, pin]);
    setChosen(id);
  };
  /** A table that is pasted changes the pins with the same designators, and adds the others. */
  const paste = (event: ClipboardEvent) => {
    const text = event.clipboardData.getData("text");
    if (!/[\t\n]/.test(text.trim())) return;
    event.preventDefault();
    const [table, changed, added] = merged(rows, pinsFrom(text));
    setRows(table);
    setNote(t("{changed} pins changed, {added} added", { changed, added }));
  };
  const accept = () => {
    if (wrong.size > 0) return;
    dialog.value = null;
    // In the order they had, with new ones last.
    const table = sorted(rows, (row) => row.id).map(({ id: _, ...pin }) => pin);
    attempt(change(space, () => ({ type: "pins", pins: table })));
  };

  const text = (row: Row, key: TextKey, label: string) => (
    <td>
      <input
        aria-label={t("{label} of pin {designator}", { label, designator: row.designator })}
        value={row[key]}
        onChange={(event) => set(row.id, { [key]: event.target.value })}
      />
    </td>
  );
  const flag = (row: Row, key: FlagKey, label: string, inverted = false) => (
    <td className="flag">
      <input
        type="checkbox"
        aria-label={t("{label} of pin {designator}", { label, designator: row.designator })}
        checked={row[key] !== inverted}
        onChange={(event) => set(row.id, { [key]: event.target.checked !== inverted })}
      />
    </td>
  );
  const twice = repeated(rows);
  return (
    <Dialog
      title={t("Component Pin Editor")}
      wide
      accept={accept}
      buttons={[
        t("OK"),
        <button key="add" type="button" onClick={add}>
          {t("Add")}
        </button>,
        <button
          key="remove"
          type="button"
          disabled={chosen === null}
          onClick={() => {
            setRows(rows.filter((row) => row.id !== chosen));
            setWrong(new Set([...wrong].filter((id) => id !== chosen)));
            setChosen(null);
          }}
        >
          {t("Remove")}
        </button>,
      ]}
    >
      <div className="table pins" onPaste={paste}>
        <table>
          <thead>
            <tr>
              {COLUMNS.map(([id, name]) => (
                <th
                  key={id}
                  onClick={() => sort(id)}
                  aria-sort={order.column === id ? (order.down ? "descending" : "ascending") : undefined}
                >
                  {name}
                  {order.column === id && (order.down ? " ▾" : " ▴")}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.id} className={row.id === chosen ? "chosen" : ""} onFocus={() => setChosen(row.id)}>
                {text(row, "designator", t("Designator"))}
                {text(row, "name", t("Name"))}
                {text(row, "description", t("Description"))}
                <td>
                  <select
                    aria-label={t("Type of pin {designator}", { designator: row.designator })}
                    value={row.electrical}
                    onChange={(event) => set(row.id, { electrical: Number(event.target.value) })}
                  >
                    {ELECTRICAL.map((name, number) => (
                      <option key={name} value={number}>
                        {name}
                      </option>
                    ))}
                  </select>
                </td>
                <td>
                  <select
                    aria-label={t("Part of pin {designator}", { designator: row.designator })}
                    value={row.part}
                    onChange={(event) => set(row.id, { part: Number(event.target.value) })}
                  >
                    {Array.from({ length: parts + 1 }, (_, part) => (
                      <option key={part} value={part}>
                        {part === 0 ? t("Zero (all parts)") : t("Part {part}", { part })}
                      </option>
                    ))}
                  </select>
                </td>
                {flag(row, "hidden", t("Visibility"), true)}
                {flag(row, "showDesignator", t("Number shown"))}
                {flag(row, "showName", t("Name shown"))}
                <td>
                  <input
                    aria-label={t("Length of pin {designator}", { designator: row.designator })}
                    aria-invalid={wrong.has(row.id)}
                    defaultValue={length(row.length, units)}
                    onChange={(event) => {
                      const mils = parseLength(event.target.value, units);
                      const isWrong = mils === null || mils < 0;
                      const others = [...wrong].filter((id) => id !== row.id);
                      setWrong(new Set(isWrong ? [...others, row.id] : others));
                      if (!isWrong) set(row.id, { length: mils });
                    }}
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {twice.length > 0 && (
        <p className="wrong">
          {t("Several pins are called {names}", { names: twice.slice(0, 8).join(", ") + (twice.length > 8 ? ", ..." : "") })}
        </p>
      )}
      <p className="hint">
        {note || t("{count} pins. A table that you paste changes pins with the same designators, and adds the others.", { count: rows.length })}
      </p>
    </Dialog>
  );
}
