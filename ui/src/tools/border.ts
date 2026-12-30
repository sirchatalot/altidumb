// The shape of the board.

import { api, type BorderChange, type Motion, type Point } from "../api";
import { attempt, change } from "../app";
import { distance } from "../geometry";
import {
  CORNER_PROMPTS,
  cornerChange,
  type CornerWay,
  nearestOn,
  nextCornerWay,
  nextSideWay,
  SIDE_PROMPTS,
  sideChange,
  type SideWay,
  stepped,
} from "../outline";
import { settings } from "../settings";
import { type Space } from "../space";
import { length } from "../units";
import { askForPath, type Path } from "./draw";
import { float, type Turn, turning } from "./items";
import { t } from "../language";

/** Design, Board Shape, Redefine Board Shape: the board becomes what the user draws. */
export async function redrawBoard(space: Space) {
  const going = space.startTool();
  const path: Path = { mode: "45", late: false, most: Infinity, closed: true };
  const points = await askForPath(space, t("Redefine Board Shape: choose its corners"), path);
  if (points.length >= 3) await change(space, () => ({ type: "boardShape", objects: [], points }), false);
  if (going()) space.stopTool();
}

/** How near the pointer has to be to the border to be on it, in pixels. */
const NEAR = 10;

/** Design, Board Shape, Modify Board Shape: a path from the border to the border replaces a part of it. */
export async function modifyBoard(space: Space) {
  const going = space.startTool();
  const ring = await api.borderAfter(space.place, { type: "transform", motions: [] });
  const has = (at: Point) => distance(nearestOn(ring, at) ?? [Infinity, 0], at) < 0.01;
  const pull = (at: Point) => {
    const near = nearestOn(ring, at);
    if (!near || distance(near, at) > NEAR * space.pixel) return null;
    // Where the grid meets the border, if that is as near.
    const onGrid = nearestOn(ring, space.snapped(at));
    return onGrid && distance(onGrid, at) <= NEAR * space.pixel ? onGrid : near;
  };
  let points: Point[] = [];
  const { preview } = borderPreview(space, () => ({ type: "replace", points }));
  const path: Path = {
    mode: "45",
    late: false,
    most: Infinity,
    closed: false,
    border: { pull, has },
    outcome: (all) => {
      points = all;
      const at = all[all.length - 1];
      return all.length > 1 && has(at) ? preview(at) : [];
    },
  };
  const prompt = t("Modify Board Shape: begin on the border, and click on it again to finish");
  const chosen = await askForPath(space, prompt, path);
  // Without its end on the border it was canceled, as in Altium.
  if (chosen.length > 1 && has(chosen[chosen.length - 1])) {
    await change(space, () => ({ type: "border", change: { type: "replace", points: chosen } }), false);
  }
  if (going()) space.stopTool();
}

/** Whether something can give a board its shape: a 3D body, or a component, which has some. */
const hasBody = (kind: string) => kind === "3D Body" || kind === "Component";

/** Design, Board Shape, Define Board Shape from 3D Body: the selected one, or one that is chosen now. */
export async function shapeFromBody(space: Space) {
  const define = (object: number) => change(space, () => ({ type: "boardShape", objects: [object], points: [] }));
  const [only, ...others] = space.selectedObjects;
  const kind = space.selection.value?.objects[0]?.kind;
  if (only !== undefined && others.length === 0 && kind && hasBody(kind)) return void (await define(only));
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(t("Choose 3D Body"));
    if (!at) break;
    const found = await space.hit(at);
    const body = found.find((o) => o.kind === "3D Body") ?? found.find((o) => o.kind === "Component");
    if (!body) continue;
    await define(body.object);
    break;
  }
  if (going()) space.stopTool();
}

/** Lines around the border as it would be, for showing while the pointer moves. */
function borderPreview(space: Space, change: (at: Point) => BorderChange) {
  let line: [Point, Point][] = [];
  let shown: Point | null = null;
  let loading = false;
  let turned = false;
  const load = async (at: Point) => {
    loading = true;
    turned = false;
    try {
      const points = await api.borderAfter(space.place, change(at));
      line = points.map((p, i) => [p, points[(i + 1) % points.length]]);
    } catch {
      // Why it isn't possible is said when the user clicks.
      line = [];
    } finally {
      loading = false;
      shown = at;
    }
    space.redraw();
  };
  return {
    preview: (at: Point) => {
      const isNew = turned || !shown || at[0] !== shown[0] || at[1] !== shown[1];
      if (!loading && isNew) attempt(load(at));
      return line;
    },
    /** Says that it looks different now, though the pointer hasn't moved. */
    again: () => {
      turned = true;
    },
  };
}

/** How large the last corner was that was cut off, in mils. */
let cutSize = 50;

