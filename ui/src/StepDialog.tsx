// File, Export, STEP 3D: a board with its parts, for mechanical design.

import { save as askWhere } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api } from "./api";
import { attempt, dialog, fileName, report, showPanel, type Message } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { length, parseLength } from "./units";
import { t } from "./language";

/** What was chosen last. Smaller holes are mostly vias, which nobody needs in a mechanical drawing. */
let last = { parts: true, smallestHole: 0.6 / 0.0254 };

async function save(space: Space, how: typeof last) {
  const { place } = space;
  const to = await askWhere({
    defaultPath: place.path.replace(/\.[^.\\/]*$/, "") + ".step",
    filters: [{ name: t("STEP files"), extensions: ["step", "stp"] }],
  });
  if (!to) return;
  const source = t("Export STEP");
  const warnings = await api.exportStep(place, to, how);
  report(
    ...warnings.map((text): Message => ({ kind: "Warning", text, source })),
    { kind: "Info", text: t("Exported {to}", { to: fileName(to) }), source },
  );
  showPanel("messages");
}

export function StepDialog({ space }: { space: Space }) {
  const units = space.units.use();
  const [parts, setParts] = useState(last.parts);
  const [hole, setHole] = useState(length(last.smallestHole, units));
  const smallestHole = parseLength(hole, units);
  const isWrong = smallestHole === null || smallestHole < 0;
  const accept = () => {
    if (isWrong) return;
    last = { parts, smallestHole };
    dialog.value = null;
    attempt(save(space, last), t("Export STEP"));
  };
  return (
    <Dialog title={t("Export STEP")} accept={accept} buttons={[t("Export...")]}>
      <label className="option">
        <input type="checkbox" checked={parts} onChange={(event) => setParts(event.target.checked)} />
        {t("Components with their 3D bodies")}
      </label>
      <label>
        {t("Smallest Hole")}
        <input value={hole} aria-invalid={isWrong} onChange={(event) => setHole(event.target.value)} />
      </label>
      <p className={isWrong ? "wrong" : "hint"}>
        {isWrong ? t("The smallest hole isn't a length") : t("Smaller holes are left out. 0 takes all, which makes a large file.")}
      </p>
    </Dialog>
  );
}
