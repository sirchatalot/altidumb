// File, Smart PDF: sheets and boards as a PDF that can be searched. File, Print: the same on paper.

import { useState } from "react";
import { api, type PdfColors, type PdfOptions } from "./api";
import { attempt, dialog, fileName, inFolder, project, report, showPanel } from "./app";
import { Dialog } from "./dialogs";
import { last, PAPERS, toOptions } from "./papers";
import type { Space } from "./space";
import { NO_VARIATIONS, variantFor } from "./variants";
import { t } from "./language";

const COLORS: [PdfColors, string][] = [
  ["color", t("Color")],
  ["greyscale", t("Greyscale")],
  ["monochrome", t("Monochrome")],
];

async function print(paths: string[], own: string | null, options: PdfOptions) {
  const { folder, files } = await api.exportPdf(paths, own, variantFor(own), options);
  const source = t("Smart PDF");
  report(...files.map((name) => ({ kind: "Info" as const, text: t("Generated {file}", { file: inFolder(folder, name) }), source })));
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
    if (printing) attempt(api.printDocuments(paths, owner, variantFor(owner), options), t("Print"));
    else attempt(print(paths, owner, options), t("Smart PDF"));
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
      {t("Color Mode")}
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
    <Dialog title={printing ? t("Print") : t("Smart PDF")} buttons={[printing ? t("Preview and Print") : t("OK")]} accept={accept}>
      <h3>{printing ? t("Documents") : t("Export Target")}</h3>
      <label className="option">
        <input type="radio" checked={whole} disabled={!isPart} onChange={() => setWhole(true)} />
        {isPart ? t("Current Project ({count} documents)", { count: all.length }) : t("Current Project")}
      </label>
      <label className="option">
        <input type="radio" checked={!whole} onChange={() => setWhole(false)} />
        {t("Current Document ({name})", { name: fileName(path) })}
      </label>
      <h3>{printing ? t("Printer Paper") : t("Page")}</h3>
      <label>
        {t("Size")}
        <select value={now.size ?? ""} onChange={(event) => setNow({ ...now, size: event.target.value || null })}>
          {!printing && <option value="">{t("As large as the drawing")}</option>}
          {Object.keys(PAPERS).map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </label>
      {now.size && (
        <>
          <label>
            {t("Scale Mode")}
            <select
              value={now.fits ? "fit" : "scaled"}
              onChange={(event) => setNow({ ...now, fits: event.target.value === "fit" })}
            >
              <option value="fit">{t("Fit Document On Page")}</option>
              <option value="scaled">{t("Scaled Print")}</option>
            </select>
          </label>
          {!now.fits && (
            <label>
              {t("Scale (%)")}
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
              ? t("Pages are turned so that each drawing is as large as it can be.")
              : t("At 100 %, things have their real size. What is larger than a page goes on several, to put together.")}
          </p>
        </>
      )}
      <h3>{t("Schematics")}</h3>
      {colors("sheetColors")}
      {whole && <p>{t("Variant: {name}. Parts that it leaves out get a cross.", { name: variantFor(owner) ?? NO_VARIATIONS })}</p>}
      <h3>{t("PCB")}</h3>
      {colors("boardColors")}
      {flag("composite", t("A page with all layers on show"))}
      {flag("eachLayer", t("A page for each layer"))}
      {printing ? (
        <p>
          {t("This opens the pages in your program for PDFs. Print them there, at 100 % or “actual size”, so that the scale stays right.")}
        </p>
      ) : (
        <>
          <h3>{t("Bookmarks")}</h3>
          {flag("bookmarks", t("Components and nets"))}
        </>
      )}
    </Dialog>
  );
}
