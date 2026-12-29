// Panels keep their size when another one opens or closes, and the documents in the middle get or give the space.
// One that opens again is as large as it was.

import type { DockviewApi, DockviewGroupPanel } from "dockview-react";

interface Size {
  width?: number;
  height?: number;
}

type Side = "left" | "right" | "below";

/** The smallest that a group can be, which is also what the layout has unless told otherwise. */
const LEAST = 100;

/** Gives a group a size that it keeps while others change. Or one side would take its space from the other. */
function hold(group: DockviewGroupPanel, size: Size) {
  const { width, height } = size;
  if (width) group.api.setConstraints({ minimumWidth: width, maximumWidth: width });
  if (height) group.api.setConstraints({ minimumHeight: height, maximumHeight: height });
  group.api.setSize(size);
}

function release(group: DockviewGroupPanel) {
  const most = Number.POSITIVE_INFINITY;
  group.api.setConstraints({ minimumWidth: LEAST, maximumWidth: most, minimumHeight: LEAST, maximumHeight: most });
}

/**
 * Watches a window's groups of panels. `sideOf` says at which side of the documents a group is, and gives nothing
 * for the documents themselves. `first` is how large they are at the start.
 */
export function keepSizes(
  layout: DockviewApi,
  sideOf: (group: DockviewGroupPanel) => Side | undefined,
  first: Record<Side, Size>,
) {
  let sizes = new Map<string, Size>();
  // The last size at each side, for a group that opens there again.
  const usual = { ...first };
  const measure = () => {
    const found = new Map<string, Size>();
    for (const group of layout.groups) {
      const side = sideOf(group);
      if (!side) continue;
      usual[side] = side === "below" ? { height: group.height } : { width: group.width };
      found.set(group.id, usual[side]);
    }
    return found;
  };
  let isRestoring = false;
  const restore = () => {
    if (isRestoring) return;
    isRestoring = true;
    const before = sizes;
    const last = { ...usual };
    // The window lays out the rest first.
    queueMicrotask(() => {
      isRestoring = false;
      const held: DockviewGroupPanel[] = [];
      for (const group of layout.groups) {
        const side = sideOf(group);
        const size = before.get(group.id) ?? (side && last[side]);
        if (size) {
          hold(group, size);
          held.push(group);
        }
      }
      for (const group of held) release(group);
      sizes = measure();
    });
  };
  layout.onDidLayoutChange(() => {
    if (!isRestoring) sizes = measure();
  });
  restore();
  layout.onDidAddGroup(restore);
  layout.onDidRemoveGroup(restore);
}
