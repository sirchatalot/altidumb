// What the mouse wheel does: Preferences, System - Mouse Wheel Configuration.

import { t } from "./language.ts";

export type WheelAction =
  | "wheelZoom"
  | "wheelVertical"
  | "wheelHorizontal"
  | "wheelInsight"
  | "wheelLayer"
  | "wheelChannel";

/** Which keys are held down for an action, as in `ctrl+shift`. */
export type Held = string;

/** With Altium's names for them, and whether it is a click with the wheel. */
export const WHEEL: { key: WheelAction; name: string; click?: boolean; editor?: "sch" | "pcb" }[] = [
  { key: "wheelZoom", name: t("Zoom Main Window") },
  { key: "wheelVertical", name: t("Vertical Scroll") },
  { key: "wheelHorizontal", name: t("Horizontal Scroll") },
  { key: "wheelInsight", name: t("Launch Board Insight (PCB Editor Only)"), click: true, editor: "pcb" },
  { key: "wheelLayer", name: t("Change Layer (PCB Editor Only)"), editor: "pcb" },
  { key: "wheelChannel", name: t("Change Channel (Schematic Only)"), editor: "sch" },
];

export const KEYS = ["ctrl", "shift", "alt"] as const;
export type WheelKey = (typeof KEYS)[number];

export const has = (held: Held, key: WheelKey) => held.split("+").includes(key);

/** The same keys, with one of them added or taken away. */
export const toggled = (held: Held, key: WheelKey): Held =>
  KEYS.filter((k) => has(held, k) !== (k === key)).join("+");

export const isHeld = (text: unknown): text is Held =>
  typeof text === "string" && text === KEYS.filter((k) => has(text, k)).join("+");

interface Pressed {
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
}

/** Command counts as Ctrl, as everywhere. */
export function heldIn(event: Pressed): Held {
  const isDown = { ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey, alt: event.altKey };
  return KEYS.filter((k) => isDown[k]).join("+");
}

/** What the wheel, or a click with it, does with some keys. */
export function actionFor(
  config: Record<WheelAction, Held>,
  held: Held,
  editor: "sch" | "pcb",
  click = false,
): WheelAction | null {
  const fits = (a: (typeof WHEEL)[number]) =>
    !!a.click === click && (a.editor ?? editor) === editor && config[a.key] === held;
  return WHEEL.find(fits)?.key ?? null;
}

/** Pairs of actions that the same keys would start, so that only the first of them works. */
export function clashes(config: Record<WheelAction, Held>): [string, string][] {
  return WHEEL.flatMap((a, i) =>
    WHEEL.slice(i + 1)
      .filter((b) => config[a.key] === config[b.key] && !!a.click === !!b.click)
      .filter((b) => !a.editor || !b.editor || a.editor === b.editor)
      .map((b): [string, string] => [a.name, b.name]),
  );
}

interface Scroll extends Pressed {
  deltaX: number;
  deltaY: number;
  deltaMode: number;
  timeStamp: number;
  wheelDeltaY?: number;
}

/** How long a movement on a trackpad can pause, in milliseconds, and still be the same one. */
const PAUSE = 250;

/**
 * Tells a trackpad from a wheel, because two fingers should move the page whatever the wheel does. Systems
 * don't say which it is. A trackpad counts whole points and goes any way, and a wheel turns by notches.
 */
export class Trackpad {
  private before = { at: -Infinity, isTrackpad: false };

  sees({ deltaX, deltaY, deltaMode, timeStamp, wheelDeltaY = 0, shiftKey }: Scroll): boolean {
    const isGoingOn = timeStamp - this.before.at < PAUSE;
    let { isTrackpad } = this.before;
    if (!isGoingOn) {
      const isWhole = Number.isInteger(deltaX) && Number.isInteger(deltaY);
      const isNotch = wheelDeltaY !== 0 && wheelDeltaY % 120 === 0;
      // Shift turns a mouse wheel sideways on macOS, whereas a trackpad can still move diagonally.
      const isSlanted = deltaX !== 0 && (!shiftKey || deltaY !== 0);
      isTrackpad = deltaMode === 0 && (isSlanted || (isWhole && !isNotch));
    }
    this.before = { at: timeStamp, isTrackpad };
    return isTrackpad;
  }
}

/** How quickly a pinch zooms, for each step of the slider in Preferences. */
const PINCH_SPEEDS = [0.4, 0.7, 1, 1.5, 2.2];
export const isPinchSpeed = (step: unknown) => PINCH_SPEEDS[(step as number) - 1] !== undefined;

/**
 * How much a pinch on a trackpad zooms in, or out below 1. It arrives as Ctrl and the wheel, although nobody holds
 * Ctrl, which `isControl` says. `null` if it isn't a pinch, and 1 if pinching is switched off.
 */
export function pinchedBy(
  { ctrlKey, deltaY }: Pick<Scroll, "ctrlKey" | "deltaY">,
  isControl: boolean,
  { pinch, pinchSpeed }: { pinch: boolean; pinchSpeed: number },
): number | null {
  if (!ctrlKey || isControl) return null;
  return pinch ? Math.exp((-deltaY / 200) * PINCH_SPEEDS[pinchSpeed - 1]) : 1;
}

/** How much a turn of the wheel zooms in, or out below 1. Small steps of a slow turn count for half a notch. */
export function zoomBy(delta: number): number {
  const notches = Math.min(Math.max(Math.abs(delta) / 100, 0.5), 3);
  return delta === 0 ? 1 : 1.3 ** (-Math.sign(delta) * notches);
}
