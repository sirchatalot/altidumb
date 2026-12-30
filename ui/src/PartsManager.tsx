// Tools, Parameter Manager and Footprint Manager: all parts of a project in one table.

import { useMemo, useState, type KeyboardEvent, type MouseEvent } from "react";
import { type PartRow } from "./api";
import { attempt, change, dialog, goTo, openDocument, spaceFor } from "./app";
import { Dialog } from "./dialogs";
import { changesOf, namesOf, rowsOf, shown, type, type Row, type Typed } from "./partvalues";
import { clicked, sorted, type Sorting } from "./sorting";
import type { Space } from "./space";
import { t } from "./language";

interface Props {
  space: Space;
  sheets: [string, PartRow[]][];
  /** Names of the footprints in the project's libraries, for the Footprint Manager. */
  footprints: string[] | null;
}

/** Columns that aren't parameters, whose names come from the files. */
const OWN = new Set(["Designator", "Library Reference", "Comment", "Footprint"]);

export function PartsManager({ space, sheets, footprints }: Props) {
  const all = useMemo(() => rowsOf(sheets), [sheets]);
  const [added, setAdded] = useState<string[]>([]);
  const names = useMemo(
    () => (footprints ? ["Comment", "Footprint"] : ["Comment", ...namesOf(sheets), ...added]),
    [sheets, footprints, added],
  );
  const [typed, setTyped] = useState<Typed>(new Map());
  const [filter, setFilter] = useState("");
  const [order, setOrder] = useState<Sorting>({ column: "Designator", down: false });
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [last, setLast] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null);
  const [newName, setNewName] = useState("");
  const known = useMemo(() => new Set(footprints?.map((f) => f.toLowerCase())), [footprints]);

  const text = (row: Row, column: string) => {
    if (column === "Designator") return row.designator;
    if (column === "Library Reference") return row.libraryRef;
    return shown(row, column, typed) ?? "";
  };
  const columns = ["Designator", ...(footprints ? ["Library Reference"] : []), ...names];
  // Typing into a cell doesn't move its row away.
  const rows = useMemo(() => {
    const wanted = filter.toLowerCase().split(/\s+/).filter(Boolean);
    const has = (row: Row) => {
      const own = columns.map((c) => text(row, c)).join(" ").toLowerCase();
      return wanted.every((word) => own.includes(word));
    };
    return sorted(all.filter(has), (row) => text(row, order.column), order.down);
  }, [all, filter, order, names]);

  /** Click, Shift and click, and Ctrl and click, as in any list. */
  const choose = (row: Row, event: MouseEvent) => {
    const from = rows.findIndex((r) => r.id === last);
    const to = rows.indexOf(row);
    if (event.shiftKey && from >= 0) {
      const range = rows.slice(Math.min(from, to), Math.max(from, to) + 1);
      setChosen(new Set(range.map((r) => r.id)));
      return;
    }
    const isMore = event.ctrlKey || event.metaKey;
    // The first click of a double click, which is meant for all of them.
    if (!isMore && chosen.size > 1 && chosen.has(row.id)) return;
    const next = new Set(isMore ? chosen : []);
    if (!next.delete(row.id)) next.add(row.id);
    setChosen(next);
    setLast(row.id);
  };
  /** A value for the row, or for all chosen ones if it is among them. */
  const put = (row: Row, name: string, value: string | null) => {
    const own = chosen.has(row.id) ? rows.filter((r) => chosen.has(r.id)) : [row];
    setTyped(type(typed, own, name, value));
    setEditing(null);
  };
  const press = (event: KeyboardEvent<HTMLInputElement>, row: Row, name: string) => {
    if (event.key !== "Enter" && event.key !== "Escape") return;
    // Neither accepts nor closes the dialog.
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Enter") put(row, name, event.currentTarget.value);
    else setEditing(null);
  };
  const changes = changesOf(all, names, typed);
  const count = typed.size;
  const wrong = [...typed].some(([key, value]) => key.endsWith("\nfootprint") && !value?.trim());

  const apply = async () => {
    for (const [path, values] of changes) {
      // Opened, so that nothing changes out of sight.
      const { info } = await openDocument(path);
      const own = await spaceFor({ path, page: 0 }, info);
      await change(own, () => ({ type: "partValues", values }), false);
    }
    await goTo(space.place);
  };
  const title = footprints ? t("Footprint Manager") : t("Parameter Manager");
  const accept = () => {
    if (count === 0 || wrong) return;
    dialog.value = null;
    attempt(apply(), title);
  };
  const addColumn = () => {
    const name = newName.trim();
    if (name && !names.some((n) => n.toLowerCase() === name.toLowerCase())) setAdded([...added, name]);
    setNewName("");
  };
  const view = (row: Row, name: string) => {
    if (editing?.id === row.id && editing.name === name) {
      return (
        <input
          autoFocus
          list={name === "Footprint" ? "known-footprints" : undefined}
          aria-label={t("{name} of {designator}", { name, designator: row.designator })}
          defaultValue={shown(row, name, typed) ?? ""}
          onFocus={(event) => event.target.select()}
          onKeyDown={(event) => press(event, row, name)}
          onBlur={(event) => put(row, name, event.target.value)}
        />
      );
    }
    const value = shown(row, name, typed);
    return value === null ? <i>{t("Different")}</i> : value;
  };
  const isUnknown = (row: Row, name: string) => {
    if (name !== "Footprint" || known.size === 0) return false;
    return !known.has((shown(row, name, typed) ?? "").toLowerCase());
  };
  return (
    <Dialog title={title} wide accept={accept} buttons={[t("Change {count}", { count })]}>
      <div className="parts-tools">
        <input
          autoFocus
          aria-label={t("Filter")}
          placeholder={t("Filter")}
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
        />
        {!footprints && (
          <>
            <input
              aria-label={t("Name of a new parameter")}
              placeholder={t("New parameter")}
              value={newName}
              onChange={(event) => setNewName(event.target.value)}
            />
            <button type="button" disabled={!newName.trim()} onClick={addColumn}>
              {t("Add Column")}
            </button>
          </>
        )}
      </div>
      <div className="table parts-manager">
        <table>
          <thead>
            <tr>
              {columns.map((name) => (
                <th key={name} onClick={() => setOrder(clicked(order, name))}>
                  {OWN.has(name) ? t(name) : name}
                  {order.column === name && (order.down ? " ▾" : " ▴")}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.id} className={chosen.has(row.id) ? "chosen" : ""}>
                {columns.map((name) => {
                  const canChange = names.includes(name) && !(footprints && name === "Comment");
                  const isTyped = typed.has(`${row.id}\n${name.toLowerCase()}`);
                  return (
                    <td
                      key={name}
                      className={`${isTyped ? "typed" : ""}${isUnknown(row, name) ? " unknown" : ""}`}
                      title={isUnknown(row, name) ? t("In none of the project's libraries") : undefined}
                      onClick={(event) => !editing && choose(row, event)}
                      onDoubleClick={() => {
                        if (!canChange) return;
                        if (!chosen.has(row.id)) setChosen(new Set([row.id]));
                        setEditing({ id: row.id, name });
                      }}
                    >
                      {canChange ? view(row, name) : text(row, name)}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {footprints && (
        <datalist id="known-footprints">
          {footprints.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>
      )}
      <p className={wrong ? "wrong" : "hint"}>
        {wrong
          ? t("A footprint needs a name")
          : t("{rows} of {all} parts. Double-click a cell to change it. If several rows are chosen, all of them change.", { rows: rows.length, all: all.length })}
      </p>
    </Dialog>
  );
}
