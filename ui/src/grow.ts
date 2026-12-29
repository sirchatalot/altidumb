// Tab on a selected track: all of it on its layer, then on all layers, then with its pads, and back to the start.

import type { Reach } from "./api";

const STEPS: readonly Reach[] = ["physicalOnLayer", "physical", "physicalWithPads"];

/** What Tab began with, how many steps were taken, and what is selected since the last one. */
export interface Growth {
  start: number[];
  step: number;
  shown: number[];
}

const isSame = (a: readonly number[], b: readonly number[]) => {
  const own = new Set(a);
  return own.size === new Set(b).size && b.every((o) => own.has(o));
};

/**
 * The next selection. Steps that would add nothing are left out, such as other layers for a track without vias.
 * If something else was selected since the last step, that is a new start.
 */
export async function grow(
  last: Growth | null,
  selected: readonly number[],
  find: (objects: number[], reach: Reach) => Promise<number[]>,
): Promise<Growth> {
  const goesOn = last !== null && isSame(last.shown, selected);
  const { start, step } = goesOn ? last : { start: [...selected], step: 0 };
  for (let next = step; next < STEPS.length; next++) {
    const shown = [...new Set([...start, ...(await find(start, STEPS[next]))])];
    if (!isSame(shown, selected)) return { start, step: next + 1, shown };
  }
  return { start, step: 0, shown: start };
}
