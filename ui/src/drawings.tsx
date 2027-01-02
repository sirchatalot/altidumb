// Draftsman documents: starting one for a board, and bringing it up to date.

import { useState } from "react";
import type { DrawingStart } from "./api";
import { attempt, boards, dialog, fileName, importBoard, newDrawing, project, save } from "./app";
import { Dialog } from "./dialogs";
import { t } from "./language";
import { addTo } from "./projectfiles";
import type { Space } from "./space";

const STARTS: [DrawingStart, string, string][] = [
  ["fabrication", t("Fabrication"), t("The holes, the layer stack, the size and every layer of copper")],
  ["assembly", t("Assembly"), t("Both sides with their components, and the bill of materials")],
  ["blank", t("Blank"), t("An empty sheet")],
];

/** File, New, Draftsman Document. */
export function NewDrawingDialog({ joins = false }: { joins?: boolean }) {
  const all = boards();
  const [board, setBoard] = useState(all[0] ?? "");
  const [start, setStart] = useState<DrawingStart>(all.length > 0 ? "fabrication" : "blank");
  const accept = () => {
    dialog.value = null;
    attempt(make(start, board || null, joins), t("New Draftsman Document"));
  };
  return (
    <Dialog title={t("New Draftsman Document")} accept={accept}>
      <h3>{t("Template")}</h3>
      {STARTS.map(([value, name, about]) => (
        <label key={value} className="option">
          <input
            type="radio"
            checked={start === value}
            disabled={all.length === 0 && value !== "blank"}
            onChange={() => setStart(value)}
          />
          {name}: {about}
        </label>
      ))}
      <BoardChoice all={all} board={board} choose={setBoard} />
      {all.length === 0 && <p>{t("Open a board or its project first to have it drawn.")}</p>}
    </Dialog>
  );
}

function BoardChoice({ all, board, choose }: { all: string[]; board: string; choose: (path: string) => void }) {
  if (all.length === 0) return null;
  return (
    <label>
      {t("PCB")}
      <select value={board} onChange={(event) => choose(event.target.value)}>
        {all.map((path) => (
          <option key={path} value={path}>
            {fileName(path)}
          </option>
        ))}
      </select>
    </label>
  );
}

async function make(start: DrawingStart, board: string | null, joins: boolean) {
  const path = await newDrawing(start, board);
  const own = project.value?.path;
  if (!joins || !own) return;
  const saved = await save(path, true);
  if (saved) await addTo(own, [saved]);
}

/** Tools, Import Changes: asks which board only if there are several. */
export async function importChanges(space: Space) {
  const all = boards();
  if (all.length === 0) throw new Error(t("Open the board of this drawing, or its project, first."));
  if (all.length === 1) return importBoard(space, all[0]);
  dialog.value = <ImportDialog space={space} all={all} />;
}

function ImportDialog({ space, all }: { space: Space; all: string[] }) {
  const [board, setBoard] = useState(all[0]);
  const accept = () => {
    dialog.value = null;
    attempt(importBoard(space, board), t("Import Changes"));
  };
  return (
    <Dialog title={t("Import Changes")} accept={accept}>
      <BoardChoice all={all} board={board} choose={setBoard} />
    </Dialog>
  );
}
