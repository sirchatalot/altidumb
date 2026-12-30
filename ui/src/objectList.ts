// The List panel sorts, filters and selects across all pages. Only one page needs drawing.
import type { Edit, Listed, Listing, Row, Value } from "./api";
import { keyOf, sorted, type Sorting } from "./sorting.ts";

export const KIND = "Object Kind";
export type Display = "auto" | "show" | "hide";
export type Layout = Map<string, Display>;

/** Names in the order the objects have them, and whether every object has each one. */
export function available(table: Listing, rows: Listed[]): Map<string, boolean> {
  const counts = new Map<string, number>();
  for (const row of rows) {
    const own = new Set(row.cells.map(([i]) => table.columns[i][0]));
    for (const name of own) counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  counts.delete(KIND);
  return new Map([...counts].map(([name, count]) => [name, count === rows.length]));
}

export function visible(columns: Map<string, boolean>, layout: Layout): string[] {
  const order = new Set([...layout.keys(), ...columns.keys()]);
  return [...order].filter((name) => {
    const mode = layout.get(name) ?? "auto";
    return columns.has(name) && (mode === "show" || (mode === "auto" && columns.get(name)));
  });
}

export function cell(table: Listing, row: Listed, name: string): Row | undefined {
  const found = row.cells.find(([i]) => table.columns[i][0] === name);
  if (!found) return;
  const [i, value] = found;
  return { name, value, field: table.columns[i][1], remove: null };
}

export function sortedRows(table: Listing, rows: Listed[], { column, down }: Sorting) {
  if (column === KIND) return sorted(rows, (o) => o.kind, down);
  // A board can have thousands of nets. Look up each name once.
  const choices = new Map(table.columns.flatMap(([name, field]) =>
    name === column && field ? [[field, new Map(field.choices)] as const] : [],
  ));
  const keys = new Map(rows.map((o) => {
    const own = cell(table, o, column);
    if (!own) return [o, ""] as const;
    const { value, field } = own;
    const label = value.type === "choice" && field ? choices.get(field)?.get(value.value) : null;
    return [o, label ?? keyOf(value)] as const;
  }));
  return sorted(rows, (o) => keys.get(o)!, down);
}

export function pageOf(rows: Listed[], wanted: number) {
  const size = 100;
  const pages = Math.max(1, Math.ceil(rows.length / size));
  const page = Math.max(0, Math.min(pages - 1, wanted));
  return { page, pages, rows: rows.slice(page * size, (page + 1) * size) };
}

export function selectRows(
  rows: Listed[], before: readonly number[], anchor: number | null, object: number,
  range: boolean, add: boolean,
): number[] {
  const first = range ? rows.findIndex((o) => o.object === anchor) : -1;
  if (first >= 0) {
    const last = rows.findIndex((o) => o.object === object);
    const group = rows.slice(Math.min(first, last), Math.max(first, last) + 1);
    return [...new Set([...(add ? before : []), ...group.map((o) => o.object)])];
  }
  if (!add) return [object];
  return before.includes(object) ? before.filter((o) => o !== object) : [...before, object];
}

/** Use the selection when editing starts, even if the Properties panel is still loading. */
export function editTargets(rows: Listed[], selected: readonly number[], focus: Listed) {
  const ids = new Set(selected);
  return ids.has(focus.object) ? rows.filter((row) => ids.has(row.object)) : [focus];
}

/** The same column index means the same field, including its choices. A separate record,
 * such as a part's parameter, can only be named once in a Set edit. */
export function editCell(
  table: Listing, rows: Listed[], column: string, value: Value,
): Extract<Edit, { type: "set" }> | null {
  if (!rows.length) return null;
  const field = cell(table, rows[0], column)?.field;
  if (!field || (rows.length > 1 && field.record !== null)) return null;
  for (const row of rows) {
    const own = cell(table, row, column);
    if (own?.field !== field || own.value.type !== value.type) return null;
  }
  const { record, key } = field;
  return { type: "set", objects: rows.map((o) => o.object), record, key, value };
}

/** Without a blank initial choice, picking the focused cell's net would do nothing. */
export function forEditing(table: Listing, rows: Listed[], focus: Row): Row {
  const value = focus.value;
  if (value.type === "choice" && rows.some((object) => {
    const other = cell(table, object, focus.name)?.value;
    return other?.type === "choice" && other.value !== value.value;
  })) {
    return { ...focus, value: { type: "mixed" } };
  }
  return focus;
}
