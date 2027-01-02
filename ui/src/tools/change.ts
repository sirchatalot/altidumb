// Deleting, copying, cutting and pasting, and the order of what is drawn.

import {
  api,
  type Edit,
  type Motion,
  type PasteOptions,
  type Point,
  type Rect,
  type SmartPaste,
} from "../api";
import { attempt, change } from "../app";
import { type ArrayLayout, motionsOf } from "../arrays";
import { notCopied, settings } from "../settings";
import { type Space } from "../space";
import { float } from "./items";
import { mayChange } from "./move";
import { t } from "../language";

export function deleteSelection(space: Space, whole = false) {
  return change(space, async () => {
    const objects = [...space.selectedObjects];
    if (objects.length === 0 || !(await mayChange(space, objects))) return null;
    if (!whole && space.wireSegment && objects.length === 1) {
      return { type: "breakWire", object: objects[0], at: space.wireSegment.at };
    }
    return { type: "delete", objects };
  });
}

/** Edit, Delete: deletes one object after another. */
export async function deleteEach(space: Space) {
  if (space.selectedObjects.length > 0) return deleteSelection(space);
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(t("Choose Object to Delete"));
    if (!at) break;
    const object = await space.objectAt(at);
    if (object === null || !(await mayChange(space, [object]))) continue;
    await change(space, () => ({ type: "delete", objects: [object] }));
  }
}

/**
 * Puts what is clicked in front of everything else or behind it, or next to a second object, until the
 * user cancels. A selected object is taken at once.
 */
export async function restack(space: Space, front: boolean, next = false) {
  const command = `${front ? t("Bring To Front") : t("Send To Back")}${next ? " Of" : ""}`;
  const going = space.startTool();
  const find = async (question: string) => {
    for (;;) {
      const at = await space.choose(`${command}: ${question}`);
      if (!at) return null;
      const object = await space.objectAt(at);
      if (object !== null) return object;
    }
  };
  const [selected, ...others] = space.selectedObjects;
  let object = selected !== undefined && others.length === 0 ? selected : null;
  const isGiven = object !== null;
  while (going()) {
    object ??= await find(t("Choose Object"));
    if (object === null) break;
    const target = next ? await find(t("Choose Target")) : null;
    if (next && target === null) break;
    const objects = target === null ? [object] : [object, target];
    if (await mayChange(space, [object])) {
      await change(space, () => ({ type: "restack", objects, front }));
    }
    object = null;
    if (isGiven) break;
  }
  if (going()) space.stopTool();
}

/** Where the last copied objects were held. */
let held: Point = [0, 0];

/** Whether there is a component of a board among them, which can't be mirrored. */
let heldSolid = false;

export async function copySelection(space: Space, all = false): Promise<boolean> {
  const { bounds, objects } = space.selection.value ?? {};
  const wanted = [...space.selectedObjects];
  if (wanted.length === 0 || !bounds) return false;
  let from = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
  if (space.editor === "pcb") {
    // As in Altium, which asks for this on boards but not on sheets.
    const going = space.startTool();
    const electrical = space.kind === "board";
    const at = await space.choose(t("Choose Reference Point"), { snap: true, electrical });
    if (going()) space.stopTool();
    if (!at) return false;
    from = at;
  }
  await api.copy(space.place, wanted, all || space.kind !== "schematic" ? [] : notCopied(settings.value));
  held = from;
  heldSolid = space.kind === "board" && !!objects?.some((o) => o.kind === "Component" || o.owner !== null);
  return true;
}

export async function cutSelection(space: Space) {
  // All of it, because what isn't copied would be lost.
  if (await copySelection(space, true)) await deleteSelection(space, true);
}

export async function paste(space: Space, again = false, how?: PasteOptions) {
  const going = space.startTool();
  const resetDesignators = space.kind === "schematic" && settings.value.resetDesignatorsOnPaste;
  while (going()) {
    const edit = (motions: Motion[]): Edit =>
      how
        ? { type: "pasteSpecial", motions, how }
        : { type: "paste", motions, ...(resetDesignators ? { resetDesignators: true } : {}) };
    const solid = space.kind === "board" && heldSolid;
    const pasted = await float(space, { prompt: t("Paste"), from: () => held, edit, solid });
    if (!pasted) break;
    await change(space, () => pasted);
    if (!again) break;
  }
}

