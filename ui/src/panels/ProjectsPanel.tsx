import { useMemo, useState, type MouseEvent, type ReactNode } from "react";
import type { Kind, ProjectFile } from "../api";
import { active, attempt, close, documents, fileName, hierarchy, openPath, project, save } from "../app";
import { openAt } from "../menu";
import { projectMenu, type Entry } from "../menus";
import { addTo, removeFrom } from "../projectfiles";
import { recent, recentDocuments, recentProjects } from "../recent";
import { run } from "../commands";
import { chooseVariant, NO_VARIATIONS, variant, variants } from "../variants";
import { menuLabel, t } from "../language";
import { fileEntries } from "./StoragePanel";
import { refreshVersions, showStorage, STATES, versions } from "../versions";

export function ProjectsPanel() {
  const open = project.use();
  const inside = hierarchy.use();
  recent.use();
  const lately = [...recentProjects(), ...recentDocuments()];
  const loose = documents.use().filter((d) => !open?.documents.some((p) => p.path === d.path));
  if (!open && loose.length === 0) {
    return (
      <div className="panel empty">
        <p>{t("No project is open.")}</p>
        <button onClick={() => run("file.openProject")}>{t("Open Project")}</button>
        <button onClick={() => run("file.open")}>{t("Open File")}</button>
        <button onClick={() => run("file.newProject")}>{t("New Project")}</button>
        {lately.length > 0 && <h3>{t("Recent")}</h3>}
        <ul>
          {lately.map((path) => (
            <li key={path} title={path} onClick={() => attempt(openPath(path), fileName(path))}>
              {fileName(path)}
            </li>
          ))}
        </ul>
      </div>
    );
  }
  return (
    <div className="panel tree" role="tree">
      {open && (
        <Branch
          label={fileName(open.path)}
          mark={<StateMark path={open.path} />}
          strong
          onContextMenu={(event) => openAt(projectMenu, { x: event.clientX, y: event.clientY })}
        >
          <ProjectFiles files={open.documents} inside={inside} />
          <Variants />
        </Branch>
      )}
      {loose.length > 0 && (
        <Branch label={t("Free Documents")} strong>
          {loose.map((d) => (
            <Leaf key={d.path} path={d.path} name={d.name} kind={d.info.kind} exists />
          ))}
        </Branch>
      )}
    </div>
  );
}

/** The variants of the project. A double click makes one current, as in Altium. */
function Variants() {
  const all = variants.use();
  const current = variant.use();
  if (all.length === 0) return null;
  return (
    <Branch label={t("Variants")}>
      {[null, ...all.map((v) => v.name)].map((name) => (
        <div role="treeitem" key={name ?? ""} aria-selected={name === current}>
          <div
            className={`row leaf open${name === current ? " strong" : ""}`}
            title={t("Double click to make it current")}
            onDoubleClick={() => chooseVariant(name)}
          >
            {name ?? NO_VARIATIONS}
          </div>
        </div>
      ))}
    </Branch>
  );
}

function ProjectFiles({ files, inside }: { files: ProjectFile[]; inside: Map<string, string[]> }) {
  const of = (...kinds: (Kind | null)[]) => files.filter((f) => kinds.includes(f.kind));
  const sheets = of("schematic");
  // Sheets that are inside another one are listed below it.
  const { top, children } = useMemo(() => {
    const byName = new Map(sheets.map((s) => [s.name.toLowerCase(), s]));
    const children = new Map(
      sheets.map((s) => {
        const names = [...new Set(inside.get(s.path)?.map((n) => n.toLowerCase()) ?? [])];
        return [s.path, names.flatMap((n) => byName.get(n) ?? []).filter((c) => c !== s)];
      }),
    );
    const below = new Set([...children.values()].flat());
    const top = sheets.filter((s) => !below.has(s));
    // Sheets that contain each other would otherwise all be below something.
    return { top: top.length > 0 ? top : sheets, children };
  }, [files, inside]);

  const leaf = (file: ProjectFile, above: ProjectFile[] = []): ReactNode => (
    <Leaf key={file.path} {...file}>
      {children
        .get(file.path)
        ?.filter((c) => !above.includes(c))
        .map((c) => leaf(c, [...above, file]))}
    </Leaf>
  );
  const groups: [string, ProjectFile[]][] = [
    [t("Schematic Library Documents"), of("symbolLibrary")],
    [t("PCB Library Documents"), of("footprintLibrary")],
    [t("Compiled Libraries"), of("integratedLibrary")],
    [t("Other Documents"), of(null)],
  ];
  const libraries = groups.slice(0, 3).filter(([, f]) => f.length > 0);
  const others = groups[3][1];
  return (
    <>
      <Branch label={t("Source Documents")}>
        {top.map((s) => leaf(s))}
        {of("board", "drawing").map((b) => leaf(b))}
      </Branch>
      {libraries.length > 0 && (
        <Branch label={t("Libraries")}>
          {libraries.map(([label, found]) => (
            <Branch key={label} label={label}>
              {found.map((f) => leaf(f))}
            </Branch>
          ))}
        </Branch>
      )}
      {others.length > 0 && (
        <Branch label={t("Other Documents")} closed>
          {others.map((f) => leaf(f))}
        </Branch>
      )}
    </>
  );
}

