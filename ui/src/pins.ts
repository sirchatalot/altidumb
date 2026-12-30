// Lists of pins for the symbol wizard, and reading them from what somebody copied from a datasheet or a
// spreadsheet.

import { t } from "./language.ts";

export type Side = "left" | "bottom" | "right" | "top";

/** As in crates/engine/src/wizard/symbol.rs. */
export interface WizardPin {
  designator: string;
  name: string;
  electrical: number;
  description: string;
  group: string;
  side: Side;
}

export type Layout =
  | "dualInLine"
  | "quadSide"
  | "connectorZigZag"
  | "connector"
  | "singleInLine"
  | "manual";

export interface SymbolPlan {
  name: string;
  description: string;
  designator: string;
  layout: Layout;
  pins: WizardPin[];
}

export const LAYOUTS: [Layout, string][] = [
  ["dualInLine", t("Dual in-line")],
  ["quadSide", t("Quad side")],
  ["connectorZigZag", t("Connector zig-zag")],
  ["connector", t("Connector")],
  ["singleInLine", t("Single in-line")],
  ["manual", t("Manual")],
];

/** Their places are the numbers that files have for them. */
export const ELECTRICAL = [
  t("Input"),
  "I/O",
  t("Output"),
  t("Open Collector"),
  t("Passive"),
  "HiZ",
  t("Open Emitter"),
  t("Power"),
];

export const SIDES: [Side, string][] = [
  ["left", t("Left")],
  ["bottom", t("Bottom")],
  ["right", t("Right")],
  ["top", t("Top")],
];

export const PASSIVE = 4;

export const newPin = (number: number): WizardPin => ({
  designator: String(number),
  name: String(number),
  electrical: PASSIVE,
  description: "",
  group: "",
  side: "left",
});

/** More pins at the end, or fewer. */
export const resized = (pins: readonly WizardPin[], count: number): WizardPin[] =>
  Array.from({ length: count }, (_, at) => pins[at] ?? newPin(at + 1));

/** The side of each pin, as in the engine, so that Manual starts with what was there. */
export function sidesOf(layout: Layout, pins: readonly WizardPin[]): Side[] {
  const half = Math.ceil(pins.length / 2);
  const quarter = Math.max(Math.ceil(pins.length / 4), 1);
  return pins.map((pin, at) => {
    switch (layout) {
      case "dualInLine":
      case "connector":
        return at < half ? "left" : "right";
      case "quadSide":
        return SIDES[Math.min(Math.floor(at / quarter), 3)][0];
      case "connectorZigZag":
        return at % 2 === 1 ? "right" : "left";
      case "singleInLine":
        return "left";
      case "manual":
        return pin.side;
    }
  });
}

const TYPES: [RegExp, number][] = [
  [/^(p|pwr|power|supply|gnd|ground|vcc|vdd|vss)$/i, 7],
  [/^(io|i\/o|b|bidir|bidirectional|input\/output|in\/out|inout|i o)$/i, 1],
  [/^(od|oc|open[ -]?(drain|collector))$/i, 3],
  [/^(oe|open[ -]?(source|emitter))$/i, 6],
  [/^(z|hiz|hi-z|tri-?state|3-?state)$/i, 5],
  [/^(i|in|input|ai|di|analog input|digital input|clock|clk)$/i, 0],
  [/^(o|out|output|ao|do|analog output|digital output)$/i, 2],
  [/^(passive|nc|n\/c|dnc|a|analog|-)$/i, 4],
];

/** The number for what a datasheet calls a type, or null if it isn't one. */
export function electricalOf(text: string): number | null {
  const own = text.trim();
  const at = ELECTRICAL.findIndex((name) => name.toLowerCase() === own.toLowerCase());
  if (at >= 0) return at;
  return TYPES.find(([pattern]) => pattern.test(own))?.[1] ?? null;
}

type Column = "designator" | "name" | "electrical" | "description" | "group" | "side";

