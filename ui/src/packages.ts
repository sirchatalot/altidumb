// Packages for the footprint wizard: what each kind needs to know, and common ones to start from. All in
// millimeters. The sizes are those that manufacturers and JEDEC outlines commonly give. A part's own datasheet
// always counts for more.

import { t } from "./language.ts";

export interface Range {
  min: number;
  max: number;
}

export type Family =
  | "chip"
  | "molded"
  | "melf"
  | "sop"
  | "sot23"
  | "sot223"
  | "dpak"
  | "qfp"
  | "qfn"
  | "son"
  | "bga"
  | "dip"
  | "header";

export interface Goals {
  toe: number;
  heel: number;
  side: number;
  courtyard: number;
}

/** As in crates/engine/src/wizard/package.rs. */
export interface Package {
  family: Family;
  density: "most" | "nominal" | "least";
  prefix: string;
  span: Range;
  spanY: Range;
  bodyX: Range;
  bodyY: Range;
  height: number;
  standoff: number;
  leadLength: Range;
  leadWidth: Range;
  tabWidth: Range;
  tabLength: Range;
  tabOut: Range;
  pitch: number;
  pins: number;
  pinsLeft: number;
  rows: number;
  thermal: [number, number] | null;
  goals: Goals | null;
  tolerances: { fabrication: number; placement: number };
  rounded: boolean;
  courtyard: boolean;
  assembly: boolean;
  model: boolean;
  silkscreen: number;
}

export type RangeKey = "span" | "spanY" | "bodyX" | "bodyY" | "leadLength" | "leadWidth" | "tabWidth" | "tabLength" | "tabOut";
export type NumberKey = "height" | "standoff" | "pitch" | "pins" | "pinsLeft" | "rows";

interface About {
  name: string;
  about: string;
  /** What to ask for, and what datasheets call it. */
  ranges: [RangeKey, string][];
  numbers: [NumberKey, string][];
  /** What its name can begin with. */
  prefixes?: [string, string][];
  thermal?: boolean;
}

const BODY: [RangeKey, string][] = [
  ["bodyX", t("Body Width (E1)")],
  ["bodyY", t("Body Length (D)")],
];

const TWO: [NumberKey, string][] = [
  ["pins", t("Number of Pins")],
  ["pitch", t("Pitch (e)")],
  ["height", t("Maximum Height (A)")],
  ["standoff", t("Standoff Height (A1)")],
];

