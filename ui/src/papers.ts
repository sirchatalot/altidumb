// Paper for File, Print and Smart PDF.

import type { PdfOptions } from "./api";

/** Width and height in millimeters. */
export const PAPERS: Record<string, [number, number]> = {
  A4: [210, 297],
  A3: [297, 420],
  A2: [420, 594],
  A1: [594, 841],
  A0: [841, 1189],
  Letter: [215.9, 279.4],
  Legal: [215.9, 355.6],
  Tabloid: [279.4, 431.8],
};

/** Paper that is usual where the user is. */
export function usualPaper(language: string): string {
  return /-(US|CA|MX|PH|CL|CO|VE)$/i.test(language) ? "Letter" : "A4";
}

/** What was chosen, with the page in words that the dialog has. */
export interface Chosen extends Omit<PdfOptions, "paper"> {
  /** One of `PAPERS`, or none for pages as large as the drawings. */
  size: string | null;
  fits: boolean;
  /** In percent. */
  scale: number;
}

/** What is chosen at first. */
export const FIRST: Chosen = {
  sheetColors: "color",
  boardColors: "color",
  composite: true,
  eachLayer: false,
  bookmarks: true,
  size: null,
  fits: true,
  scale: 100,
};

/** What was chosen last, for the PDF and for paper. */
export const last: Record<"pdf" | "paper", Chosen> = {
  pdf: FIRST,
  paper: { ...FIRST, size: usualPaper(globalThis.navigator?.language ?? "") },
};

export function toOptions({ size, fits, scale, ...others }: Chosen): PdfOptions {
  const [width, height] = (size && PAPERS[size]) || [0, 0];
  return { ...others, paper: size ? { width, height, scale: fits ? null : scale / 100 } : null };
}
