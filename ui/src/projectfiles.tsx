// File, New, Project, and what the Project menu does with the files of a project.

import { open, save as askWhere } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api } from "./api";
import { active, attempt, dialog, openPath, project, reopenProject } from "./app";
import { Dialog } from "./dialogs";
import { folderOf } from "./paths";

const FILES = ["SchDoc", "PcbDoc", "SchLib", "PcbLib", "IntLib"];

export async function newProject() {
  const path = await askWhere({
    defaultPath: "PCB_Project.PrjPcb",
    filters: [{ name: "PCB projects", extensions: ["PrjPcb"] }],
  });
  if (!path) return;
  await api.createProject(path);
  await openPath(path);
}

function current() {
  if (!project.value) throw new Error("Open a project first, or make one with File, New, Project");
  return project.value;
}

/** Makes an empty file beside the project, and adds it. */
export async function addNew(name: string, extension: string) {
  const { path } = current();
  const file = await askWhere({
    defaultPath: `${folderOf(path)}${name}.${extension}`,
    filters: [{ name: "Altium document", extensions: [extension] }],
  });
  if (!file) return;
  await api.createFile(file);
  await add(path, [file]);
  await openPath(file);
}

export async function addExisting() {
  const { path } = current();
  const files = await open({
    multiple: true,
    defaultPath: folderOf(path),
    filters: [{ name: "Altium designs", extensions: FILES }],
  });
  if (files?.length) await add(path, files);
}

async function add(path: string, files: string[]) {
  await api.addToProject(path, files);
  await reopenProject();
}

export function removeFile() {
  const { path, documents } = current();
  if (documents.length === 0) throw new Error("The project has no files");
  dialog.value = <RemoveDialog project={path} files={documents} />;
}

function RemoveDialog({ project, files }: { project: string; files: { name: string; path: string }[] }) {
  const own = active.value?.place.path;
  const [file, setFile] = useState(files.find((f) => f.path === own)?.path ?? files[0].path);
  const accept = () => {
    dialog.value = null;
    attempt(api.removeFromProject(project, file).then(reopenProject), "Remove from Project");
  };
  return (
    <Dialog title="Remove from Project" accept={accept} buttons={["Remove"]}>
      <label>
        Document
        <select autoFocus value={file} onChange={(event) => setFile(event.target.value)}>
          {files.map((f) => (
            <option key={f.path} value={f.path}>
              {f.name}
            </option>
          ))}
        </select>
      </label>
      <p className="hint">The file itself stays on your disk.</p>
    </Dialog>
  );
}
