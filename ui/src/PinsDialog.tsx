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

/** A row keeps its number when the table is sorted. */
type Row = PinEntry & { id: number };

type TextKey = "designator" | "name" | "description";
type FlagKey = "showDesignator" | "showName" | "hidden";

const COLUMNS: [string, (pin: Row) => Key][] = [
  ["Designator", (pin) => pin.designator],
  ["Name", (pin) => pin.name],
  ["Description", (pin) => pin.description],
  ["Type", (pin) => ELECTRICAL[pin.electrical]],
  ["Owner", (pin) => pin.part],
  ["Show", (pin) => Number(!pin.hidden)],
  ["Number", (pin) => Number(pin.showDesignator)],
  ["Name ", (pin) => Number(pin.showName)],
  ["Pin Length", (pin) => pin.length],
];

export function PinsDialog({ space, pins, parts }: { space: Space; pins: PinEntry[]; parts: number }) {
  const units = space.units.use();
  const [rows, setRows] = useState<Row[]>(() => numbered(pins));
  const [order, setOrder] = useState<Sorting>({ column: "Designator", down: false });
  const [chosen, setChosen] = useState<number | null>(null);
  const [wrong, setWrong] = useState<ReadonlySet<number>>(new Set());
  const [note, setNote] = useState("");
  const by = COLUMNS.find(([name]) => name === order.column)![1];
  /** Sorted only when a header is clicked, so that rows don't jump away while somebody types. */
  const sort = (column: string) => {
    const next = clicked(order, column);
    setOrder(next);
    setRows(sorted(rows, COLUMNS.find(([name]) => name === column)![1], next.down));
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
    setNote(`${changed} pins changed, ${added} added`);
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
        aria-label={`${label} of pin ${row.designator}`}
        value={row[key]}
        onChange={(event) => set(row.id, { [key]: event.target.value })}
      />
    </td>
  );
  const flag = (row: Row, key: FlagKey, label: string, inverted = false) => (
    <td className="flag">
      <input
        type="checkbox"
        aria-label={`${label} of pin ${row.designator}`}
        checked={row[key] !== inverted}
        onChange={(event) => set(row.id, { [key]: event.target.checked !== inverted })}
      />
    </td>
  );
  const twice = repeated(rows);
  return (
    <Dialog
      title="Component Pin Editor"
      wide
      accept={accept}
      buttons={[
        "OK",
        <button key="add" type="button" onClick={add}>
          Add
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
          Remove
        </button>,
      ]}
    >
      <div className="table pins" onPaste={paste}>
        <table>
          <thead>
            <tr>
              {COLUMNS.map(([name]) => (
                <th
                  key={name}
                  onClick={() => sort(name)}
                  aria-sort={order.column === name ? (order.down ? "descending" : "ascending") : undefined}
                >
                  {name}
                  {order.column === name && (order.down ? " ▾" : " ▴")}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.id} className={row.id === chosen ? "chosen" : ""} onFocus={() => setChosen(row.id)}>
                {text(row, "designator", "Designator")}
                {text(row, "name", "Name")}
                {text(row, "description", "Description")}
                <td>
                  <select
                    aria-label={`Type of pin ${row.designator}`}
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
                    aria-label={`Part of pin ${row.designator}`}
                    value={row.part}
                    onChange={(event) => set(row.id, { part: Number(event.target.value) })}
                  >
                    {Array.from({ length: parts + 1 }, (_, part) => (
                      <option key={part} value={part}>
                        {part === 0 ? "Zero (all parts)" : `Part ${part}`}
                      </option>
                    ))}
                  </select>
                </td>
                {flag(row, "hidden", "Visibility", true)}
                {flag(row, "showDesignator", "Number shown")}
                {flag(row, "showName", "Name shown")}
                <td>
                  <input
                    aria-label={`Length of pin ${row.designator}`}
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
          Several pins are called {twice.slice(0, 8).join(", ")}
          {twice.length > 8 && ", ..."}
        </p>
      )}
      <p className="hint">
        {note || `${rows.length} pins. A table that you paste changes pins with the same designators, and adds the others.`}
      </p>
    </Dialog>
  );
}
