// What the Component Pin Editor does with its table.

import type { PinEntry } from "./api";
import type { WizardPin } from "./pins";

export const numbered = <T extends object>(pins: readonly T[]): (T & { id: number })[] =>
  pins.map((pin, id) => ({ ...pin, id }));

/**
 * Changes pins to what a table says that somebody copied, and adds those that aren't there. Returns how many
 * there are of both. A cell that is empty changes nothing.
 */
export function merged(
  rows: readonly (PinEntry & { id: number })[],
  table: readonly WizardPin[],
): [(PinEntry & { id: number })[], number, number] {
  const said = new Map(table.map((pin) => [pin.designator, pin]));
  let changed = 0;
  const after = rows.map((row) => {
    const pin = said.get(row.designator);
    if (!pin) return row;
    const next = {
      ...row,
      name: pin.name || row.name,
      description: pin.description || row.description,
      electrical: pin.electrical,
    };
    const isSame = (["name", "description", "electrical"] as const).every((key) => next[key] === row[key]);
    if (!isSame) changed += 1;
    return isSame ? row : next;
  });
  const known = new Set(rows.map((row) => row.designator));
  const like = rows.at(-1);
  let id = Math.max(-1, ...rows.map((row) => row.id));
  const added = [...said.values()]
    .filter((pin) => !known.has(pin.designator))
    .map((pin) => ({
      id: (id += 1),
      record: null,
      part: like?.part ?? 1,
      designator: pin.designator,
      name: pin.name,
      description: pin.description,
      electrical: pin.electrical,
      hidden: false,
      showDesignator: true,
      showName: true,
      length: like?.length ?? 200,
    }));
  return [[...after, ...added], changed, added.length];
}

/** Designators that several pins have, which are not in different parts of the whole symbol. */
export function repeated(rows: readonly PinEntry[]): string[] {
  const seen = new Set<string>();
  const twice = new Set<string>();
  for (const { designator } of rows) {
    if (designator === "") continue;
    if (seen.has(designator)) twice.add(designator);
    seen.add(designator);
  }
  return [...twice];
}