export const FAMILIES: Record<Family, About> = {
  chip: {
    name: "CHIP",
    about: t("Chip Components, 2 Pins"),
    ranges: [
      ["span", t("Length (L)")],
      ["bodyY", t("Width (W)")],
      ["leadLength", t("Terminal Length (T)")],
    ],
    numbers: [["height", t("Maximum Height (A)")]],
    prefixes: [
      ["RESC", t("Resistor")],
      ["CAPC", t("Capacitor")],
      ["INDC", t("Inductor")],
      ["DIOC", t("Diode")],
      ["LEDC", "LED"],
    ],
  },
  molded: {
    name: "MOLDED",
    about: t("Molded Components, 2 Pins"),
    ranges: [
      ["span", t("Length With Leads (L)")],
      ["bodyX", t("Body Length (L1)")],
      ["bodyY", t("Body Width (W)")],
      ["leadLength", t("Lead Length (T)")],
      ["leadWidth", t("Lead Width (W1)")],
    ],
    numbers: [["height", t("Maximum Height (A)")]],
    prefixes: [
      ["CAPMP", t("Capacitor, Polarized")],
      ["DIOM", t("Diode")],
      ["INDM", t("Inductor")],
      ["RESM", t("Resistor")],
    ],
  },
  melf: {
    name: "MELF",
    about: t("MELF Components, 2 Pins"),
    ranges: [
      ["span", t("Length (L)")],
      ["bodyY", t("Diameter (D)")],
      ["leadLength", t("Terminal Length (T)")],
    ],
    numbers: [],
    prefixes: [
      ["DIOMELF", t("Diode")],
      ["RESMELF", t("Resistor")],
    ],
  },
  sop: {
    name: "SOP / SOIC",
    about: t("Small Outline Package, Gullwing Leads"),
    ranges: [["span", t("Width With Leads (E)")], ...BODY, ["leadLength", t("Lead Length (L)")], ["leadWidth", t("Lead Width (B)")]],
    numbers: TWO,
    thermal: true,
  },
  sot23: {
    name: "SOT23",
    about: t("Small Outline Transistor: 3, 5, 6 or 8 Leads"),
    ranges: [["span", t("Width With Leads (E)")], ...BODY, ["leadLength", t("Lead Length (L)")], ["leadWidth", t("Lead Width (B)")]],
    numbers: TWO,
  },
  sot223: {
    name: "SOT223",
    about: t("Leads on one Side and a Wide Tab on the Other"),
    ranges: [
      ["span", t("Width With Leads (E)")],
      ...BODY,
      ["leadLength", t("Lead Length (L)")],
      ["leadWidth", t("Lead Width (B)")],
      ["tabWidth", t("Tab Width (B1)")],
    ],
    numbers: [["pins", t("Leads Without the Tab")], ...TWO.slice(1)],
  },
  dpak: {
    name: "DPAK",
    about: t("Leads on one Side and a Large Tab Under the Body"),
    ranges: [
      ["span", t("Length With Leads and Tab (H)")],
      ["bodyX", t("Body Length (D)")],
      ["bodyY", t("Body Width (E)")],
      ["leadLength", t("Lead Length (L)")],
      ["leadWidth", t("Lead Width (b)")],
      ["tabWidth", t("Tab Width (b3)")],
      ["tabLength", t("Tab Length, With What Is Under the Body")],
      ["tabOut", t("Tab Outside the Body (L3)")],
    ],
    numbers: [["pins", t("Leads That Reach the Board")], ...TWO.slice(1)],
  },
  qfp: {
    name: "PQFP",
    about: t("Plastic Quad Flat Pack, Square or Rectangular"),
    ranges: [
      ["span", t("Width With Leads (E)")],
      ["spanY", t("Length With Leads (D)")],
      ["bodyX", t("Body Width (E1)")],
      ["bodyY", t("Body Length (D1)")],
      ["leadLength", t("Lead Length (L)")],
      ["leadWidth", t("Lead Width (B)")],
    ],
    numbers: [["pinsLeft", t("Pins on Left Side")], ...TWO],
    thermal: true,
  },
  qfn: {
    name: "QFN",
    about: t("Quad Flat No-Lead"),
    ranges: [
      ["span", t("Width (E)")],
      ["spanY", t("Length (D)")],
      ["leadLength", t("Terminal Length (L)")],
      ["leadWidth", t("Terminal Width (B)")],
    ],
    numbers: [["pinsLeft", t("Pins on Left Side")], ...TWO],
    thermal: true,
  },
  son: {
    name: "SON / DFN",
    about: t("Small Outline Non-Lead"),
    ranges: [
      ["span", t("Width (E)")],
      ["bodyY", t("Length (D)")],
      ["leadLength", t("Terminal Length (L)")],
      ["leadWidth", t("Terminal Width (B)")],
    ],
    numbers: TWO,
    thermal: true,
  },
  bga: {
    name: "BGA",
    about: t("Ball Grid Array"),
    ranges: [
      ["bodyX", t("Body Width (E)")],
      ["bodyY", t("Body Length (D)")],
      ["leadWidth", t("Ball Diameter (b)")],
    ],
    numbers: [["rows", t("Rows")], ...TWO],
  },
  dip: {
    name: "DIP",
    about: t("Dual In-line Package, Through Hole"),
    ranges: [["span", t("Row Spacing (E)")], ...BODY, ["leadWidth", t("Lead Width (B)")]],
    numbers: TWO,
  },
  header: {
    name: "HEADER",
    about: t("Pin Header, Through Hole"),
    ranges: [
      ["bodyX", t("Body Width")],
      ["bodyY", t("Body Length")],
      ["leadWidth", t("Pin Diameter or Diagonal")],
    ],
    numbers: [["rows", t("Rows")], ...TWO],
  },
};

/** Without the noise that sums of decimals have. */
const r = (min: number, max = min): Range => ({ min: Number(min.toFixed(3)), max: Number(max.toFixed(3)) });

const EMPTY: Omit<Package, "family"> = {
  density: "nominal",
  prefix: "",
  span: r(0),
  spanY: r(0),
  bodyX: r(0),
  bodyY: r(0),
  height: 1,
  standoff: 0,
  leadLength: r(0),
  leadWidth: r(0),
  tabWidth: r(0),
  tabLength: r(0),
  tabOut: r(0),
  pitch: 0,
  pins: 2,
  pinsLeft: 1,
  rows: 1,
  thermal: null,
  goals: null,
  tolerances: { fabrication: 0.1, placement: 0.05 },
  rounded: true,
  courtyard: true,
  assembly: true,
  model: true,
  silkscreen: 0.15,
};

