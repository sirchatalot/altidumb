// Moving, dragging, turning and reshaping what is there.

import {
  api,
  type Arrangement,
  type Conflicts,
  type Description,
  type Edit,
  type Motion,
  type Point,
  type Section,
} from "../api";
import { attempt, change } from "../app";
import { askYesNo } from "../dialogs";
import { settings } from "../settings";
import { type Space } from "../space";
import { waysToDrag } from "./border";
import { float, spaceTurn, type Turn, turning } from "./items";
import { live } from "./live";
import { CONFLICTS, MODES } from "./route";
import { nearestPad, shouldDragComponent } from "./snap";
import { plural, t } from "../language";

/** Edit, Move, Rotate Selection: around a point that the user chooses. */
export async function rotateSelection(space: Space, degrees: number) {
  const objects = await movable(space, space.selectedObjects);
  if (objects.length === 0) return;
  const going = space.startTool();
  const around = await space.choose(t("Choose Reference Point"), { snap: true });
  if (going()) space.stopTool();
  if (!around) return;
  await change(space, () => ({ type: "transform", objects, motions: [turning(degrees, around)] }));
}

/** Moves objects with the pointer, which holds them at a point. */
export async function moveObjects(
  space: Space,
  objects: readonly number[],
  at: Point,
  keepWires = false,
  grabbed = false,
) {
  const wanted = await movable(space, objects);
  if (wanted.length === 0) return;
  const same = wanted.every((o) => space.selectedObjects.includes(o));
  if (!same || space.selectedObjects.length !== wanted.length) attempt(space.select(wanted));
  // Asked once for all, because a drag begins only when this is known.
  const found = await api.describe(space.place, wanted);
  if (keepWires && space.kind === "schematic") return dragObjects(space, wanted, found, at);
  const board = space.kind === "board";
  if (board && (keepWires || grabbed)) {
    // As in Altium, tracks and vias stay connected when they are dragged, and components follow Comp Drag.
    if (wanted.length === 1 && (await dragTrack(space, wanted[0], found, at))) return;
    const isVia = wanted.length === 1 && found.objects[0]?.kind === "Via";
    if (isVia || shouldDragComponent(settings.value.compDrag, grabbed, keepWires, found.objects)) {
      return dragObjects(space, wanted, found, at);
    }
  }
  const from = await heldAt(space, found, at);
  const { objects: chosen, members } = found;
  // On a board, what belongs to a component moves with all of it. On a sheet, pins and texts go with their part.
  const hide = board ? await api.followers(space.place, wanted) : members;
  const moved = await float(space, {
    prompt: board ? t("Move: Space rotates, L flips to the other side") : t("Move: Space rotates, X and Y flip"),
    from: () => from,
    hold: heldFrom(at, from),
    edit: (motions, side) => ({ type: "transform", objects: wanted, motions, side }),
    hide,
    sides: board,
    solid: board && chosen.some((o) => o.kind === "Component" || o.owner !== null),
  });
  if (moved?.type === "transform" && moved.motions.length > 0) await change(space, () => moved);
}

/**
 * Altium moves the pointer to where an object is held. We can't, so the object stays where it is, and the
 * distance between the two stays the same.
 */
const heldFrom = (at: Point, from: Point): Point => [from[0] - at[0], from[1] - at[1]];

/**
 * Where the pointer holds what is moved. With Smart Component Snap, a component is held at its
 * nearest pad; with Snap To Center, an object is held at its own reference point so it lands on
 * the grid.
 */
async function heldAt(space: Space, described: Description, at: Point): Promise<Point> {
  const usual = space.snapped(at);
  const { snapToCenter, smartComponentSnap } = settings.value;
  if (space.kind !== "board" || (!snapToCenter && !smartComponentSnap) || described.objects.length !== 1) {
    return usual;
  }
  let found = described;
  const { owner = null, kind = "" } = found.objects[0] ?? {};
  const isText = ["Designator", "Comment", "Text"].includes(kind);
  // Texts of a component move by themselves.
  if (owner !== null && !isText) {
    // A pad takes its component along.
    const components = await api.named(space.place, ["Component"]);
    const all = components.find(([, name]) => name === owner);
    if (all) found = await api.describe(space.place, [all[0]]);
  }
  const resolvedKind = found.objects[0]?.kind;
  if (resolvedKind === "Component" && smartComponentSnap && found.members.length > 0) {
    const table = await api.listObjects(space.place, found.members);
    const pad = nearestPad(table, space.info.origin, at);
    if (pad) return pad;
  }
  if (!snapToCenter) return usual;
  if (!isText && !["Component", "Pad", "Via"].includes(resolvedKind)) return usual;
  return ownPlace(space, found.sections) ?? usual;
}

