import type { Point } from "./api";

export type Units = "mil" | "mm";

const trim = (n: number, digits: number) => {
  const text = n.toFixed(digits).replace(/\.?0+$/, "");
  return text === "-0" || text === "" ? "0" : text;
};

/** A length in mils, written in the user's units. */
export function length(mils: number, units: Units): string {
  return units === "mm" ? `${trim(mils * 0.0254, 4)}mm` : `${trim(mils, 3)}mil`;
}

export function position([x, y]: Point, units: Units): string {
  return `${length(x, units)}, ${length(y, units)}`;
}

/** A text about a board in the user's units. The engine writes lengths as `10mil`. */
export const inUnits = (text: string, units: Units) =>
  units === "mil"
    ? text
    : text.replace(/(?<![\w.-])-?\d+(\.\d+)?mil\b/g, (found) => length(parseFloat(found), units));

/** Reads a length such as `10mm`, `5 mil` or `12`, which is in `units`. */
export function parseLength(text: string, units: Units): number | null {
  const match = /^\s*(-?\d*[.,]?\d+)\s*(mm|mils?|in|")?\s*$/i.exec(text);
  if (!match) return null;
  const value = Number(match[1].replace(",", "."));
  const unit = match[2]?.toLowerCase() ?? units;
  if (unit === "mm") return value / 0.0254;
  return unit === "in" || unit === '"' ? value * 1000 : value;
}
