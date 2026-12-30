import { Fragment, useEffect, useMemo, useState } from "react";
import { api, type Listed, type Listing } from "../api";
import { active, attempt, change, nameListPanel } from "../app";
import { colorNumber, keyOf, sorted, type Sorting } from "../sorting";
import type { Space } from "../space";
import { ValueEditor, ValueView } from "./PropertiesPanel";
import { SortHeader } from "./SortHeader";
import { t, told } from "../language";

const KIND = "Object Kind";

/** SCH List, SCHLIB List, PCB List and PCBLIB List: the objects of a page as a table that can be changed. */
export function ListPanel() {
  const space = active.use();
  useEffect(() => nameListPanel(active.value), [space]);
  if (!space) return <p className="panel empty">{t("No document is open")}</p>;
  return <List key={`${space.place.path}:${space.place.page}`} space={space} />;
}

/** What all of some objects have, in the order of the first. */
function columnsOf(objects: Listed[]): string[] {
  const [first, ...others] = objects;
  if (!first) return [];
  const has = others.map((o) => new Set(o.rows.map((row) => row.name)));
  const names = first.rows.map((row) => row.name);
  return names.filter((name) => has.every((own) => own.has(name)));
}

function List({ space }: { space: Space }) {
  const version = space.version.use();
  const units = space.units.use();
  const selection = space.selection.use();
  const [listing, setListing] = useState<Listing>({ total: 0, objects: [] });
  const [mode, setMode] = useState<"Edit" | "View">("Edit");
  const [which, setWhich] = useState<"all" | "selected">("all");
  const [kind, setKind] = useState("");
  const [sorting, setSorting] = useState<Sorting>({ column: KIND, down: false });
  const chosen = which === "selected" ? space.selectedObjects.join() : "";
  useEffect(() => {
    let isCurrent = true;
    const load = async () => {
      const wanted = which === "selected" ? [...space.selectedObjects] : null;
      const found = await api.listObjects(space.place, wanted);
      if (isCurrent) setListing(found);
    };
    void attempt(load());
    return () => {
      isCurrent = false;
    };
  }, [space, version, which, chosen, selection === null]);
  const kinds = useMemo(
    () => sorted([...new Set(listing.objects.map((o) => o.kind))], (name) => name),
    [listing],
  );
  const shownKind = kinds.includes(kind) ? kind : "";
  const objects = listing.objects.filter((o) => !shownKind || o.kind === shownKind);
  const columns = columnsOf(objects);
  const value = (object: Listed, name: string) => object.rows.find((row) => row.name === name)!;
  const isKnown = columns.includes(sorting.column);
  const rows = sorted(
    objects,
    (object) => (isKnown ? keyOf(value(object, sorting.column).value) : object.kind),
    sorting.down,
  );
  const selected = new Set(space.selectedObjects);
  const select = (object: number, add: boolean) => {
    const others = add ? space.selectedObjects.filter((o) => o !== object) : [];
    const isOff = add && selected.has(object);
    void attempt(space.select(isOff ? others : [...others, object]));
  };
  const from = {
    schematic: t("from current document include"),
    board: t("from current document include"),
    symbolLibrary: t("from current component include"),
    footprintLibrary: t("from current component include"),
  }[space.kind as string];
  return (
    <div className="panel objects">
      <p className="sentence">
        <select value={mode} aria-label={t("Mode")} onChange={(e) => setMode(e.target.value as "Edit" | "View")}>
          <option value="Edit">{t("Edit")}</option>
          <option value="View">{t("View")}</option>
        </select>{" "}
        <select
          value={which}
          aria-label={t("Objects")}
          onChange={(e) => setWhich(e.target.value as "all" | "selected")}
        >
          <option value="all">{t("all objects")}</option>
          <option value="selected">{t("selected objects")}</option>
        </select>{" "}
        {from ?? t("from current document include")}{" "}
        <select value={shownKind} aria-label={t("Kinds")} onChange={(e) => setKind(e.target.value)}>
          <option value="">{t("all types of objects")}</option>
          {kinds.map((name) => (
            <option key={name} value={name}>
              {t("only {name}", { name: t(name) })}
            </option>
          ))}
        </select>
      </p>
      <div className="rows">
        <table>
          <thead>
            <tr>
              {[KIND, ...columns].map((column) => (
                <SortHeader key={column} column={column} label={told(column)} sorting={sorting} sort={setSorting} />
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((object) => (
              <tr
                key={object.object}
                className={selected.has(object.object) ? "chosen" : ""}
                onClick={(event) => {
                  // A click into a value is for changing that.
                  const isField = (event.target as Element).closest("input, select, textarea, button");
                  if (!isField) select(object.object, event.ctrlKey || event.metaKey);
                }}
              >
                <td>{t(object.kind)}</td>
                {columns.map((column) => {
                  const row = value(object, column);
                  const canEdit = mode === "Edit" && space.editable && row.field;
                  const { record, key } = row.field ?? { record: null, key: "" };
                  const objects = [object.object];
                  return (
                    <td key={column} className={row.value.type}>
                      {canEdit ? (
                        <ValueEditor
                          row={row}
                          name={told(column)}
                          space={space}
                          units={units}
                          set={(value) =>
                            attempt(change(space, () => ({ type: "set", objects, record, key, value })))
                          }
                        />
                      ) : (
                        <ValueView value={row.value} space={space} units={units} name={row.name} choices={row.field?.choices} />
                      )}
                      {row.value.type === "color" && <span>{colorNumber(row.value.value)}</span>}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="hint">
        {t("{rows} of {total} objects", { rows: rows.length, total: listing.total })}
        {listing.objects.length < listing.total && (
          <Fragment>{t(". Select fewer to see all of them.")}</Fragment>
        )}
      </p>
    </div>
  );
}
