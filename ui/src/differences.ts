import type { BackChange, Change, Comparison, Difference, Rgb } from "./api";
import { fileName } from "./paths.ts";

/** Which side takes over a difference. */
export type Direction = "board" | "schematic" | "none";

/** Something that differs, with what would settle it on either side. */
export interface Row {
  heading: string;
  schematic: string;
  board: string;
  /** What would change on the board. */
  changes: Difference[];
  /** What would change on the sheets, if they can take it over. */
  back: BackChange | null;
}

/** One line of an Engineering Change Order. */
export interface Order {
  heading: string;
  action: string;
  affected: string;
  document: string;
  problem: string | null;
  change: Change | null;
  back: BackChange | null;
}

/** Altium's headings, in the order the engine lists the changes. */
const GROUPS: Record<Change["type"], [heading: string, action: string]> = {
  removePin: ["Remove Pins From Nets", "Remove"],
  link: ["Change Component Links", "Modify"],
  designator: ["Change Component Designators", "Modify"],
  comment: ["Change Component Comments", "Modify"],
  footprint: ["Change Component Footprints", "Modify"],
  renameNet: ["Change Net Names", "Modify"],
  netColor: ["Change Net Colors", "Modify"],
  removeComponent: ["Remove Components", "Remove"],
  removeNet: ["Remove Nets", "Remove"],
  addComponent: ["Add Components", "Add"],
  addNet: ["Add Nets", "Add"],
  addPin: ["Add Pins To Nets", "Add"],
};

const BACK_GROUPS: Record<BackChange["kind"], string> = {
  designator: "Change Component Designators",
  comment: "Change Component Comments",
  footprint: "Change Component Footprints",
  pins: "Change Pin Names",
  nets: "Move Pins to Different Nets",
  part: "Change Sub-Part ID",
};

/** What the comparison calls each kind of difference. */
const KINDS: Record<Change["type"], string> = {
  removePin: "Different Pins on Nets",
  link: "Different Component Links",
  designator: "Different Designators",
  comment: "Different Comments",
  footprint: "Different Footprints",
  renameNet: "Different Net Names",
  netColor: "Changed Net Colors",
  removeComponent: "Extra Components",
  removeNet: "Extra Nets",
  addComponent: "Missing Components",
  addNet: "Missing Nets",
  addPin: "Different Pins on Nets",
};

const colorName = (color: Rgb) => `RGB(${color.join(", ")})`;

export function affected(change: Change): string {
  switch (change.type) {
    case "addComponent":
      return change.wanted.designator;
    case "removeComponent":
    case "link":
      return change.target.designator;
    case "designator":
      return `${change.target.designator} -> ${change.to}`;
    case "comment":
    case "footprint":
      return `${change.target.designator}: ${change.from || "none"} -> ${change.to || "none"}`;
    case "renameNet":
      return `${change.from} -> ${change.to}`;
    case "netColor":
      return `${change.net} -> ${colorName(change.to)}`;
    case "addNet":
    case "removeNet":
      return change.name;
    default:
      return `${change.name}-${change.pad} ${change.type === "addPin" ? "to" : "from"} ${change.net}`;
  }
}

function affectedBySheet({ kind, designator, from, to }: BackChange): string {
  if (kind === "designator") return `${from} -> ${to}`;
  return `${designator}: ${from || "none"} -> ${to || "none"}`;
}

export function boardOrder(board: string, { change, problem }: Difference): Order {
  const [heading, action] = GROUPS[change.type];
  const document = fileName(board);
  return { heading, action, affected: affected(change), document, problem, change, back: null };
}

export function sheetOrder(back: BackChange): Order {
  return {
    heading: BACK_GROUPS[back.kind],
    action: "Modify",
    affected: affectedBySheet(back),
    document: [...new Set(back.parts.map(([path]) => fileName(path)))].join(", "),
    problem: back.problem,
    change: null,
    back,
  };
}

/** What each side has: the schematic first. */
function sides(change: Change): [string, string] {
  switch (change.type) {
    case "addComponent":
      return [change.wanted.designator, "none"];
    case "removeComponent":
      return ["none", change.target.designator];
    case "link":
      return [`${change.target.designator}, by its unique ID`, change.target.designator];
    case "designator":
      return [change.to, change.target.designator];
    case "comment":
    case "footprint": {
      const name = change.target.designator;
      return [`${name}: ${change.to || "none"}`, `${name}: ${change.from || "none"}`];
    }
    case "renameNet":
      return [change.to, change.from];
    case "netColor":
      return [`${change.net}: ${colorName(change.to)}`, change.net];
    case "addNet":
      return [change.name, "none"];
    case "removeNet":
      return ["none", change.name];
    case "addPin":
      return [change.net, change.from || "no net"].map((n) => `${change.name}-${change.pad}: ${n}`) as [
        string,
        string,
      ];
    default:
      return [`${change.name}-${change.pad}: no net`, `${change.name}-${change.pad}: ${change.net}`];
  }
}

/**
 * Lists what differs. Changes that a sheet can only take over together, such as the pins of a swap
 * or the same part in several channels, are one row, so that they can't go different ways.
 */
export function rowsOf({ differences, back }: Comparison): Row[] {
  const settled = new Set(back.flatMap((b) => b.settles));
  const rows = back.map((back): Row => {
    const changes = back.settles.map((index) => differences[index]);
    const isSwap = back.kind === "pins" || back.kind === "nets" || back.kind === "part";
    const texts = changes.map((d) => sides(d.change));
    return {
      heading: isSwap ? "Swapped Pins and Parts" : KINDS[changes[0].change.type],
      schematic: texts.map(([schematic]) => schematic).join(", "),
      board: texts.map(([, board]) => board).join(", "),
      changes,
      back,
    };
  });
  differences.forEach((difference, index) => {
    if (settled.has(index)) return;
    const { change } = difference;
    const [schematic, board] = sides(change);
    rows.push({ heading: KINDS[change.type], schematic, board, changes: [difference], back: null });
  });
  return rows;
}

export const canGo = (row: Row, direction: Direction) =>
  direction !== "schematic" || (row.back !== null && !row.back.problem);

/** The change order for what was decided. The engine wants a board's changes in its own order. */
export function ordersOf(
  board: string,
  comparison: Comparison,
  rows: Row[],
  decided: Direction[],
): Order[] {
  const going = (direction: Direction) => rows.filter((_, index) => decided[index] === direction);
  const wanted = new Set(going("board").flatMap((row) => row.changes));
  return [
    ...going("schematic").flatMap((row) => (row.back ? [sheetOrder(row.back)] : [])),
    ...comparison.differences.filter((d) => wanted.has(d)).map((d) => boardOrder(board, d)),
  ];
}

/** Puts what has the same heading together, with the position of each. */
export function byHeading<T extends { heading: string }>(items: T[]): [string, [number, T][]][] {
  const groups = new Map<string, [number, T][]>();
  items.forEach((item, index) => {
    const group = groups.get(item.heading);
    if (group) group.push([index, item]);
    else groups.set(item.heading, [[index, item]]);
  });
  return [...groups];
}
