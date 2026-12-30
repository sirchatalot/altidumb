// Design, Board Shape, Create Primitives from Board Shape: tracks and arcs along the edge of a board.

import { useState } from "react";
import type { OutlineTracks } from "./api";
import { attempt, change, dialog } from "./app";
import { Dialog } from "./dialogs";
import { t } from "./language";
import type { Space } from "./space";
import { length, parseLength } from "./units";

/** Where tracks can't be, though it is in the list of layers: pads and vias are on it. */
const MULTI_LAYER = 74;

/** What was chosen last. */
let last: Omit<OutlineTracks, "layer"> = { width: 10, cutouts: true, outside: false, replace: false };

export function OutlineDialog({ space }: { space: Space }) {
  const units = space.units.value;
  const layers = space.layers.filter((l) => l.group !== "plane" && l.id !== MULTI_LAYER);
  const isThere = layers.some((l) => l.id === space.currentLayer);
  const [layer, setLayer] = useState(isThere ? space.currentLayer : layers[0]?.id);
  const [text, setText] = useState(length(last.width, units));
  const [how, setHow] = useState(last);
  const width = parseLength(text, units);
  const accept = () => {
    if (width === null || width <= 0 || layer === undefined) return;
    last = { ...how, width };
    dialog.value = null;
    attempt(change(space, () => ({ type: "traceShape", how: { ...last, layer } })));
  };
  const option = (key: "cutouts" | "outside" | "replace", name: string) => (
    <label className="option">
      <input
        type="checkbox"
        checked={how[key]}
        onChange={(event) => setHow({ ...how, [key]: event.target.checked })}
      />
      {name}
    </label>
  );
  return (
    <Dialog title={t("Line/Arc Primitives from Board Shape")} accept={accept}>
      <label>
        {t("Width")}
        <input autoFocus value={text} onChange={(event) => setText(event.target.value)} />
      </label>
      <label>
        {t("Layer")}
        <select value={layer} onChange={(event) => setLayer(Number(event.target.value))}>
          {layers.map(({ id, name }) => (
            <option key={id} value={id}>
              {name}
            </option>
          ))}
        </select>
      </label>
      {option("cutouts", t("Include Cutouts"))}
      {option("outside", t("Route Tool Outline"))}
      {option("replace", t("Delete Existing Non-Net Lines/Arcs On Layer"))}
      <p className="hint">
        {t(
          "With Route Tool Outline, tracks and arcs lie beside the edge and touch it. Otherwise their middle is on the edge.",
        )}
      </p>
    </Dialog>
  );
}