/**
 * How a corner or a side of an outline changes while it is dragged. Shift+Space goes through the modes, as in Altium,
 * and comma and period make a corner that is cut off smaller and larger.
 */
export function waysToDrag(space: Space, handle: number, isSide: boolean, control: boolean, changed: () => void) {
  let corner: CornerWay = "move";
  let side: SideWay = control ? "break" : "move";
  const prompt = () => (isSide ? SIDE_PROMPTS[side] : CORNER_PROMPTS[corner]);
  const show = () => {
    space.prompt.value = prompt();
    space.mode.value = !isSide && corner !== "move" ? length(cutSize, space.units.value) : null;
    changed();
  };
  const resize = (way: 1 | -1, fast: boolean) => () => {
    if (isSide || corner === "move") return;
    cutSize = stepped(cutSize, way, fast, space.units.value);
    show();
  };
  return {
    prompt: prompt(),
    change: (to: Point) => (isSide ? sideChange(side, handle, to) : cornerChange(corner, handle, to, cutSize)),
    /** Whether letting go where it began changes something as well. */
    counts: () => (isSide ? side === "break" : corner !== "move"),
    keys: {
      "Shift+Space": () => {
        if (isSide) side = nextSideWay(side);
        else corner = nextCornerWay(corner);
        show();
      },
      ",": resize(-1, false),
      ".": resize(1, false),
      "Shift+,": resize(-1, true),
      "Shift+.": resize(1, true),
    },
  };
}

/** Drags a corner or a side of the board's border. With Ctrl, a side gets a corner there. */
export async function reshapeBorder(space: Space, handle: number, control: boolean) {
  const isSide = handle >= (space.border?.length ?? 0) / 2;
  const { preview, again } = borderPreview(space, (at) => ways.change(at));
  const ways = waysToDrag(space, handle, isSide, control, again);
  const start = space.snapped(space.pointer.value);
  let isGone = false;
  const at = await space.choose(ways.prompt, {
    snap: true,
    preview,
    keys: {
      ...ways.keys,
      Delete: () => {
        if (isSide) return;
        isGone = true;
        space.cancelPick();
      },
    },
  });
  const moved = at && (ways.counts() || at[0] !== start[0] || at[1] !== start[1]);
  if (isGone) await change(space, () => ({ type: "border", change: { type: "remove", handle } }));
  else if (moved) await change(space, () => ({ type: "border", change: ways.change(at) }));
}

/** Where a board is held while it moves. As in Altium, that is its bottom left corner. */
async function lowerLeft(space: Space): Promise<Point> {
  const handles = await api.border(space.place);
  return [Math.min(...handles.map((h) => h[0])), Math.min(...handles.map((h) => h[1]))];
}

/** Design, Board Shape, Move Board: the board goes along with the pointer, with everything on it. */
export async function moveBoard(space: Space) {
  const going = space.startTool();
  const from = await lowerLeft(space);
  const turns: Turn[] = [];
  const to = (at: Point): BorderChange => ({
    type: "transform",
    motions: [...turns.map((turn) => turn(from)), { type: "move", by: [at[0] - from[0], at[1] - from[1]] }],
  });
  const border = borderPreview(space, to);
  let known = 0;
  // Components can't be mirrored.
  const solid = space.info.components.length > 0;
  const moved = await float(space, {
    prompt: solid ? t("Move Board: Space rotates") : t("Move Board: Space rotates, X and Y flip"),
    from: () => from,
    edit: (motions) => ({ type: "moveBoard", motions }),
    hidesOwn: true,
    solid,
    turns,
    preview: (at) => {
      if (turns.length !== known) border.again();
      known = turns.length;
      return border.preview(at);
    },
  });
  if (going()) space.stopTool();
  if (moved?.type === "moveBoard" && moved.motions.length > 0) await change(space, () => moved, false);
}

/** Design, Board Shape, Move Board Shape: the border goes along with the pointer, and nothing on the board. */
export async function moveBorder(space: Space) {
  const going = space.startTool();
  const from = await lowerLeft(space);
  const turns: Motion[] = [];
  const to = (at: Point): BorderChange => ({
    type: "transform",
    motions: [...turns, { type: "move", by: [at[0] - from[0], at[1] - from[1]] }],
  });
  const { preview, again } = borderPreview(space, to);
  const turn = (motion: Motion) => () => {
    turns.push(motion);
    again();
  };
  const at = await space.choose(t("Move Board Shape: Space rotates, X and Y flip"), {
    snap: true,
    preview,
    keys: {
      Space: turn(turning(settings.value.rotationStep, from)),
      "Shift+Space": turn(turning(-settings.value.rotationStep, from)),
      X: turn({ type: "flipX", around: from }),
      Y: turn({ type: "flipY", around: from }),
    },
  });
  if (going()) space.stopTool();
  if (at) await change(space, () => ({ type: "border", change: to(at) }));
}
