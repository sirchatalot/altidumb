// File, New, Project, and what the Project menu does with the files of a project.

import { open, save as askWhere } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api } from "./api";
import {
  active,
  attempt,
  dialog,
  openPath,
  project,
  reopenProject,
  report,
  showPanel,
  type Message,
} from "./app";
import { Dialog } from "./dialogs";
import { fileName, folderOf } from "./paths";
import type { Space } from "./space";
import { placeSheetSymbol } from "./tools";
import { t } from "./language";

const FILES = ["SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib", "PCBDwf"];

export async function newProject() {
  const path = await askWhere({
    defaultPath: "PCB_Project.PrjPcb",
    filters: [{ name: t("PCB projects"), extensions: ["PrjPcb"] }],
  });
  if (!path) return;
  await openPath(await api.createProject(path));
}

/** Altium's Import Wizard, for the one kind of design that can be imported. */
export async function importDesign() {
  const from = await open({
    title: t("KiCad Design Files"),
    filters: [{ name: t("KiCad Design Files"), extensions: ["kicad_pro", "kicad_pcb", "kicad_sch"] }],
  });
  if (typeof from !== "string") return;
  const name = fileName(from).replace(/\.[^.]*$/, "");
  const to = await askWhere({
    title: t("Import to"),
    defaultPath: `${folderOf(from)}${name}.PrjPcb`,
    filters: [{ name: t("PCB projects"), extensions: ["PrjPcb"] }],
  });
  if (!to) return;
  const [path, notes] = await api.importKicad(from, to);
  await openPath(path);
  report(...notes.map((text): Message => ({ kind: "Info", text, source: fileName(path) })));
  if (notes.length > 0) showPanel("messages");
}

function current() {
  if (!project.value) throw new Error(t("Open a project first, or make one with File, New, Project"));
  return project.value;
}

/** Makes an empty file beside the project, and adds it. */
export async function addNew(name: string, extension: string) {
  const { path } = current();
  const file = await askWhere({
    defaultPath: `${folderOf(path)}${name}.${extension}`,
    filters: [{ name: t("Altium document"), extensions: [extension] }],
  });
  if (!file) return;
  await api.createFile(file);
  await addTo(path, [file]);
  await openPath(file);
}

export async function addExisting() {
  const { path } = current();
  const files = await open({
    multiple: true,
    defaultPath: folderOf(path),
    filters: [{ name: t("Altium designs"), extensions: FILES }],
  });
  if (files?.length) await addTo(path, files);
}

export async function addTo(path: string, files: string[]) {
  await api.addToProject(path, files);
  await reopenProject();
}

/** Design, Create Sheet Symbol from Sheet: an entry for each port of a sheet that is chosen. */
export function symbolFromSheet(space: Space) {
  const sheets = current().documents.filter((d) => d.kind === "schematic" && d.exists);
  const others = sheets.filter((d) => d.path !== space.place.path);
  if (others.length === 0) throw new Error(t("The project has no other sheets"));
  dialog.value = <ChooseSheet space={space} sheets={others} />;
}

function ChooseSheet({ space, sheets }: { space: Space; sheets: { name: string; path: string }[] }) {
  const [path, setPath] = useState(sheets[0].path);
  const accept = () => {
    dialog.value = null;
    const file = fileName(path);
    const place = async () => {
      const name = file.replace(/\.[^.]*$/, "");
      await placeSheetSymbol(space, file, name, await api.sheetPorts(path));
    };
    attempt(place(), t("Create Sheet Symbol"));
  };
  return (
    <Dialog title={t("Create Sheet Symbol from Sheet")} accept={accept} buttons={[t("Place")]}>
      <label>
        {t("Sheet")}
        <select autoFocus value={path} onChange={(event) => setPath(event.target.value)}>
          {sheets.map((sheet) => (
            <option key={sheet.path} value={sheet.path}>
              {sheet.name}
            </option>
          ))}
        </select>
      </label>
      <p className="hint">{t("The symbol gets an entry for each port of the sheet. Outputs go to the right.")}</p>
    </Dialog>
  );
}

/** Design, Create Sheet from Symbol: a sheet with a port for each entry, in the folder of this one. */
export async function sheetFromSymbol(space: Space) {
  const at = await space.choose(t("Choose Sheet Symbol"));
  const object = at && (await space.objectAt(at));
  if (object === null) return;
  const symbol = await api.sheetSymbol(space.place, object);
  if (folderOf(space.place.path) === "") throw new Error(t("Save this sheet first, so that the new one can go beside it"));
  const name = fileName(symbol.file).trim();
  if (!name || name === "File Name") throw new Error(t("Type the file name of the sheet into its symbol first"));
  const file = folderOf(space.place.path) + (/\.schdoc$/i.test(name) ? name : `${name}.SchDoc`);
  await api.createSheet(file, symbol.entries);
  const own = project.value;
  if (own?.documents.some((d) => d.path === space.place.path)) await addTo(own.path, [file]);
  await openPath(file);
}

export async function removeFrom(path: string, file: string) {
  await api.removeFromProject(path, file);
  await reopenProject();
}

export function removeFile() {
  const { path, documents } = current();
  if (documents.length === 0) throw new Error(t("The project has no files"));
  dialog.value = <RemoveDialog project={path} files={documents} />;
}

function RemoveDialog({ project, files }: { project: string; files: { name: string; path: string }[] }) {
  const own = active.value?.place.path;
  const [file, setFile] = useState(files.find((f) => f.path === own)?.path ?? files[0].path);
  const accept = () => {
    dialog.value = null;
    attempt(removeFrom(project, file), t("Remove from Project"));
  };
  return (
    <Dialog title={t("Remove from Project")} accept={accept} buttons={[t("Remove")]}>
      <label>
        {t("Document")}
        <select autoFocus value={file} onChange={(event) => setFile(event.target.value)}>
          {files.map((f) => (
            <option key={f.path} value={f.path}>
              {f.name}
            </option>
          ))}
        </select>
      </label>
      <p className="hint">{t("The file itself stays on your disk.")}</p>
    </Dialog>
  );
}
