import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, type Listed, type Listing, type Row, type Value } from "../api";
import { active, attempt, change, dialog, nameListPanel } from "../app";
import { Dialog } from "../dialogs";
import { menuLabel, plural, t, told } from "../language";
import { isTyping, openAt } from "../menu";
import {
  KIND, allRows, available, cell, dragRows, editCell, editTargets, forEditing, moveInList,
  pageOf, selectRows, sortedRows, visible, type Display, type Drag, type Layout,
} from "../objectList";
import { colorNumber, sorted, type Sorting } from "../sorting";
import type { Space } from "../space";
import { ValueEditor, ValueView } from "./PropertiesPanel";
import { SortHeader } from "./SortHeader";

/** SCH List, SCHLIB List, PCB List and PCBLIB List. */
export function ListPanel() {
  const space = active.use();
  useEffect(() => nameListPanel(active.value), [space]);
  if (!space) return <p className="panel empty">{t("No document is open")}</p>;
  return <List key={`${space.place.path}:${space.place.page}`} space={space} />;
}

const empty: Listing = { columns: [], objects: [] };
const byKind: Sorting = { column: KIND, down: false };

interface Editing {
  object: Listed;
  row: Row;
  targets: Listed[];
}

function List({ space }: { space: Space }) {
  const version = space.version.use();
  const units = space.units.use();
  space.selection.use();
  const [loaded, setLoaded] = useState<{ version: number; table: Listing }>();
  const [mode, setMode] = useState("Edit");
  const [which, setWhich] = useState("all");
  const [kind, setKind] = useState("");
  const [layout, setLayout] = useState<Layout>(new Map());
  const [sorting, setSorting] = useState(byKind);
  const [page, setPage] = useState(0);
  const [editing, setEditing] = useState<Editing | null>(null);
  const anchor = useRef<number | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const [focus, setFocus] = useState<{ index: number; column: number } | null>(null);
  const drag = useRef<(Drag & { to: number; moved: boolean }) | null>(null);
  const [preview, setPreview] = useState<Set<number> | null>(null);
  useLayoutEffect(() => {
    if (!focus) return;
    const body = list.current?.querySelector("tbody");
    const target = body?.rows[focus.index]?.cells[focus.column];
    target?.focus({ preventScroll: true });
    target?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [focus]);
  useEffect(() => {
    let current = true;
    drag.current = null;
    setPreview(null);
    anchor.current = null;
    setEditing(null);
    void attempt(api.listObjects(space.place, null).then((table) => {
      if (current) setLoaded({ version, table });
    }));
    return () => { current = false; };
  }, [space, version]);
  // Object numbers from a previous page must never be used for editing.
  const table = loaded?.version === version ? loaded.table : empty;
  const selected = useMemo(() => new Set(space.selectedObjects), [space.selectedObjects]);
  const filter = which === "selected" ? selected : null;
  const objects = useMemo(() => filter
    ? table.objects.filter((o) => filter.has(o.object))
    : table.objects, [table, filter]);
  const kinds = useMemo(
    () => sorted([...new Set(objects.map((o) => o.kind))], (name) => name),
    [objects],
  );
  const shownKind = kinds.includes(kind) ? kind : "";
  const matches = useMemo(() => shownKind
    ? objects.filter((o) => o.kind === shownKind)
    : objects, [objects, shownKind]);
  const names = useMemo(() => available(table, matches), [table, matches]);
  const columns = useMemo(() => visible(names, layout), [names, layout]);
  const order = sorting.column === KIND || columns.includes(sorting.column) ? sorting : byKind;
  const rows = useMemo(() => sortedRows(table, matches, order), [table, matches, order]);
  const shown = pageOf(rows, page);
  const chosen = useMemo(() => rows.filter((o) => selected.has(o.object)), [rows, selected]);
  const first = () => {
    anchor.current = null;
    setPage(0);
    if (list.current) list.current.scrollTop = 0;
  };
  const choose = () => {
    dialog.value = <Columns names={[...names.keys()]} layout={layout} apply={setLayout} />;
  };
  const select = (object: number, range: boolean, add: boolean) => {
    const next = selectRows(rows, space.selectedObjects, anchor.current, object, range, add);
    if (!range || anchor.current === null) anchor.current = object;
    void attempt(space.select(next));
  };
  const selectAll = () => {
    anchor.current = rows[0]?.object ?? null;
    void attempt(space.select(allRows(rows)));
  };
  const put = (value: Value) => {
    if (!editing) return;
    setEditing(null);
    const edit = editCell(table, editing.targets, editing.row.name, value);
    void attempt(change(space, () => space.version.value === version ? edit : null));
  };
  const entry = (object: Listed, column: string) => {
    const row = column === KIND ? undefined : cell(table, object, column);
    const isEditing = editing?.object === object && editing.row.name === column;
    const isSelected = () => space.selectedObjects.includes(object.object);
    const start = () => {
      if (mode !== "Edit" || !space.editable || !row?.field) return;
      const targets = editTargets(rows, space.selectedObjects, object);
      if (!editCell(table, targets, column, row.value)) return;
      return () => setEditing({ object, row: forEditing(table, targets, row), targets });
    };
    return (
      <td
        key={column}
        className={row?.value.type}
        tabIndex={0}
        onPointerDown={(event) => {
          drag.current = null;
          if (isEditing || event.button !== 0 || event.pointerType !== "mouse") return;
          if ((event.target as Element).closest("button")) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          drag.current = {
            from: object.object, to: object.object, moved: false,
            before: space.selectedObjects, add: event.ctrlKey || event.metaKey,
          };
        }}
        onPointerMove={(event) => {
          const current = drag.current;
          if (!current || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
          const under = document.elementFromPoint(event.clientX, event.clientY);
          const tr = under?.closest<HTMLTableRowElement>("tr[data-object]");
          if (!tr || !list.current?.contains(tr)) return;
          const to = Number(tr.dataset.object);
          if (to === current.to) return;
          current.to = to;
          current.moved = true;
          setPreview(new Set(dragRows(rows, current, to)));
        }}
        onPointerUp={(event) => {
          const current = drag.current;
          if (!current?.moved || !event.currentTarget.hasPointerCapture(event.pointerId)) return;
          anchor.current = current.from;
          void attempt(space.select(dragRows(rows, current, current.to)));
          setPreview(null);
        }}
        onPointerCancel={() => {
          drag.current = null;
          setPreview(null);
        }}
        onClick={(event) => {
          if (drag.current?.moved) {
            drag.current = null;
            return;
          }
          if (isEditing || (event.target as Element).closest("button")) return;
          const add = event.ctrlKey || event.metaKey;
          if (mode === "Edit" && isSelected() && !add && !event.shiftKey && row?.field) {
            start()?.();
          } else {
            select(object.object, event.shiftKey, add);
          }
        }}
        onKeyDown={(event) => {
          if (isEditing || event.target !== event.currentTarget || event.altKey) return;
          const modified = event.ctrlKey || event.metaKey;
          const all = modified && event.key.toLowerCase() === "a";
          if (modified && !all) return;
          const next = moveInList(rows, object, event.key);
          if (!all && !next && event.key !== "F2" && event.key !== " ") return;
          event.preventDefault();
          event.stopPropagation();
          if (all) return selectAll();
          if (next) {
            const target = pageOf(rows, next.page).rows[next.index];
            anchor.current ??= object.object;
            select(target.object, event.shiftKey, false);
            setPage(next.page);
            setFocus({ index: next.index, column: event.currentTarget.cellIndex });
          } else {
            if (!isSelected()) select(object.object, false, false);
            start()?.();
          }
        }}
        onContextMenu={(event) => {
          if (isEditing) return;
          event.preventDefault();
          if (!isSelected()) select(object.object, false, false);
          openAt([
            { label: menuLabel("&Edit"), act: start() },
            { label: menuLabel("Select &All"), act: selectAll },
            { label: menuLabel("Choose &Columns"), act: choose },
          ], { x: event.clientX, y: event.clientY });
        }}
      >
        {column === KIND && t(object.kind)}
        {row && (isEditing ? (
          <Editor row={editing.row} multiple={editing.targets.length > 1}
            space={space} put={put} close={() => setEditing(null)} />
        ) : (
          <ValueView value={row.value} space={space} units={units} name={row.name}
            choices={row.field?.choices} />
        ))}
        {row?.value.type === "color" && <span>{colorNumber(row.value.value)}</span>}
      </td>
    );
  };
  const library = space.kind === "symbolLibrary" || space.kind === "footprintLibrary";
  return (
    <div
      className="panel objects"
      // With this, a click anywhere in the panel gives it the keys.
      tabIndex={-1}
      onKeyDown={(event) => {
        const isAll = (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey;
        if (!isAll || event.key.toLowerCase() !== "a" || isTyping(event.nativeEvent)) return;
        event.preventDefault();
        event.stopPropagation();
        selectAll();
      }}
    >
      <p className="sentence">
        <select value={mode} aria-label={t("Mode")} onChange={(e) => setMode(e.target.value)}>
          <option value="Edit">{t("Edit")}</option>
          <option value="View">{t("View")}</option>
        </select>{" "}
        <select value={which} aria-label={t("Objects")}
          onChange={(e) => { setWhich(e.target.value); first(); }}>
          <option value="all">{t("all objects")}</option>
          <option value="selected">{t("selected objects")}</option>
        </select>{" "}
        {library ? t("from current component include") : t("from current document include")}{" "}
        <select value={shownKind} aria-label={t("Kinds")}
          onChange={(e) => { setKind(e.target.value); first(); }}>
          <option value="">{t("all types of objects")}</option>
          {kinds.map((name) => (
            <option key={name} value={name}>
              {t("only {name}", { name: t(name) })}
            </option>
          ))}
        </select>{" "}
        <button disabled={!names.size} onClick={choose}>{t("Choose Columns")}</button>
      </p>
      <div className="rows" ref={list}>
        <table>
          <thead>
            <tr>
              {[KIND, ...columns].map((column) => (
                <SortHeader key={column} column={column} label={told(column)} sorting={order}
                  sort={(next) => { setSorting(next); first(); }} />
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.rows.map((object) => (
              <tr key={object.object} data-object={object.object}
                className={(preview ?? selected).has(object.object) ? "chosen" : ""}>
                {entry(object, KIND)}
                {columns.map((column) => entry(object, column))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="hint">
        {t("{rows} of {total} objects", { rows: rows.length, total: objects.length })}
        {chosen.length > 0 && (
          <span>{plural(chosen.length, "{n} object selected", "{n} objects selected")}</span>
        )}
        {shown.pages > 1 && (
          <label>
            {t("Page")}{" "}
            <select aria-label={t("Page")} value={shown.page} onChange={(e) => {
              setPage(Number(e.target.value));
              if (list.current) list.current.scrollTop = 0;
            }}>
              {Array.from({ length: shown.pages }, (_, i) => (
                <option key={i} value={i}>{i + 1} / {shown.pages}</option>
              ))}
            </select>
          </label>
        )}
      </div>
    </div>
  );
}

interface EditorProps {
  space: Space;
  row: Row;
  multiple: boolean;
  put: (value: Value) => void;
  close: () => void;
}

function Editor({ space, row, multiple, put, close }: EditorProps) {
  const element = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const field = element.current?.querySelector<HTMLElement>("textarea, select, input");
    field?.focus();
    if (field instanceof HTMLTextAreaElement) field.select();
  }, []);
  return (
    <div ref={element} onBlur={close} onKeyDownCapture={(event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        close();
      }
    }}>
      <ValueEditor row={row} name={told(row.name)} space={space}
        units={space.units.value} multiple={multiple} set={put} />
    </div>
  );
}

interface ColumnsProps {
  names: string[];
  layout: Layout;
  apply: (layout: Layout) => void;
}

function Columns({ names, layout, apply }: ColumnsProps) {
  const defaults = (): Layout => new Map(names.map((name) => [name, "auto"]));
  const [draft, setDraft] = useState<Layout>(() => {
    const all = new Map(layout);
    for (const name of names) if (!all.has(name)) all.set(name, "auto");
    return all;
  });
  const present = new Set(names);
  const order = [...draft.keys()].filter((n) => present.has(n));
  const move = (index: number, by: number) => {
    const next = [...order];
    next.splice(index + by, 0, ...next.splice(index, 1));
    const changed: Layout = new Map(next.map((n) => [n, draft.get(n) ?? "auto"]));
    for (const [n, mode] of draft) if (!changed.has(n)) changed.set(n, mode);
    setDraft(changed);
  };
  const accept = () => {
    apply(draft);
    dialog.value = null;
  };
  return (
    <Dialog title={t("Columns Setup")} accept={accept}>
      <div className="table">
        <table>
          <tbody>
            {order.map((name, index) => (
              <tr key={name}>
                <td>{told(name)}</td>
                <td>
                  <select aria-label={told(name)} value={draft.get(name) ?? "auto"}
                    onChange={(e) => setDraft(new Map(draft).set(name, e.target.value as Display))}>
                    <option value="auto">{t("Automatic")}</option>
                    <option value="show">{t("Show")}</option>
                    <option value="hide">{t("Hide")}</option>
                  </select>
                </td>
                <td>
                  <button type="button" disabled={index === 0} aria-label={t("Move Up")}
                    onClick={() => move(index, -1)}>↑</button>
                  <button type="button" disabled={index === order.length - 1}
                    aria-label={t("Move Down")} onClick={() => move(index, 1)}>↓</button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <button type="button" onClick={() => setDraft(defaults())}>{t("Default")}</button>
    </Dialog>
  );
}
