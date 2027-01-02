import type { Point } from "./api";

export type Units = "mil" | "mm";

const trim = (n: number, digits: number) => {
  const text = n.toFixed(digits).replace(/\.?0+$/, "");
  return text === "-0" || text === "" ? "0" : text;
};

/** How many digits metric lengths have after the point, at most. */
let metricDigits = 4;

export const setMetricDigits = (digits: number) => {
  metricDigits = digits;
};

/** A length in mils, written in the user's units. */
export function length(mils: number, units: Units): string {
  return units === "mm" ? `${trim(mils * 0.0254, metricDigits)}mm` : `${trim(mils, 3)}mil`;
}

/** Keep the tenths place while the pointer moves across whole grid units. */
export function coordinate(mils: number, units: Units): string {
  const text = length(mils, units);
  return text.includes(".") ? text : text.slice(0, -units.length) + ".0" + units;
}

export function position([x, y]: Point, units: Units): string {
  return `${length(x, units)}, ${length(y, units)}`;
}

/** A text about a board in the user's units. The engine writes lengths as `10mil`. */
export const inUnits = (text: string, units: Units) =>
  units === "mil"
    ? text
    : text.replace(/(^|[^\w.-])(-?\d+(?:\.\d+)?)mil\b/g, (_, before, mils) => before + length(Number(mils), units));

/** Reads a number, which can have a comma instead of the point. Gives `NaN` for anything else, also for nothing. */
export const parseNumber = (text: string): number =>
  /^\s*[-+]?(\d+([.,]\d*)?|[.,]\d+)\s*$/.test(text) ? Number(text.replace(",", ".")) : NaN;

/**
 * Reads a position such as `10mm, 5mm` or `1,5; 2`. The comma between the two can look like the one in a number: `12,7`
 * is a number, not a position, and what can be read in two ways is none either.
 */
export function parsePosition(text: string, units: Units): Point | null {
  if (parseLength(text, units) !== null) return null;
  const found: Point[] = [];
  for (const { index } of text.matchAll(text.includes(";") ? /;/g : /,/g)) {
    const [x, y] = [text.slice(0, index), text.slice(index + 1)].map((part) => parseLength(part, units));
    if (x !== null && y !== null) found.push([x, y]);
  }
  return found.length === 1 ? found[0] : null;
}

/** Reads a length such as `10mm`, `5 mil` or `12`, which is in `units`. */
export function parseLength(text: string, units: Units): number | null {
  const match = /^\s*(-?\d*[.,]?\d+)\s*(mm|mils?|in|")?\s*$/i.exec(text);
  if (!match) return null;
  const value = Number(match[1].replace(",", "."));
  const unit = match[2]?.toLowerCase() ?? units;
  if (unit === "mm") return value / 0.0254;
  return unit === "in" || unit === '"' ? value * 1000 : value;
}