const HEADINGS: [RegExp, Column][] = [
  [/^(pin|no\.?|num(ber)?|#|designator|ball|pad|pin ?(no\.?|num(ber)?|#|designator))$/i, "designator"],
  [/^((pin|display|signal|net|ball) ?name|name|signal|symbol|mnemonic|function)$/i, "name"],
  [/^((electrical|pin|i\/o|buffer) ?type|type|electrical|i\/o|io|dir(ection)?)$/i, "electrical"],
  [/^(desc(ription)?|comment|notes?)$/i, "description"],
  [/^(group|bank|port|section)$/i, "group"],
  [/^(side|position|location)$/i, "side"],
];

/** `12` and `AB7`, and lists of them. */
const NUMBER = /^[A-Z]{0,3}\d{1,4}$/i;

/** Splits lines at what most of them have: tabs, then semicolons, commas, and wide spaces. */
function cellsOf(text: string): string[][] {
  const lines = text.split(/\r?\n/).filter((line) => line.trim() !== "");
  const marks = [/\t/, /;/, /,(?!\d+[,\s]*\d*$)/, /\s*\|\s*/, /\s{2,}/, /\s+/];
  const fits = (mark: RegExp) => lines.filter((line) => line.trim().split(mark).length > 1).length;
  const mark = marks.find((m) => fits(m) * 2 > lines.length) ?? /\t/;
  // Only the first space counts then: descriptions have more of them.
  const split = (line: string) =>
    mark.source === "\\s+" ? (/^(\S+)\s+(.*)$/.exec(line.trim())?.slice(1) ?? [line]) : line.split(mark);
  return lines.map((line) => split(line).map((cell) => cell.trim().replace(/^"(.*)"$/, "$1")));
}

/** Which column has what: by its heading, or else by what is in it. */
function columnsOf(rows: string[][]): { columns: (Column | null)[]; skip: number } {
  const width = Math.max(...rows.map((row) => row.length));
  const named = rows[0].map((cell) => HEADINGS.find(([pattern]) => pattern.test(cell))?.[1] ?? null);
  if (named.includes("name") || named.filter(Boolean).length > 1) {
    return { columns: named.map((c, at) => (named.indexOf(c) === at ? c : null)), skip: 1 };
  }
  const share = (at: number, is: (cell: string) => boolean) =>
    rows.filter((row) => is(row[at] ?? "")).length / rows.length;
  const columns: (Column | null)[] = Array.from({ length: width }, () => null);
  const free = () => columns.map((c, at) => (c === null ? at : -1)).filter((at) => at >= 0);
  const take = (column: Column, is: (cell: string) => boolean, least: number) => {
    const best = free().toSorted((a, b) => share(b, is) - share(a, is))[0];
    if (best !== undefined && share(best, is) >= least) columns[best] = column;
  };
  take("designator", (cell) => cell.split(/[,\s]+/).every((n) => NUMBER.test(n)), 0.7);
  // Names such as OUT look like a type. They are more important if there is only one column left.
  if (free().length > 1) take("electrical", (cell) => electricalOf(cell) !== null, 0.6);
  for (const column of ["name", "description"] as const) {
    const next = free()[0];
    if (next !== undefined) columns[next] = column;
  }
  return { columns, skip: 0 };
}

/** Pins from a table that was copied. A row with several numbers is a pin for each. */
export function pinsFrom(text: string): WizardPin[] {
  const rows = cellsOf(text);
  if (rows.length === 0) return [];
  const { columns, skip } = columnsOf(rows);
  const pins: WizardPin[] = [];
  for (const row of rows.slice(skip)) {
    const get = (column: Column) => row[columns.indexOf(column)] ?? "";
    const numbers = columns.includes("designator")
      ? get("designator").split(/[,\s]+/).filter(Boolean)
      : [String(pins.length + 1)];
    const side = SIDES.find(([key]) => key === get("side").toLowerCase())?.[0] ?? "left";
    const own = {
      name: get("name"),
      electrical: electricalOf(get("electrical")) ?? guessed(get("name")),
      description: get("description"),
      group: get("group"),
      side,
    };
    pins.push(...numbers.map((designator) => ({ ...own, designator })));
  }
  return pins;
}

/** Supplies have names that everybody knows. Nothing is guessed about others. */
const guessed = (name: string) =>
  /^(A|D|P|E)?(GND|VCC|VDD|VSS|VEE|VBAT|VIN|VBUS)[A-Z0-9_]*$/i.test(name) ? 7 : PASSIVE;
