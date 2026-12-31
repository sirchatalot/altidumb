// Infrequent random schedule for the optional Nyan Cat flyby across the window.

/** How long a single left-to-right flyby takes, in milliseconds. */
export const NYAN_DURATION_MS = 1000;

/** Wait between two flybys: infrequent enough to stay a pleasant surprise (2 to 10 minutes). */
export const NYAN_MIN_DELAY_MS = 2 * 60 * 1000;
export const NYAN_MAX_DELAY_MS = 10 * 60 * 1000;

/** Returns a random delay in milliseconds between `NYAN_MIN_DELAY_MS` and `NYAN_MAX_DELAY_MS`. */
export function nextNyanDelay(random: () => number = Math.random): number {
  const t = Math.min(1, Math.max(0, random()));
  return Math.round(NYAN_MIN_DELAY_MS + t * (NYAN_MAX_DELAY_MS - NYAN_MIN_DELAY_MS));
}

/** Returns a vertical viewport percentage avoiding the menu bar and status bar. */
export function nextNyanTop(random: () => number = Math.random): number {
  const t = Math.min(1, Math.max(0, random()));
  return Math.round(12 + t * 70);
}
