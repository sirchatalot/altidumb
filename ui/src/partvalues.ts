// The table of the Parameter Manager and the Footprint Manager, apart from how it looks.

import type { PartRow, PartValue } from "./api";

/** A component. One with several gates is one row, with the records of all of them. */
export interface Row {
  id: string;
  designator: string;
  libraryRef: string;
  /** Where it is: the path of the sheet, and the record there. */
  parts: [path: string, record: number][];
  /** By name in lower case. Gates can differ, and then it is null. */
  values: Map<string, string | null>;
}

/** What was typed: `row id`, a line break, and the name in lower case. Null takes a parameter away. */
export type Typed = ReadonlyMap<string, string | null>;

export const cell = (row: Row, name: string) => `${row.id}\n${name.toLowerCase()}`;

const hasNumber = (designator: string) => /\d$/.test(designator);

export function rowsOf(sheets: readonly [string, PartRow[]][]): Row[] {
  const rows = new Map<string, Row>();
  for (const [path, parts] of sheets) {
    for (const part of parts) {
      const own = hasNumber(part.designator) ? part.designator.toUpperCase() : `${path} ${part.record}`;
      // A sheet that repeats is one file, so the same designator elsewhere is another gate.
      const id = `${own} ${part.libraryRef}`;
      const values = new Map<string, string | null>(part.parameters.map(([n, v]) => [n.toLowerCase(), v]));
      values.set("comment", part.comment);
      values.set("footprint", part.footprint ?? "");
      const row = rows.get(id);
      if (!row) {
        const { designator, libraryRef } = part;
        rows.set(id, { id, designator, libraryRef, parts: [[path, part.record]], values });
        continue;
      }
      row.parts.push([path, part.record]);
      for (const name of new Set([...row.values.keys(), ...values.keys()])) {
        if (row.values.get(name) !== values.get(name)) row.values.set(name, null);
      }
    }
  }
  return [...rows.values()];
}

/** The names of all parameters, those that most parts have first. */
export function namesOf(sheets: readonly [string, PartRow[]][]): string[] {
  const counts = new Map<string, { name: string; count: number }>();
  for (const [name] of sheets.flatMap(([, parts]) => parts.flatMap((p) => p.parameters))) {
    const known = counts.get(name.toLowerCase());
    if (known) known.count += 1;
    else counts.set(name.toLowerCase(), { name, count: 1 });
  }
  return [...counts.values()].sort((a, b) => b.count - a.count).map(({ name }) => name);
}

/** What a cell shows. Undefined is a parameter that the part doesn't have, and null several values. */
export function shown(row: Row, name: string, typed: Typed): string | null | undefined {
  const own = typed.get(cell(row, name));
  if (own !== undefined) return own ?? undefined;
  return row.values.get(name.toLowerCase());
}

/** Puts a value into cells of a column. What is as before isn't a change. */
export function type(typed: Typed, rows: readonly Row[], name: string, value: string | null): Typed {
  const next = new Map(typed);
  for (const row of rows) {
    const before = row.values.get(name.toLowerCase());
    const isSame = value === null ? before === undefined : before === value;
    // An empty text in a cell that had nothing doesn't make a parameter.
    if (isSame || (value === "" && before === undefined)) next.delete(cell(row, name));
    else next.set(cell(row, name), value);
  }
  return next;
}

/** The changes for each sheet. */
export function changesOf(rows: readonly Row[], names: readonly string[], typed: Typed): Map<string, PartValue[]> {
  const sheets = new Map<string, PartValue[]>();
  for (const row of rows) {
    for (const name of names) {
      const value = typed.get(cell(row, name));
      if (value === undefined) continue;
      for (const [path, record] of row.parts) {
        sheets.set(path, [...(sheets.get(path) ?? []), { record, name, value }]);
      }
    }
  }
  return sheets;
}