const chip = (span: Range, bodyY: Range, leadLength: Range, height: number): Partial<Package> => ({
  span,
  bodyY,
  leadLength,
  height,
  prefix: "RESC",
});

const sop = (
  pins: number,
  pitch: number,
  span: Range,
  bodyX: Range,
  bodyY: Range,
  leadLength: Range,
  leadWidth: Range,
  height: number,
): Partial<Package> => ({ pins, pitch, span, bodyX, bodyY, leadLength, leadWidth, height, standoff: 0.1 });

const SOIC = [r(5.8, 6.2), r(3.8, 4), r(0.4, 1.27), r(0.31, 0.51)] as const;
const TSSOP = [r(6.2, 6.6), r(4.3, 4.5), r(0.45, 0.75), r(0.19, 0.3)] as const;
const soic = (pins: number, length: number) =>
  sop(pins, 1.27, SOIC[0], SOIC[1], r(length - 0.1, length + 0.1), SOIC[2], SOIC[3], 1.75);
const tssop = (pins: number, length: number) =>
  sop(pins, 0.65, TSSOP[0], TSSOP[1], r(length - 0.1, length + 0.1), TSSOP[2], TSSOP[3], 1.2);

const lqfp = (pins: number, body: number, pitch: number, width: Range): Partial<Package> => {
  const [outer, inner] = [r(body + 1.8, body + 2.2), r(body - 0.2, body + 0.2)];
  const leads = { leadLength: r(0.45, 0.75), leadWidth: width };
  return { pins, pinsLeft: pins / 4, pitch, span: outer, spanY: outer, bodyX: inner, bodyY: inner, ...leads, height: 1.6, standoff: 0.1 };
};

const qfn = (pins: number, body: number, pitch: number, pad: number): Partial<Package> => {
  const size = r(body - 0.1, body + 0.1);
  const leads = { leadLength: r(0.3, 0.5), leadWidth: pitch < 0.6 ? r(0.18, 0.3) : r(0.25, 0.35) };
  return { pins, pinsLeft: pins / 4, pitch, span: size, spanY: size, ...leads, thermal: [pad, pad], height: 1 };
};

const sot = (pins: number, pitch: number, leadWidth: Range): Partial<Package> =>
  sop(pins, pitch, r(2.6, 3), r(1.5, 1.7), r(2.8, 3), r(0.3, 0.6), leadWidth, 1.45);

const bga = (rows: number, pitch: number, body: number, ball: Range, height: number): Partial<Package> => {
  const size = r(body - 0.1, body + 0.1);
  return { rows, pins: rows * rows, pitch, bodyX: size, bodyY: size, leadWidth: ball, height, standoff: 0.2 };
};

const dip = (pins: number, length: number): Partial<Package> => ({
  pins,
  pitch: 2.54,
  span: r(7.62),
  bodyX: r(6.1, 6.6),
  bodyY: r(length - 0.3, length + 0.3),
  leadWidth: r(0.36, 0.56),
  height: 5.08,
  standoff: 0.38,
});

const header = (rows: number, columns: number, pitch: number, pin: number): Partial<Package> => ({
  rows,
  pins: rows * columns,
  pitch,
  bodyX: r(rows * pitch),
  bodyY: r(columns * pitch),
  leadWidth: r(pin),
  height: 8.5,
});

