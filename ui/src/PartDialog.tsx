// Place, Part on a sheet, and Place, Component on a board: chooses one from the libraries.

import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useMemo, useState } from "react";
import { api, type ListedComponent, type Place } from "./api";
import { attempt, dialog, documents, fileName, project, reason } from "./app";
import { Dialog } from "./dialogs";
import { search, textOf } from "./find";
import { set, settings } from "./settings";
import type { Space } from "./space";
import { placeComponent, placePart } from "./tools";
import { t } from "./language";

/** Every symbol or footprint of the open libraries, those of the project, and those in the user's folder. */
async function available(isBoard: boolean, folder: string) {
  const listed = project.value?.documents.filter((d) => d.exists).map((d) => d.path) ?? [];
  const open = documents.value.map((d) => d.path);
  const wanted = isBoard ? /\.(pcb|int)lib$/i : /\.(sch|int)lib$/i;
  const libraries = [...new Set([...open, ...listed])].filter((p) => wanted.test(p));
  return api.availableComponents(libraries, folder || null, isBoard);
}

/** Where the first part of a symbol is in its library. */
async function placeOf({ library, name, parts }: ListedComponent): Promise<Place> {
  const { pages } = await api.openDocument(library);
  const title = parts > 1 ? t("{name} (Part 1)", { name }) : name;
  // Integrated libraries have footprints, too.
  const page = pages.findIndex((page) => !page.board && page.name === title);
  if (page < 0) throw new Error(t("{name} isn't in {library} any more", { name, library: fileName(library) }));
  return { path: library, page };
}

/** Remembered, because parts are often placed again. */
const last = { sheet: "", board: "" };
/** What a new component is called, unless the user says so. */
let lastTexts = { designator: "Designator1", comment: "Comment" };

export function PartDialog({ space }: { space: Space }) {
  const [parts, setParts] = useState<ListedComponent[] | null>(null);
  const [unread, setUnread] = useState<string[]>([]);
  const [wrong, setWrong] = useState<string | null>(null);
  const { libraryFolder: folder } = settings.use();
  const isBoard = space.kind === "board";
  const own = isBoard ? "board" : "sheet";
  const [text, setText] = useState(last[own]);
  const [texts, setTexts] = useState(lastTexts);
  const [at, setAt] = useState(0);
  useEffect(() => {
    let isCurrent = true;
    setParts(null);
    const show = (list: ListedComponent[], unread: string[], wrong: string | null) => {
      if (!isCurrent) return;
      setParts(list);
      setUnread(unread);
      setWrong(wrong);
    };
    available(isBoard, folder)
      .then(({ components, unread }) => show(components, unread, null))
      .catch(async (error) => {
        // A folder that is gone shouldn't be in the way of the project's libraries.
        const own = await available(isBoard, "");
        show(own.components, own.unread, reason(error));
      })
      .catch((error) => show([], [], reason(error)));
    return () => void (isCurrent = false);
  }, [isBoard, folder]);
  const searched = useMemo(() => (parts ?? []).map(textOf), [parts]);
  const found = useMemo(() => search(parts ?? [], searched, text), [parts, searched, text]);
  const chosen = found[at];
  const chooseFolder = async () => {
    const chosen = await open({ directory: true, title: t("A folder with libraries") });
    if (typeof chosen !== "string") return;
    set({ libraryFolder: chosen });
    setAt(0);
  };
  const accept = (part = found[at]) => {
    if (!part || (isBoard && texts.designator.trim() === "")) return;
    last[own] = text;
    dialog.value = null;
    if (isBoard) {
      lastTexts = texts;
      const { designator, comment } = texts;
      attempt(placeComponent(space, part, designator, comment));
    } else attempt(placeOf(part).then((place) => placePart(space, place, part.parts)));
  };
  return (
    <Dialog title={isBoard ? t("Place Component") : t("Place Part")} accept={() => accept()}>
      <input
        autoFocus
        placeholder={t("Name, description, or a parameter such as value=10k")}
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
            key={`${part.library}:${part.name}`}
            className={index === at ? "chosen" : ""}
            ref={(row) => {
              if (index === at) row?.scrollIntoView({ block: "nearest" });
            }}
            onClick={() => setAt(index)}
            onDoubleClick={() => accept(part)}
          >
            {part.name}
            <small>{part.description || fileName(part.library)}</small>
          </li>
        ))}
      </ul>
      <p className="found">
        {chosen
          ? [
              [t("Library"), fileName(chosen.library)],
              ...chosen.parameters.slice(0, 12),
            ].map(([name, value], i) => (
              <span key={i}>
                {name}: <b>{value}</b>
              </span>
            ))
          : null}
      </p>
      {isBoard &&
        (["designator", "comment"] as const).map((key) => (
          <label key={key}>
            {key === "designator" ? t("Designator") : "Comment"}
            <input
              value={texts[key]}
              onChange={(event) => setTexts({ ...texts, [key]: event.target.value })}
            />
          </label>
        ))}
      <p className="hint">
        {parts === null
          ? t("Reading libraries")
          : parts.length === 0
            ? isBoard
              ? t("Open a footprint library or a project that has one, or choose a folder.")
              : t("Open a schematic library or a project that has one, or choose a folder.")
            : isBoard
              ? t("{found} of {all} footprints", { found: found.length, all: parts.length })
              : t("{found} of {all} parts", { found: found.length, all: parts.length })}
      </p>
      {wrong && <p className="wrong">{wrong}</p>}
      {unread.length > 0 && <p className="wrong">{t("Can't read {files}", { files: unread.map(fileName).join(", ") })}</p>}
      <div className="folder">
        <span title={folder}>{folder ? t("Also in {folder}", { folder }) : t("Libraries of the project, and open ones")}</span>
        <button type="button" onClick={() => attempt(chooseFolder())}>
          {folder ? t("Change...") : t("Add a Folder...")}
        </button>
        {folder && (
          <button type="button" onClick={() => set({ libraryFolder: "" })}>
            {t("Remove")}
          </button>
        )}
      </div>
    </Dialog>
  );
}
