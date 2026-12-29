// File, Smart PDF: sheets and boards as a PDF that can be searched.

import { useState } from "react";
import { api, type PdfColors, type PdfOptions } from "./api";
import { attempt, dialog, fileName, inFolder, project, report, showPanel } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { NO_VARIATIONS, variantFor } from "./variants";

const COLORS: [PdfColors, string][] = [
  ["color", "Color"],
  ["greyscale", "Greyscale"],
  ["monochrome", "Monochrome"],
];

/** What was chosen last. */
let last: PdfOptions = {
  sheetColors: "color",
  boardColors: "color",
  composite: true,
  eachLayer: false,
  bookmarks: true,
};

async function print(paths: string[], own: string | null, options: PdfOptions) {
  const { folder, files } = await api.exportPdf(paths, own, variantFor(own), options);
  const source = "Smart PDF";
  report(...files.map((name) => ({ kind: "Info" as const, text: `Generated ${inFolder(folder, name)}`, source })));
  showPanel("messages");
}

export function PdfDialog({ space }: { space: Space }) {
  const { path } = space.place;
  const open = project.value;
  // Sheets and boards that are in the project, in its order.
  const all = (open?.documents ?? [])
    .filter((d) => d.exists && (d.kind === "schematic" || d.kind === "board"))
    .map((d) => d.path);
  const isPart = all.includes(path);
  const [whole, setWhole] = useState(isPart);
  const [now, setNow] = useState(last);
  const owner = whole ? open!.path : null;
  const accept = () => {
    last = now;
    dialog.value = null;
    // Outputs of a document go to those of its project, if it has one.
    attempt(print(whole ? all : [path], owner, now), "Smart PDF");
  };
  const flag = (key: "composite" | "eachLayer" | "bookmarks", label: string) => (
    <label className="option">
      <input
        type="checkbox"
        checked={now[key]}
        onChange={(event) => setNow({ ...now, [key]: event.target.checked })}
      />
      {label}
    </label>
  );
  const colors = (key: "sheetColors" | "boardColors") => (
    <label>
      Color Mode
      <select
        value={now[key]}
        onChange={(event) => setNow({ ...now, [key]: event.target.value as PdfColors })}
      >
        {COLORS.map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </select>
    </label>
  );
  return (
    <Dialog title="Smart PDF" accept={accept}>
      <h3>Export Target</h3>
      <label className="option">
        <input type="radio" checked={whole} disabled={!isPart} onChange={() => setWhole(true)} />
        Current Project{isPart && ` (${all.length} documents)`}
      </label>
      <label className="option">
        <input type="radio" checked={!whole} onChange={() => setWhole(false)} />
        Current Document ({fileName(path)})
      </label>
      <h3>Schematics</h3>
      {colors("sheetColors")}
      {whole && <p>Variant: {variantFor(owner) ?? NO_VARIATIONS}. Parts that it leaves out get a cross.</p>}
      <h3>PCB</h3>
      {colors("boardColors")}
      {flag("composite", "A page with all layers on show")}
      {flag("eachLayer", "A page for each layer")}
      <h3>Bookmarks</h3>
      {flag("bookmarks", "Components and nets")}
    </Dialog>
  );
}
