import { useMemo, useState, type ReactNode } from "react";
import type { Kind, ProjectFile } from "../api";
import { active, attempt, documents, fileName, hierarchy, openPath, project } from "../app";
import { run } from "../commands";
import { chooseVariant, NO_VARIATIONS, variant, variants } from "../variants";

export function ProjectsPanel() {
  const open = project.use();
  const inside = hierarchy.use();
  const loose = documents.use().filter((d) => !open?.documents.some((p) => p.path === d.path));
  if (!open && loose.length === 0) {
    return (
      <div className="panel empty">
        <p>No project is open.</p>
        <button onClick={() => run("file.openProject")}>Open Project</button>
        <button onClick={() => run("file.open")}>Open File</button>
      </div>
    );
  }
  return (
    <div className="panel tree" role="tree">
      {open && (
        <Branch label={fileName(open.path)} strong>
          <ProjectFiles files={open.documents} inside={inside} />
          <Variants />
        </Branch>
      )}
      {loose.length > 0 && (
        <Branch label="Free Documents" strong>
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
    <Branch label="Variants">
      {[null, ...all.map((v) => v.name)].map((name) => (
        <div role="treeitem" key={name ?? ""} aria-selected={name === current}>
          <div
            className={`row leaf open${name === current ? " strong" : ""}`}
            title="Double click to make it current"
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
    ["Schematic Library Documents", of("symbolLibrary")],
    ["PCB Library Documents", of("footprintLibrary")],
    ["Compiled Libraries", of("integratedLibrary")],
    ["Other Documents", of(null)],
  ];
  const libraries = groups.slice(0, 3).filter(([, f]) => f.length > 0);
  const others = groups[3][1];
  return (
    <>
      <Branch label="Source Documents">
        {top.map((s) => leaf(s))}
        {of("board").map((b) => leaf(b))}
      </Branch>
      {libraries.length > 0 && (
        <Branch label="Libraries">
          {libraries.map(([label, found]) => (
            <Branch key={label} label={label}>
              {found.map((f) => leaf(f))}
            </Branch>
          ))}
        </Branch>
      )}
      {others.length > 0 && (
        <Branch label="Other Documents" closed>
          {others.map((f) => leaf(f))}
        </Branch>
      )}
    </>
  );
}

interface BranchProps {
  label: string;
  strong?: boolean;
  closed?: boolean;
  children: ReactNode;
}

function Branch({ label, strong, closed, children }: BranchProps) {
  const [open, setOpen] = useState(!closed);
  return (
    <div role="treeitem" aria-expanded={open}>
      <div className={`row${strong ? " strong" : ""}`} onClick={() => setOpen(!open)}>
        <span className="fold">{open ? "\u25be" : "\u25b8"}</span>
        {label}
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
};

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
        title={exists ? path : `${path} is missing`}
        onClick={() => usable && attempt(openPath(path), name)}
      >
        <i className={`file ${kind ? ICONS[kind] : ""}`} />
        {name}
      </div>
      {children && <div className="inside">{children}</div>}
    </div>
  );
}
