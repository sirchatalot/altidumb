// The shape of the board.

import { api, type BorderChange, type Motion, type Point } from "../api";
import { attempt, change } from "../app";
import { settings } from "../settings";
import { type Space } from "../space";
import { askForPath, type Path } from "./draw";
import { turning } from "./items";
import { t } from "../language";

/** Design, Board Shape, Redefine Board Shape: the board becomes what the user draws. */
export async function redrawBoard(space: Space) {
  const going = space.startTool();
  const path: Path = { mode: "45", late: false, most: Infinity, closed: true };
  const points = await askForPath(space, t("Redefine Board Shape: choose its corners"), path);
  if (points.length >= 3) await change(space, () => ({ type: "boardShape", objects: [], points }), false);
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

/** Drags a corner or a side of the board's border. With Ctrl, a side gets a corner there. */
export async function reshapeBorder(space: Space, handle: number, control: boolean) {
  const count = (space.border?.length ?? 0) / 2;
  const isSide = handle >= count;
  const type = isSide && control ? "split" : "reshape";
  const to = (at: Point): BorderChange => ({ type, handle, to: at });
  const start = space.snapped(space.pointer.value);
  let isGone = false;
  const at = await space.choose(t("Edit Board Shape"), {
    snap: true,
    ...borderPreview(space, to),
    keys: {
      Delete: () => {
        if (isSide) return;
        isGone = true;
        space.cancelPick();
      },
    },
  });
  const moved = at && (type === "split" || at[0] !== start[0] || at[1] !== start[1]);
  if (isGone) await change(space, () => ({ type: "border", change: { type: "remove", handle } }));
  else if (moved) await change(space, () => ({ type: "border", change: to(at) }));
}

/** Design, Board Shape, Move Board Shape: the border goes along with the pointer, and nothing on the board. */
export async function moveBorder(space: Space) {
  const going = space.startTool();
  const handles = await api.border(space.place);
  // As in Altium, it is held at its bottom left corner.
  const from: Point = [Math.min(...handles.map((h) => h[0])), Math.min(...handles.map((h) => h[1]))];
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
