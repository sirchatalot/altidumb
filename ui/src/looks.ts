// What boards are made of in the 3D view. The files don't say, so it is a preference.

import { t } from "./language.ts";

type Color = [number, number, number];

export type MaskColor = "green" | "blue" | "red" | "black" | "white" | "purple" | "yellow";
export type Finish = "gold" | "silver" | "copper";

/** The solder mask, the same with copper under it, and the print that goes with it. */
const MASKS: Record<MaskColor, { name: string; mask: Color; over: Color; print: Color }> = {
  green: { name: t("Green"), mask: [0.03, 0.27, 0.13], over: [0.07, 0.38, 0.18], print: [0.94, 0.94, 0.92] },
  blue: { name: t("Blue"), mask: [0.03, 0.14, 0.38], over: [0.06, 0.22, 0.54], print: [0.94, 0.94, 0.92] },
  red: { name: t("Red"), mask: [0.45, 0.04, 0.05], over: [0.63, 0.09, 0.08], print: [0.94, 0.94, 0.92] },
  black: { name: t("Black"), mask: [0.06, 0.06, 0.07], over: [0.13, 0.13, 0.14], print: [0.94, 0.94, 0.92] },
  white: { name: t("White"), mask: [0.87, 0.88, 0.88], over: [0.78, 0.79, 0.79], print: [0.1, 0.1, 0.1] },
  purple: { name: t("Purple"), mask: [0.2, 0.05, 0.3], over: [0.31, 0.1, 0.44], print: [0.94, 0.94, 0.92] },
  yellow: { name: t("Yellow"), mask: [0.72, 0.56, 0.05], over: [0.83, 0.67, 0.12], print: [0.1, 0.1, 0.1] },
};

const METALS: Record<Finish, { name: string; metal: Color }> = {
  gold: { name: t("Gold (ENIG)"), metal: [0.85, 0.68, 0.32] },
  silver: { name: t("Tin or silver (HASL)"), metal: [0.74, 0.75, 0.76] },
  copper: { name: t("Bare copper"), metal: [0.78, 0.47, 0.31] },
};

const names = <K extends string>(of: Record<K, { name: string }>) =>
  Object.entries<{ name: string }>(of).map(([key, { name }]) => [key as K, name] as [K, string]);

export const MASK_COLORS = names(MASKS);
export const FINISHES = names(METALS);

export interface Look {
  mask: Color;
  over: Color;
  print: Color;
  metal: Color;
}

export const lookOf = ({ maskColor, finish }: { maskColor: MaskColor; finish: Finish }): Look => ({
  ...MASKS[maskColor],
  ...METALS[finish],
});
