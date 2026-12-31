// Place, Embedded Board Array/Panelize: several copies of a board in a panel.

import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api, type BoardFile, type Point } from "./api";
import { attempt, change, dialog, fileName, project, reason } from "./app";
import { arrayCorners } from "./arrays";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { length, parseLength, parseNumber } from "./units";
import { t } from "./language";

/** What was chosen last. */
let last = { count: ["2", "2"], margin: [100, 100], rotation: "0" };

/** Asks where the array goes, and adds it. */
async function place(space: Space, board: BoardFile, count: Point, margin: Point, rotation: number) {
  const { document, size } = board;
  const spacing: Point = [size[0] + margin[0], size[1] + margin[1]];
  const array = { document, size, rotation, count, spacing };
  const at = await space.choose(t("Place Embedded Board Array"), {
    snap: true,
    preview: (at) => {
      const corners = arrayCorners({ ...array, at });
      return corners.map((corner, i): [Point, Point] => [corner, corners[(i + 1) % 4]]);
    },
  });
  if (at) await change(space, () => ({ type: "boardArray", array: { ...array, at } }));
}

export function ArrayDialog({ space }: { space: Space }) {
  const units = space.units.value;
  const boards = (project.value?.documents ?? [])
    .filter((d) => d.kind === "board" && d.exists && d.path !== space.place.path)
    .map((d) => d.path);
  const [path, setPath] = useState(boards[0] ?? "");
  const [count, setCount] = useState(last.count);
  const [margin, setMargin] = useState(() => last.margin.map((m) => length(m, units)));
  const [rotation, setRotation] = useState(last.rotation);
  const [error, setError] = useState("");
  const counts = count.map(Number);
  const margins = margin.map((text) => parseLength(text, units));
  const isWrong =
    !path ||
    counts.some((n) => !Number.isInteger(n) || n < 1 || n > 100) ||
    margins.includes(null) ||
    Number.isNaN(parseNumber(rotation));
  const browse = async () => {
    const filters = [{ name: t("PCB Documents"), extensions: ["PcbDoc"] }];
    const chosen = await open({ filters });
    if (chosen) setPath(chosen);
  };
  const accept = async () => {
    if (isWrong) return;
    try {
      const board = await api.boardFile(space.place.path, path);
      last = { count, margin: margins as number[], rotation };
      dialog.value = null;
      void attempt(place(space, board, counts as Point, margins as Point, parseNumber(rotation)));
    } catch (error) {
      setError(reason(error));
    }
  };
  const pair = (name: string, texts: string[], set: (texts: string[]) => void) =>
    [t("Column"), t("Row")].map((side, i) => (
      <label key={side}>
        {side} {name}
        <input
          value={texts[i]}
          onChange={(event) => set(texts.map((old, at) => (at === i ? event.target.value : old)))}
        />
      </label>
    ));
  return (
    <Dialog title={t("Embedded Board Array")} accept={() => void accept()}>
      <label>
        {t("PCB Document")}
        <select value={path} onChange={(event) => setPath(event.target.value)}>
          {!path && <option value="">{t("Choose a board")}</option>}
          {[...new Set([...boards, ...(path ? [path] : [])])].map((path) => (
            <option key={path} value={path}>
              {fileName(path)}
            </option>
          ))}
        </select>
      </label>
      <p className="buttons">
        <button type="button" onClick={() => attempt(browse())}>
          {t("Browse...")}
        </button>
      </p>
      {pair(t("Count"), count, setCount)}
      {pair(t("Margin"), margin, setMargin)}
      <label>
        {t("Rotation")}
        <input value={rotation} onChange={(event) => setRotation(event.target.value)} />
      </label>
      <p className="hint">
        {t("Margins are the space between boards. The boards have to use the same layers as the panel.")}
      </p>
      {error && (
        <p className="wrong" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
