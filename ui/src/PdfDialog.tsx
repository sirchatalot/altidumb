// File, Smart PDF: sheets and boards as a PDF that can be searched. File, Print: the same on paper.

import { useState } from "react";
import { api, type PdfColors, type PdfOptions } from "./api";
import { attempt, dialog, fileName, inFolder, project, report, showPanel } from "./app";
import { Dialog } from "./dialogs";
import { last, PAPERS, toOptions } from "./papers";
import type { Space } from "./space";
import { NO_VARIATIONS, variantFor } from "./variants";

const COLORS: [PdfColors, string][] = [
  ["color", "Color"],
  ["greyscale", "Greyscale"],
  ["monochrome", "Monochrome"],
];

async function print(paths: string[], own: string | null, options: PdfOptions) {
  const { folder, files } = await api.exportPdf(paths, own, variantFor(own), options);
  const source = "Smart PDF";
  report(...files.map((name) => ({ kind: "Info" as const, text: `Generated ${inFolder(folder, name)}`, source })));
  showPanel("messages");
}

export function PdfDialog({ space, printing = false }: { space: Space; printing?: boolean }) {
  const purpose = printing ? "paper" : "pdf";
  const { path } = space.place;
  const open = project.value;
  // Sheets and boards that are in the project, in its order.
  const all = (open?.documents ?? [])
    .filter((d) => d.exists && (d.kind === "schematic" || d.kind === "board"))
    .map((d) => d.path);
  const isPart = all.includes(path);
  const [whole, setWhole] = useState(isPart && !printing);
  const [now, setNow] = useState(last[purpose]);
  const owner = whole ? open!.path : null;
  const accept = () => {
    last[purpose] = now;
    dialog.value = null;
    // Outputs of a document go to those of its project, if it has one.
    const [paths, options] = [whole ? all : [path], toOptions(now)];
    if (printing) attempt(api.printDocuments(paths, owner, variantFor(owner), options), "Print");
    else attempt(print(paths, owner, options), "Smart PDF");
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
    <Dialog title={printing ? "Print" : "Smart PDF"} buttons={[printing ? "Preview and Print" : "OK"]} accept={accept}>
      <h3>{printing ? "Documents" : "Export Target"}</h3>
      <label className="option">
        <input type="radio" checked={whole} disabled={!isPart} onChange={() => setWhole(true)} />
        Current Project{isPart && ` (${all.length} documents)`}
      </label>
      <label className="option">
        <input type="radio" checked={!whole} onChange={() => setWhole(false)} />
        Current Document ({fileName(path)})
      </label>
      <h3>{printing ? "Printer Paper" : "Page"}</h3>
      <label>
        Size
        <select value={now.size ?? ""} onChange={(event) => setNow({ ...now, size: event.target.value || null })}>
          {!printing && <option value="">As large as the drawing</option>}
          {Object.keys(PAPERS).map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </label>
      {now.size && (
        <>
          <label>
            Scale Mode
            <select
              value={now.fits ? "fit" : "scaled"}
              onChange={(event) => setNow({ ...now, fits: event.target.value === "fit" })}
            >
              <option value="fit">Fit Document On Page</option>
              <option value="scaled">Scaled Print</option>
            </select>
          </label>
          {!now.fits && (
            <label>
              Scale (%)
              <input
                type="number"
                min={10}
                max={2000}
                step="any"
                required
                value={now.scale || ""}
                onChange={(event) => setNow({ ...now, scale: event.target.valueAsNumber || 0 })}
              />
            </label>
          )}
          <p>
            {now.fits
              ? "Pages are turned so that each drawing is as large as it can be."
              : "At 100 %, things have their real size. What is larger than a page goes on several, to put together."}
          </p>
        </>
      )}
      <h3>Schematics</h3>
      {colors("sheetColors")}
      {whole && <p>Variant: {variantFor(owner) ?? NO_VARIATIONS}. Parts that it leaves out get a cross.</p>}
      <h3>PCB</h3>
      {colors("boardColors")}
      {flag("composite", "A page with all layers on show")}
      {flag("eachLayer", "A page for each layer")}
      {printing ? (
        <p>
          This opens the pages in your program for PDFs. Print them there, at 100 % or “actual size”, so that the
          scale stays right.
        </p>
      ) : (
        <>
          <h3>Bookmarks</h3>
          {flag("bookmarks", "Components and nets")}
        </>
      )}
    </Dialog>
  );
}
