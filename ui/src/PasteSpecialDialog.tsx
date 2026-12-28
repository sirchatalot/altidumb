// Edit, Paste Special on a board: what copies have in common with what was copied.

import { useState } from "react";
import type { PasteOptions } from "./api";
import { attempt, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { paste } from "./tools";

type Flag = "onLayer" | "keepNets" | "sameDesignators" | "joinClasses";

/** What was chosen last. Altium's documentation doesn't say what is ticked at first. */
let last: Record<Flag, boolean> = {
  onLayer: false,
  keepNets: true,
  sameDesignators: false,
  joinClasses: false,
};

export function PasteSpecialDialog({ space }: { space: Space }) {
  const [now, setNow] = useState(last);
  const accept = () => {
    last = now;
    dialog.value = null;
    const { onLayer, ...others } = now;
    const how: PasteOptions = { ...others, layer: onLayer ? space.currentLayer : null };
    attempt(paste(space, false, how));
  };
  const flag = (key: Flag, label: string) => (
    <label className="option">
      <input
        type="checkbox"
        checked={now[key]}
        onChange={(event) => setNow({ ...now, [key]: event.target.checked })}
      />
      {label}
    </label>
  );
  return (
    <Dialog title="Paste Special" accept={accept}>
      <h3>Paste Attributes</h3>
      {flag("onLayer", "Paste on current layer")}
      {flag("keepNets", "Keep net name")}
      {flag("sameDesignators", "Duplicate designator")}
      {flag("joinClasses", "Add to component class")}
    </Dialog>
  );
}