/** Edit, Paste Special, Paste Array: after the dialog, asks where. */
export async function pasteArray(space: Space, layout: ArrayLayout, how: PasteOptions, step: number) {
  const going = space.startTool();
  const center = layout.type === "circular" ? await space.choose(t("Select Center of Circular Array"), { snap: true }) : null;
  if (going() && (center || layout.type === "linear")) {
    const start = await space.choose(t("Select Starting Point for Array"), { snap: true });
    if (start) await change(space, () => ({ type: "pasteArray", each: motionsOf(layout, held, start, center), how, step }));
  }
  if (going()) space.stopTool();
}

/** Edit, Break Wire: takes away the side of a wire that is clicked on, one after another. */
export async function breakWire(space: Space) {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(t("Select Wire to Break"));
    if (!at) break;
    const object = await space.objectAt(at);
    if (object === null) continue;
    await attempt(change(space, () => ({ type: "breakWire", object, at }), false), t("Break Wire"));
  }
  if (going()) space.stopTool();
}

/** Edit, Slice Tracks: along lines, one after another. */
export async function sliceTracks(space: Space) {
  const going = space.startTool();
  while (going()) {
    const from = await space.choose(t("Slice Tracks: Start of the Line"));
    if (!from) break;
    const to = await space.choose(t("Slice Tracks: End of the Line"), { preview: (at) => [[from, at]] });
    if (!to) break;
    await attempt(change(space, () => ({ type: "slice", from, to, layer: null }), false), t("Slice Tracks"));
  }
  if (going()) space.stopTool();
}

/** Edit, Smart Paste, after the dialog. */
export async function smartPaste(space: Space, how: SmartPaste) {
  space.startTool();
  // What is new begins at the origin, and copies are held where they were taken.
  const isCopy = how.pasteAs === "themselves" && how.lines.length === 0;
  const from = (): Point => (isCopy ? held : [0, 0]);
  const edit = (motions: Motion[]): Edit => ({ type: "smartPaste", how, motions });
  const pasted = await float(space, { prompt: t("Smart Paste"), from, edit });
  if (pasted) await change(space, () => pasted);
}

/** Edit, Duplicate: puts a copy next to the original. */
export async function duplicate(space: Space) {
  if (!(await copySelection(space))) return;
  const by: Point = [space.snapPitch.value, -space.snapPitch.value];
  const resetDesignators = space.kind === "schematic" && settings.value.resetDesignatorsOnPaste;
  await change(space, () => ({
    type: "paste",
    motions: [{ type: "move", by }],
    ...(resetDesignators ? { resetDesignators: true } : {}),
  }));
}

/** Edit, Rubber Stamp: copies the selection and places it until the user cancels. */
export async function stamp(space: Space) {
  if (await copySelection(space)) await paste(space, true);
}

/** Edit, Set Reference: moves everything so that a point becomes the footprint's origin. */
export async function setReference(space: Space, to: "pin1" | "center" | "location") {
  const all: Rect = [-1e9, -1e9, 1e9, 1e9];
  const layers = space.info.layers.map((l) => l.id);
  let at: Point | null;
  if (to === "location") {
    space.startTool();
    at = await space.choose(t("Choose Reference Point"), { snap: true });
  } else {
    const everything = await api.selectArea(space.place, all, true, layers);
    const pads = space.info.pads.filter((pad) => to === "center" || pad.name === "1");
    const objects = pads.length > 0 ? pads.map((p) => p.object) : everything;
    const { bounds } = await api.describe(space.place, objects);
    at = bounds && [(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2];
  }
  if (!at) return;
  const by: Point = [-at[0], -at[1]];
  await change(space, () => {
    const objects = space.info.objects;
    if (objects === 0) return null;
    const every = Array.from({ length: objects }, (_, i) => i);
    return { type: "transform", objects: every, motions: [{ type: "move", by }] };
  }, false);
}
