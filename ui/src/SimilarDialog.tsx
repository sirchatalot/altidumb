import { Fragment, useState } from "react";
import { api, type Condition, type Row, type Section, type Summary } from "./api";
import { attempt, dialog, report, showPanel } from "./app";
import { Dialog } from "./dialogs";
import { ValueView } from "./panels/PropertiesPanel";
import type { Space } from "./space";
import { choiceName, rowName, t } from "./language";

/** The name of a value that is one of a few. */
function choice({ name, value, field }: Row): string | undefined {
  if (value.type !== "choice") return undefined;
  const found = field?.choices.find(([number]) => number === value.value);
  return found && choiceName(name, found[1]);
}

type Match = "Any" | "Same" | "Different";

interface SimilarProps {
  space: Space;
  /** The object to compare with. */
  model: Summary;
  sections: Section[];
}

/** Selects every object that is like another. */
export function SimilarDialog({ space, model, sections }: SimilarProps) {
  const [matches, setMatches] = useState<Record<string, Match>>({});
  const [zoom, setZoom] = useState(true);
  const [clear, setClear] = useState(true);
  const units = space.units.use();
  const rows = sections.map((section) => ({
    ...section,
    // Pins and the like are objects of their own.
    rows: section.rows.map((row) => ({ ...row, id: `${section.title}\n${row.name}` })),
  }));
  const find = async () => {
    const conditions = rows.flatMap((section) =>
      section.rows.flatMap((row): Condition[] => {
        const match = matches[row.id] ?? "Any";
        if (match === "Any") return [];
        return [{ section: section.title, row: row.name, same: match === "Same" }];
      }),
    );
    const found = await api.similar(space.place, model.object, conditions);
    const before = clear ? [] : space.selectedObjects;
    const description = await space.select([...new Set([...before, ...found])]);
    if (found.length === 0) {
      report({ kind: "Info", text: t("No objects match"), source: t("Find Similar Objects") });
      showPanel("messages");
    }
    if (zoom && description?.bounds) space.show(description.bounds);
  };
  const accept = () => {
    dialog.value = null;
    attempt(find());
  };
  return (
    <Dialog title={t("Find Similar Objects")} accept={accept}>
      <div className="table">
        <table>
          <tbody>
            <tr className="title">
              <td colSpan={3}>{t("Kind")}</td>
            </tr>
            <tr>
              <td>{t("Object Kind")}</td>
              <td>{t(model.kind)}</td>
              <td>{t("Same")}</td>
            </tr>
            {rows.map((section) => (
              <Fragment key={section.title}>
                <tr className="title">
                  <td colSpan={3}>{t(section.title)}</td>
                </tr>
                {section.rows.map((row, index) => (
                  <tr key={index}>
                    <td>{rowName(section.title, row.name)}</td>
                    <td>
                      {choice(row) ?? <ValueView value={row.value} space={space} units={units} />}
                    </td>
                    <td>
                      <select
                        aria-label={t("Match {name}", { name: rowName(section.title, row.name) })}
                        value={matches[row.id] ?? "Any"}
                        onChange={(event) =>
                          setMatches({ ...matches, [row.id]: event.target.value as Match })
                        }
                      >
                        <option value="Any">{t("Any")}</option>
                        <option value="Same">{t("Same")}</option>
                        <option value="Different">{t("Different")}</option>
                      </select>
                    </td>
                  </tr>
                ))}
              </Fragment>
            ))}
          </tbody>
        </table>
      </div>
      <label className="option">
        <input type="checkbox" checked={zoom} onChange={(e) => setZoom(e.target.checked)} />
        {t("Zoom Matching")}
      </label>
      <label className="option">
        <input type="checkbox" checked={clear} onChange={(e) => setClear(e.target.checked)} />
        {t("Clear Existing")}
      </label>
    </Dialog>
  );
}
