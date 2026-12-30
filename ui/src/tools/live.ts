// Showing what a change does while the pointer moves.

import { api, type Edit, type Point } from "../api";
import { attempt, reason } from "../app";
import { Ghost } from "../renderer";
import { type Space } from "../space";

interface Live {
  hide: readonly number[];
  /** From the pointer to where the objects are held. */
  hold?: Point;
  /** Whether to draw it like something selected, so that it stands out from copper of its layer. */
  bright?: boolean;
  layerChanged?: () => void;
  /** Whether pads and tracks attract the pointer. */
  electrical?: boolean;
  keys?: Record<string, () => void>;
  /** Whether something other than the pointer changed since the last time. */
  changed?: () => boolean;
  /** What to do if there is nothing to show, with the reason, and with null once there is. */
  failed?: (reason: string | null) => void;
}

/** Shows what a change does as the pointer moves, until the user clicks or lets go. */
export async function live(
  space: Space,
  prompt: string,
  start: Point,
  edit: (to: Point) => Edit,
  { hide, hold, bright, layerChanged, keys, electrical, changed = () => false, failed }: Live,
): Promise<Point | null> {
  let shapes: Ghost | null = null;
  let shown = start;
  let loading = false;
  let ended = false;
  const load = async (at: Point) => {
    loading = true;
    try {
      const { scene, hidden } = await api.preview(space.place, edit(at));
      if (ended) return;
      shapes = new Ghost(scene, bright);
      space.hide([...hide, ...hidden]);
      failed?.(null);
    } catch (error) {
      if (ended) return;
      if (!failed) throw error;
      shapes = null;
      space.hide(hide);
      failed(reason(error));
    } finally {
      loading = false;
    }
    shown = at;
    space.redraw();
  };
  attempt(load(start));
  const chosen = await space.choose(prompt, {
    snap: true,
    electrical,
    hide,
    hold,
    layerChanged,
    keys,
    ghost: (at) => {
      const moved = at[0] !== shown[0] || at[1] !== shown[1];
      if (!loading && (moved || changed())) attempt(load(at));
      return shapes && { shapes, from: at };
    },
  });
  ended = true;
  return chosen;
}
