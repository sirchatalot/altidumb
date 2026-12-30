import type { Project } from "./api";

/** The last part of a path, on any system. */
export const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** What comes before the name, with the mark after it. */
export const folderOf = (path: string) => path.slice(0, path.length - fileName(path).length);

/** Resolve a sheet symbol against its own project. Never follow an arbitrary path from a loose sheet. */
export function childSheet(parent: string, file: string, project: Project | null): string | null {
  const relative = file.trim().replaceAll("\\", "/").replace(/^\.\//, "");
  if (!/\.schdoc$/i.test(relative)) return null;
  const name = fileName(relative);
  const beside = folderOf(parent) + name;
  if (project?.documents.some((d) => d.path === parent)) {
    const matches = project.documents.filter((d) =>
      d.kind === "schematic" && fileName(d.path).toLowerCase() === name.toLowerCase(),
    );
    const want = (folderOf(parent).replaceAll("\\", "/") + relative).toLowerCase();
    const exact = matches.find((d) => d.path.replaceAll("\\", "/").toLowerCase() === want);
    if (exact) return exact.path;
    if (matches.length === 1) return matches[0].path;
    if (matches.length > 1) return null;
  }
  return relative === name && folderOf(parent) ? beside : null;
}
