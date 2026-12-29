import type { Value } from "./api";

/** Which column a table is sorted by, and which way. */
export interface Sorting {
  column: string;
  down: boolean;
}

/** A click on a header sorts by it, and another click turns the order around. */
export function clicked(now: Sorting, column: string): Sorting {
  return { column, down: now.column === column && !now.down };
}

const natural = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

export type Key = string | number;

/** Sorts numbers by size, and the rest as people do: R2 before R10. What is equal keeps its order. */
export function sorted<T>(items: readonly T[], key: (item: T) => Key, down = false): T[] {
  const compare = (a: Key, b: Key) =>
    typeof a === "number" && typeof b === "number" ? a - b : natural.compare(String(a), String(b));
  const way = down ? -1 : 1;
  return [...items].sort((a, b) => way * compare(key(a), key(b)));
}

/** A color as Altium counts them, with blue in the high byte. */
export const colorNumber = ([red, green, blue]: [number, number, number]) =>
  red + green * 256 + blue * 65536;

/** What a property is sorted by. */
export function keyOf(value: Value): Key {
  switch (value.type) {
    case "flag":
      return Number(value.value);
    case "point":
      return value.value[0];
    case "color":
      return colorNumber(value.value);
    case "mixed":
      return "";
    default:
      return value.value;
  }
}

/** Finds what someone types: the first name that begins with it, or else the first that has it. */
export function findTyped(names: readonly string[], typed: string): number {
  const wanted = typed.toLowerCase();
  const lower = names.map((name) => name.toLowerCase());
  const first = lower.findIndex((name) => name.startsWith(wanted));
  return first >= 0 ? first : lower.findIndex((name) => name.includes(wanted));
}