/** The position that one object is known by. */
function ownPlace(space: Space, sections: Section[] = []): Point | null {
  const rows = sections.flatMap((section) => section.rows);
  const isPlace = /^(Location|\(X\/Y\))$/;
  const own = rows.find((r) => r.value.type === "point" && isPlace.test(r.name))?.value;
  if (own?.type !== "point") return null;
  const { origin } = space.info;
  return [own.value[0] - origin[0], own.value[1] - origin[1]];
}

/** Asks before something that is locked changes. */
export async function mayChange(space: Space, objects: number[]): Promise<boolean> {
  if (space.kind !== "board" || objects.length === 0) return true;
  const { length } = await api.locked(space.place, objects);
  if (length === 0) return true;
  const what = plural(length, "An object is locked", "{n} objects are locked");
  const answer = await askYesNo(t("Confirm"), t("{what}. Do you want to continue?", { what }));
  // The button may have been let go while the question was open.
  space.forgetEarly();
  return answer;
}

/** Those of some objects that are to be moved: what is locked stays, or the user is asked about it. */
async function movable(space: Space, objects: readonly number[]): Promise<number[]> {
  const all = [...objects];
  if (space.kind === "board" && settings.value.protectLocked && all.length > 0) {
    const locked = new Set(await api.locked(space.place, all));
    return all.filter((o) => !locked.has(o));
  }
  return (await mayChange(space, all)) ? all : [];
}

/** Moves objects while wires or tracks stay attached, which change shape with every step. */
async function dragObjects(space: Space, objects: number[], found: Description, at: Point) {
  const from = await heldAt(space, found, at);
  const turns: Turn[] = [];
  const edit = (to: Point): Edit => {
    const motions = turns.map((turn) => turn(from));
    motions.push({ type: "move", by: [to[0] - from[0], to[1] - from[1]] });
    return { type: "transform", objects, motions, keep: true };
  };
  const wires = api.followers(space.place, objects);
  const { members } = found;
  const add = (turn: Turn) => () => {
    turns.push(turn);
    changed = true;
  };
  const turn = (way: 1 | -1) => add((around) => spaceTurn(space, way, around));
  // Components on a board can't be mirrored.
  const flips = space.kind === "schematic" && {
    X: add((around) => ({ type: "flipX", around })),
    Y: add((around) => ({ type: "flipY", around })),
  };
  const prompt = flips ? t("Drag: Space rotates, X and Y flip") : t("Drag: Space rotates");
  let changed = false;
  const to = await live(space, prompt, from, edit, {
    hide: [...members, ...(await wires)],
    hold: heldFrom(at, from),
    keys: { Space: turn(1), "Shift+Space": turn(-1), ...flips },
    changed: () => {
      const now = changed;
      changed = false;
      return now;
    },
  });
  const moved = to && (to[0] !== from[0] || to[1] !== from[1]);
  if (to && (moved || turns.length > 0)) await change(space, () => edit(to));
}

/** Kept from one drag to the next. */
let dragging: Conflicts = "push";

/**
 * Moves a track sideways while it stays connected, and pushes others away. Returns false for
 * anything but tracks, and for tracks that something along the way holds in place.
 */
async function dragTrack(space: Space, object: number, found: Description, at: Point): Promise<boolean> {
  if (found.objects[0]?.kind !== "Track") return false;
  const from = space.snapped(at);
  const edit = (to: Point): Edit => ({
    type: "drag",
    dragged: { object, from, to, conflicts: dragging },
  });
  try {
    await api.preview(space.place, edit(from));
  } catch {
    return false;
  }
  let changed = false;
  const prompt = () => {
    space.mode.value = CONFLICTS[dragging];
    return t("Drag Track: {mode} (Shift+R changes the mode)", { mode: CONFLICTS[dragging] });
  };
  const to = await live(space, prompt(), from, edit, {
    hide: [],
    bright: true,
    keys: {
      "Shift+R": () => {
        dragging = MODES[(MODES.indexOf(dragging) + 1) % MODES.length];
        changed = true;
        space.prompt.value = prompt();
      },
    },
    changed: () => {
      const now = changed;
      changed = false;
      return now;
    },
  });
  if (to && (to[0] !== from[0] || to[1] !== from[1])) await change(space, () => edit(to), false);
  return true;
}

/**
 * Moves one of an object's handles with the pointer. On a side of a polygon, Ctrl makes a corner there,
 * and Delete takes away the corner that is held.
 */
