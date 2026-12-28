// Place, Part on a sheet, and Place, Component on a board: chooses one from the libraries.

import { useEffect, useMemo, useState } from "react";
import { api, type Place } from "./api";
import { attempt, dialog, documents, fileName, project } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { placeComponent, placePart } from "./tools";

interface Part {
  name: string;
  description: string;
  library: string;
  /** Its first part's page in the library. */
  place: Place;
  parts: number;
}

/** Every symbol or footprint of the open libraries and those of the project. */
async function availableParts(isBoard: boolean): Promise<Part[]> {
  const listed = project.value?.documents.filter((d) => d.exists).map((d) => d.path) ?? [];
  const open = documents.value.map((d) => d.path);
  const wanted = isBoard ? /\.(pcb|int)lib$/i : /\.(sch|int)lib$/i;
  const libraries = [...new Set([...open, ...listed])].filter((p) => wanted.test(p));
  const found: Part[] = [];
  for (const path of libraries) {
    const { pages } = await api.openDocument(path);
    pages.forEach((page, index) => {
      // Integrated libraries have both.
      if (/\.intlib$/i.test(path) && page.board !== isBoard) return;
      if (isBoard) {
        const { name, description } = page;
        const place = { path, page: index };
        found.push({ name, description, library: fileName(path), place, parts: 1 });
        return;
      }
      const [, name, part] = /^(.*?)(?: \(Part (\d+)\))?$/.exec(page.name)!;
      if (part && part !== "1") {
        found[found.length - 1].parts++;
        return;
      }
      const { description } = page;
      const place = { path, page: index };
      found.push({ name, description, library: fileName(path), place, parts: 1 });
    });
  }
  return found;
}

/** Remembered, because parts are often placed again. */
const last = { sheet: "", board: "" };
/** What a new component is called, unless the user says so. */
let lastTexts = { designator: "Designator1", comment: "Comment" };

export function PartDialog({ space }: { space: Space }) {
  const [parts, setParts] = useState<Part[] | null>(null);
  const isBoard = space.kind === "board";
  const own = isBoard ? "board" : "sheet";
  const [text, setText] = useState(last[own]);
  const [texts, setTexts] = useState(lastTexts);
  const [at, setAt] = useState(0);
  useEffect(() => void attempt(availableParts(isBoard).then(setParts)), [isBoard]);
  const found = useMemo(() => {
    const words = text.toLowerCase().split(/\s+/);
    const all = (p: Part) => `${p.name} ${p.description} ${p.library}`.toLowerCase();
    return (parts ?? []).filter((p) => words.every((word) => all(p).includes(word)));
  }, [parts, text]);
  const accept = (part = found[at]) => {
    if (!part || (isBoard && texts.designator.trim() === "")) return;
    last[own] = text;
    dialog.value = null;
    if (isBoard) {
      lastTexts = texts;
      const { designator, comment } = texts;
      const footprint = { library: part.place.path, name: part.name };
      attempt(placeComponent(space, footprint, designator, comment));
    } else attempt(placePart(space, part.place, part.parts));
  };
  return (
    <Dialog title={isBoard ? "Place Component" : "Place Part"} accept={() => accept()}>
      <input
        autoFocus
        placeholder="Search"
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setAt(0);
        }}
        onKeyDown={(event) => {
          const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
          if (!step) return;
          event.preventDefault();
          setAt(Math.max(0, Math.min(found.length - 1, at + step)));
        }}
      />
      <ul className="choices">
        {found.slice(0, 500).map((part, index) => (
          <li
            key={`${part.place.path}:${part.place.page}`}
            className={index === at ? "chosen" : ""}
            ref={(row) => {
              if (index === at) row?.scrollIntoView({ block: "nearest" });
            }}
            onClick={() => setAt(index)}
            onDoubleClick={() => accept(part)}
          >
            {part.name}
            <small>{part.description || part.library}</small>
          </li>
        ))}
      </ul>
      {isBoard &&
        (["designator", "comment"] as const).map((key) => (
          <label key={key}>
            {key === "designator" ? "Designator" : "Comment"}
            <input
              value={texts[key]}
              onChange={(event) => setTexts({ ...texts, [key]: event.target.value })}
            />
          </label>
        ))}
      <p className="hint">
        {parts === null
          ? "Reading libraries"
          : parts.length === 0
            ? isBoard
              ? "Open a footprint library, or a project that has one, to place its footprints."
              : "Open a schematic library, or a project that has one, to place its parts."
            : `${found.length} of ${parts.length} ${isBoard ? "footprints" : "parts"}`}
      </p>
    </Dialog>
  );
}
