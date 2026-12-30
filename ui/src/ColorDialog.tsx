// Choosing colors, and giving them to nets.

import { useState } from "react";
import { api, type Rgb } from "./api";
import { change, dialog } from "./app";
import { Dialog } from "./dialogs";
import { fromHex, hex, NET_COLORS } from "./colors";
import { areColorsShown, colorSetting, pending, project } from "./netcolors";
import { set } from "./settings";
import type { Space } from "./space";
import { t } from "./language";

/** View, Net Color Override: shows the colors, or hides them. */
export function toggleNetColors(space: Space) {
  set({ [colorSetting(space.editor)]: !areColorsShown(space.editor) });
  space.redraw();
}

/** Asks for any color. Gives null if the user cancels. */
export function askForColor(start: Rgb): Promise<Rgb | null> {
  return new Promise((resolve) => {
    const answer = (color: Rgb | null) => {
      dialog.value = null;
      resolve(color);
    };
    dialog.value = <ColorDialog start={start} answer={answer} />;
  });
}

function ColorDialog({ start, answer }: { start: Rgb; answer: (color: Rgb | null) => void }) {
  const [color, setColor] = useState(start);
  return (
    <Dialog title={t("Choose Color")} accept={() => answer(color)} onClose={() => answer(null)}>
      <p>
        {NET_COLORS.map(([name, own]) => (
          <button
            key={name}
            type="button"
            title={t(name.replace("&", ""))}
            aria-pressed={hex(own) === hex(color)}
            onClick={() => setColor(own)}
          >
            <i className="swatch" style={{ background: hex(own) }} />
          </button>
        ))}
      </p>
      <label>
        {t("Color")}
        <input
          type="color"
          value={hex(color)}
          onChange={(event) => setColor(fromHex(event.target.value))}
        />
      </label>
    </Dialog>
  );
}

function needsProject(): string {
  if (project === null) throw t("Colors of nets are kept in a project. Open the one that this sheet is in first");
  return project;
}

/**
 * View, Set Net Colors: gives the nets that are clicked a color, or takes it away, until the user cancels.
 * They are written into the project at the end, as one change.
 */
export async function colorNets(space: Space, color: Rgb | null) {
  const own = needsProject();
  if (!areColorsShown(space.editor)) toggleNetColors(space);
  const going = space.startTool();
  try {
    while (going()) {
      const at = await space.choose(color ? t("Choose Net to Color") : t("Choose Net to Clear"));
      if (!at) break;
      const found = (await space.hit(at)).find((o) => o.net !== null);
      if (!found) continue;
      const names = await api.projectNets(own, space.place.path, found.object);
      for (const name of names) pending.set(name, color);
      await space.readColors();
    }
  } finally {
    if (pending.size > 0) await api.setNetColors(own, [...pending]);
    pending.clear();
  }
  await space.readColors();
}

/** View, Set Net Colors, Clear All Net Colors: for all sheets of the project. */
export async function clearNetColors(space: Space) {
  await api.clearNetColors(needsProject());
  await space.readColors();
}

/** PCB panel, Change Net Color: asks for the color of a net on a board. */
export async function changeNetColor(space: Space, net: string) {
  const now = space.info.nets.find((n) => n.name === net)?.color;
  const color = await askForColor(now ?? NET_COLORS[0][1]);
  if (color) await change(space, () => ({ type: "netColors", nets: [net], color, recolor: true }), false);
}

/** PCB panel, Display Override: shows the copper of nets in their color, or in that of its layer. */
export const overrideNets = (space: Space, nets: string[], shown: boolean) =>
  change(space, () => (nets.length > 0 ? { type: "netColors", nets, shown } : null), false);