/** The first of each is what the wizard starts with. */
export const COMMON: Record<Family, [string, Partial<Package>][]> = {
  chip: [
    ["0603 (1608 metric)", chip(r(1.5, 1.7), r(0.7, 0.9), r(0.1, 0.5), 0.55)],
    ["0201 (0603 metric)", chip(r(0.57, 0.63), r(0.27, 0.33), r(0.1, 0.2), 0.3)],
    ["0402 (1005 metric)", chip(r(0.95, 1.05), r(0.45, 0.55), r(0.15, 0.35), 0.4)],
    ["0805 (2012 metric)", chip(r(1.85, 2.15), r(1.1, 1.4), r(0.25, 0.65), 0.65)],
    ["1206 (3216 metric)", chip(r(3, 3.4), r(1.4, 1.8), r(0.25, 0.75), 0.71)],
    ["1210 (3225 metric)", chip(r(3, 3.4), r(2.3, 2.7), r(0.25, 0.75), 0.71)],
    ["2010 (5025 metric)", chip(r(4.8, 5.2), r(2.3, 2.7), r(0.35, 0.85), 0.71)],
    ["2512 (6332 metric)", chip(r(6.1, 6.5), r(3, 3.4), r(0.35, 0.85), 0.71)],
  ],
  molded: [
    ["Tantalum A (3216-18)", { span: r(3, 3.4), bodyX: r(3, 3.4), bodyY: r(1.4, 1.8), leadLength: r(0.5, 1.1), leadWidth: r(1.1, 1.3), height: 1.8, prefix: "CAPMP" }],
    ["Tantalum B (3528-21)", { span: r(3.3, 3.7), bodyX: r(3.3, 3.7), bodyY: r(2.6, 3), leadLength: r(0.5, 1.1), leadWidth: r(2.1, 2.3), height: 2.1, prefix: "CAPMP" }],
    ["Tantalum C (6032-28)", { span: r(5.7, 6.3), bodyX: r(5.7, 6.3), bodyY: r(2.9, 3.5), leadLength: r(1, 1.6), leadWidth: r(2.1, 2.3), height: 2.8, prefix: "CAPMP" }],
    ["Tantalum D (7343-31)", { span: r(7, 7.6), bodyX: r(7, 7.6), bodyY: r(4, 4.6), leadLength: r(1, 1.6), leadWidth: r(2.3, 2.5), height: 3.1, prefix: "CAPMP" }],
    ["SMA (DO-214AC)", { span: r(4.8, 5.28), bodyX: r(4, 4.6), bodyY: r(2.4, 2.8), leadLength: r(0.76, 1.52), leadWidth: r(1.27, 1.63), height: 2.4, prefix: "DIOM" }],
    ["SMB (DO-214AA)", { span: r(5.21, 5.59), bodyX: r(4.06, 4.57), bodyY: r(3.3, 3.94), leadLength: r(0.76, 1.52), leadWidth: r(1.96, 2.2), height: 2.44, prefix: "DIOM" }],
  ],
  melf: [
    ["MiniMELF (SOD80)", { span: r(3.3, 3.7), bodyY: r(1.4, 1.6), leadLength: r(0.3, 0.5), prefix: "DIOMELF" }],
    ["MELF", { span: r(5, 5.3), bodyY: r(2.4, 2.6), leadLength: r(0.4, 0.65), prefix: "DIOMELF" }],
  ],
  sop: [
    ["SOIC-8", soic(8, 4.9)],
    ["SOIC-14", soic(14, 8.65)],
    ["SOIC-16", soic(16, 9.9)],
    ["TSSOP-14", tssop(14, 5)],
    ["TSSOP-16", tssop(16, 5)],
    ["TSSOP-20", tssop(20, 6.5)],
    ["TSSOP-28", tssop(28, 9.7)],
    ["MSOP-8", sop(8, 0.65, r(4.75, 5.05), r(2.9, 3.1), r(2.9, 3.1), r(0.4, 0.8), r(0.22, 0.38), 1.1)],
    ["MSOP-10", sop(10, 0.5, r(4.75, 5.05), r(2.9, 3.1), r(2.9, 3.1), r(0.4, 0.8), r(0.17, 0.27), 1.1)],
  ],
  sot23: [
    ["SOT23-3", sop(3, 0.95, r(2.1, 2.64), r(1.2, 1.4), r(2.8, 3.04), r(0.4, 0.6), r(0.3, 0.5), 1.12)],
    ["SOT23-5", sot(5, 0.95, r(0.3, 0.5))],
    ["SOT23-6", sot(6, 0.95, r(0.3, 0.5))],
    ["SOT23-8", sot(8, 0.65, r(0.22, 0.38))],
    ["SC70-5", sop(5, 0.65, r(1.8, 2.4), r(1.15, 1.35), r(1.85, 2.15), r(0.26, 0.46), r(0.15, 0.3), 1.1)],
    ["SC70-6", sop(6, 0.65, r(1.8, 2.4), r(1.15, 1.35), r(1.85, 2.15), r(0.26, 0.46), r(0.15, 0.3), 1.1)],
  ],
  sot223: [
    [
      "SOT223",
      {
        ...sop(3, 2.3, r(6.7, 7.3), r(3.3, 3.7), r(6.3, 6.7), r(0.75, 1.15), r(0.6, 0.84), 1.8),
        tabWidth: r(2.9, 3.15),
      },
    ],
  ],
  // As in drawings by Diodes and Vishay. The tab is what they call D1 and L3 (or L1) together.
  dpak: [
    [
      "DPAK, TO-252",
      {
        ...sop(2, 2.29, r(9.4, 10.41), r(5.97, 6.22), r(6.35, 6.73), r(1.4, 1.78), r(0.64, 0.89), 2.39),
        tabWidth: r(4.95, 5.46),
        tabLength: r(6.1, 6.5),
        tabOut: r(0.89, 1.27),
      },
    ],
    [
      "D2PAK, TO-263",
      {
        ...sop(2, 2.54, r(14.61, 15.88), r(8.38, 9.65), r(9.65, 10.67), r(1.78, 2.79), r(0.51, 0.99), 4.83),
        tabWidth: r(7.9, 8.8),
        tabLength: r(7.9, 9.6),
        tabOut: r(1.0, 1.65),
      },
    ],
  ],
  qfp: [
    ["LQFP-48, 7x7", lqfp(48, 7, 0.5, r(0.17, 0.27))],
    ["LQFP-32, 7x7", lqfp(32, 7, 0.8, r(0.3, 0.45))],
    ["LQFP-64, 10x10", lqfp(64, 10, 0.5, r(0.17, 0.27))],
    ["LQFP-100, 14x14", lqfp(100, 14, 0.5, r(0.17, 0.27))],
    ["LQFP-144, 20x20", lqfp(144, 20, 0.5, r(0.17, 0.27))],
  ],
  qfn: [
    ["QFN-32, 5x5", qfn(32, 5, 0.5, 3.3)],
    ["QFN-16, 3x3", qfn(16, 3, 0.5, 1.7)],
    ["QFN-20, 4x4", qfn(20, 4, 0.5, 2.6)],
    ["QFN-24, 4x4", qfn(24, 4, 0.5, 2.6)],
    ["QFN-48, 7x7", qfn(48, 7, 0.5, 5.3)],
    ["QFN-64, 9x9", qfn(64, 9, 0.5, 7.3)],
  ],
  son: [
    ["SON-8, 3x3", { pins: 8, pitch: 0.65, span: r(2.9, 3.1), bodyY: r(2.9, 3.1), leadLength: r(0.3, 0.5), leadWidth: r(0.25, 0.35), thermal: [1.6, 2.4], height: 0.8 }],
    ["SON-6, 2x2", { pins: 6, pitch: 0.65, span: r(1.9, 2.1), bodyY: r(1.9, 2.1), leadLength: r(0.2, 0.35), leadWidth: r(0.25, 0.35), thermal: [0.9, 1.6], height: 0.8 }],
    ["SON-10, 3x3", { pins: 10, pitch: 0.5, span: r(2.9, 3.1), bodyY: r(2.9, 3.1), leadLength: r(0.3, 0.5), leadWidth: r(0.18, 0.3), thermal: [1.65, 2.4], height: 0.8 }],
  ],
  bga: [
    ["BGA-64, 0.8 mm", bga(8, 0.8, 8, r(0.4, 0.5), 1.2)],
    ["BGA-100, 0.8 mm", bga(10, 0.8, 9, r(0.4, 0.5), 1.2)],
    ["BGA-256, 1.0 mm", bga(16, 1, 17, r(0.5, 0.7), 1.7)],
    ["BGA-25, 0.4 mm", bga(5, 0.4, 2.1, r(0.23, 0.29), 0.6)],
  ],
  dip: [
    ["DIP-8", dip(8, 9.5)],
    ["DIP-14", dip(14, 19)],
    ["DIP-16", dip(16, 19.3)],
    ["DIP-28, 0.3 inch", dip(28, 34.6)],
  ],
  header: [
    ["1x4, 2.54 mm", header(1, 4, 2.54, 0.9)],
    ["1x2, 2.54 mm", header(1, 2, 2.54, 0.9)],
    ["1x10, 2.54 mm", header(1, 10, 2.54, 0.9)],
    ["2x5, 2.54 mm", header(2, 5, 2.54, 0.9)],
    ["2x5, 1.27 mm", header(2, 5, 1.27, 0.57)],
    ["2x20, 2.54 mm", header(2, 20, 2.54, 0.9)],
  ],
};

export const starting = (family: Family): Package => ({ ...EMPTY, family, ...COMMON[family][0][1] });

/** Lengths that a datasheet gives once, but the engine wants for each thing. */
export function complete(own: Package): Package {
  const { family, span, spanY, bodyY } = own;
  switch (family) {
    case "chip":
      return { ...own, bodyX: span, leadWidth: bodyY };
    case "melf":
      return { ...own, bodyX: span, leadWidth: bodyY, height: bodyY.max };
    case "qfn":
      return { ...own, bodyX: span, bodyY: spanY };
    case "son":
      return { ...own, bodyX: span };
    case "bga":
    case "header":
      return { ...own, span: own.bodyX };
    default:
      return own;
  }
}