export async function reshape(space: Space, object: number, handle: number, control = false) {
  const { handles = [], sides = 0 } = space.selection.value ?? {};
  const isSide = handle >= handles.length - sides;
  let changed = false;
  // Only outlines have corners that can be cut off. The other handles are moved.
  const ways = waysToDrag(space, handle, isSide, control, () => {
    changed = true;
  });
  const isOutline = sides > 0;
  const edit = (to: Point): Edit =>
    isOutline ? { type: "outline", object, change: ways.change(to) } : { type: "reshape", object, handle, to };
  const start = space.snapped(space.pointer.value);
  if (!(await mayChange(space, [object]))) return;
  let isGone = false;
  const at = await live(space, isOutline ? ways.prompt : t("Reshape"), start, edit, {
    // The copper of a polygon stays until it is poured again.
    hide: sides > 0 ? [] : [object],
    changed: () => {
      const now = changed;
      changed = false;
      return now;
    },
    keys: {
      ...(isOutline && ways.keys),
      Delete: () => {
        if (sides === 0 || isSide) return;
        isGone = true;
        space.cancelPick();
      },
    },
  });
  if (isGone) await change(space, () => ({ type: "removeCorner", object, handle }));
  else if (at && ((isOutline && ways.counts()) || at[0] !== start[0] || at[1] !== start[1])) {
    await change(space, () => edit(at));
  }
}

/**
 * Edit, Move, Break Track and Drag Track End: takes one track after another. It is broken where it is held, or
 * the end that is nearer moves. Its other ends stay.
 */
export async function moveTrack(space: Space, breaks: boolean) {
  const name = breaks ? t("Break Track") : t("Drag Track End");
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(breaks ? t("Break Track: Choose a Track") : t("Drag Track End: Choose a Track"));
    if (!at) break;
    const object = (await space.hit(at)).find((o) => o.kind === "Track")?.object;
    if (object === undefined || !going() || !(await mayChange(space, [object]))) continue;
    await space.select([object]);
    const ends = space.selection.value?.handles ?? [];
    if (ends.length < 2) continue;
    const far = ends.map(([x, y]) => Math.hypot(x - at[0], y - at[1]));
    const handle = far[0] <= far[1] ? 0 : 1;
    const edit = (to: Point): Edit =>
      breaks ? { type: "breakTrack", object, to } : { type: "reshape", object, handle, to };
    const start = breaks ? space.snapped(at) : ends[handle];
    const to = await live(space, name, start, edit, { hide: [object], electrical: true });
    if (to) await attempt(change(space, () => edit(to)), name);
  }
  if (going()) space.stopTool();
}

const CHOOSE = {
  Object: [t("Choose Object to Move"), t("Choose Object to Drag")],
  Component: [t("Choose Component to Move"), t("Choose Component to Drag")],
} as const;

/** Edit, Move, Move: takes one object after another, of one kind or of any. */
export async function moveOne(space: Space, keepWires = false, kind?: "Component") {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(CHOOSE[kind ? "Component" : "Object"][keepWires ? 1 : 0]);
    if (!at) break;
    const hits = await space.hit(at);
    const object = hits.find((o) => !kind || o.kind === kind)?.object ?? null;
    if (object !== null && going()) await attempt(moveObjects(space, [object], at, keepWires));
  }
}

export async function moveSelection(space: Space, keepWires = false) {
  if (space.selectedObjects.length === 0) return;
  space.startTool();
  const at = await space.choose(t("Choose Reference Point"), { snap: true });
  if (at) await moveObjects(space, space.selectedObjects, at, keepWires);
}

/** Changes the selection without the pointer: turning it in place, or moving it a little. */
export function transformSelection(
  space: Space,
  motion: (middle: Point) => Motion,
  /** Whether it goes to the other side of the board. */
  side = false,
) {
  return change(space, async () => {
    const { bounds, sections } = space.selection.value ?? {};
    const objects = bounds ? await movable(space, space.selectedObjects) : [];
    if (!bounds || objects.length === 0) return null;
    let middle = space.snapped([(bounds[0] + bounds[2]) / 2, (bounds[1] + bounds[3]) / 2]);
    // One object stays where it is, by the position it is known by.
    if (objects.length === 1) middle = ownPlace(space, sections) ?? middle;
    return { type: "transform", objects, motions: [motion(middle)], side };
  });
}

/** Moves the selection by steps of the snap grid. */
export function nudge(space: Space, x: number, y: number) {
  const pitch = space.snapPitch.value;
  return transformSelection(space, () => ({ type: "move", by: [x * pitch, y * pitch] }));
}

/** Lines up the selection. On a board, the user says which object the others are centered on. */
export async function arrange(space: Space, how: Arrangement) {
  const wanted = [...space.selectedObjects];
  if (wanted.length === 0) return;
  const chosen = { ...how };
  const centers = how.horizontal === "center" || how.vertical === "center";
  if (centers && space.editor === "pcb") {
    const going = space.startTool();
    while (chosen.reference === undefined) {
      const at = await space.choose(t("Choose Reference Object"));
      if (!at || !going()) return;
      const found = (await space.hit(at)).find((o) => wanted.includes(o.object));
      chosen.reference = found?.object;
    }
    if (!going()) return;
  }
  // The selection may have changed while the user was choosing.
  await change(space, async () => {
    const objects = [...space.selectedObjects];
    if (objects.length === 0 || !(await mayChange(space, objects))) return null;
    return { type: "arrange", objects, how: chosen };
  });
}