interface BranchProps {
  label: string;
  mark?: ReactNode;
  strong?: boolean;
  closed?: boolean;
  onContextMenu?: (event: MouseEvent) => void;
  children: ReactNode;
}

function Branch({ label, mark, strong, closed, onContextMenu, children }: BranchProps) {
  const [open, setOpen] = useState(!closed);
  return (
    <div role="treeitem" aria-expanded={open}>
      <div className={`row${strong ? " strong" : ""}`} onClick={() => setOpen(!open)} onContextMenu={onContextMenu}>
        <span className="fold">{open ? "\u25be" : "\u25b8"}</span>
        {label}
        {mark}
      </div>
      {open && <div className="inside">{children}</div>}
    </div>
  );
}

const ICONS: Record<Kind, string> = {
  schematic: "sch",
  symbolLibrary: "sch",
  board: "pcb",
  footprintLibrary: "pcb",
  integratedLibrary: "lib",
  drawing: "pcb",
};

/** What can be done with a file, depending on whether it is open and in the project. */
function menuFor(path: string, usable: boolean): Entry[] {
  const document = documents.value.find((d) => d.path === path);
  const own = project.value;
  const isInProject = own?.documents.some((d) => d.path === path) ?? false;
  const entry = (label: string, act: () => Promise<unknown>): Entry => ({ label, act: () => attempt(act()) });
  const entries: Entry[] = [];
  if (!document && usable) entries.push(entry(menuLabel("&Open"), () => openPath(path)));
  if (document?.info.state) entries.push(entry(menuLabel("&Save"), () => save(path)));
  if (document) entries.push(entry(menuLabel("&Close"), () => close(path)));
  if (own && isInProject) entries.push("-", entry(menuLabel("&Remove from Project"), () => removeFrom(own.path, path)));
  // One that was never saved has no place that a project could name.
  const isSaved = /[\\/]/.test(path);
  if (own && !isInProject && isSaved) entries.push("-", entry(menuLabel("&Add to Project"), () => addTo(own.path, [path])));
  if (versions.value?.files[path]) {
    const items: Entry[] = [
      entry(menuLabel("&Refresh"), refreshVersions),
      ...fileEntries(path),
      { label: menuLabel("&Storage Manager"), act: () => showStorage(path) },
    ];
    entries.push("-", { label: menuLabel("&History & Version Control"), items });
  }
  return entries[0] === "-" ? entries.slice(1) : entries;
}

/** What Git says about a file. Nothing for one that it doesn't look after. */
function StateMark({ path }: { path: string }) {
  const state = versions.use()?.files[path];
  if (!state) return null;
  const { name, mark } = STATES[state];
  return (
    <span className={`vcs ${state}`} title={name} aria-label={name}>
      {mark}
    </span>
  );
}

interface LeafProps {
  path: string;
  name: string;
  kind: Kind | null;
  exists: boolean;
  children?: ReactNode;
}

function Leaf({ path, name, kind, exists, children }: LeafProps) {
  const current = active.use()?.place.path === path;
  const isOpen = documents.use().some((d) => d.path === path);
  const usable = exists && kind !== null;
  const state = `${current ? " current" : ""}${isOpen ? " open" : ""}${usable ? "" : " missing"}`;
  return (
    <div role="treeitem">
      <div
        className={`row leaf${state}`}
        title={exists ? path : t("{path} is missing", { path })}
        onClick={() => usable && attempt(openPath(path), name)}
        onContextMenu={(event) => openAt(menuFor(path, usable), { x: event.clientX, y: event.clientY })}
      >
        <i className={`file ${kind ? ICONS[kind] : ""}`} />
        {name}
        <StateMark path={path} />
      </div>
      {children && <div className="inside">{children}</div>}
    </div>
  );
}
