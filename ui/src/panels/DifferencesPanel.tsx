// What differs between two revisions of a document. The document itself shows both, with what changed in color.

import type { RevisionDifference } from "../api";
import { active, attempt, goTo } from "../app";
import { rowName, t, told } from "../language";
import type { Units } from "../units";
import { CHANGES, placesOf } from "../revisions";
import { comparisons } from "../versions";
import { ValueView } from "./PropertiesPanel";

export function DifferencesPanel() {
  const all = comparisons.use();
  const space = active.use();
  const found = space && all[space.place.path];
  if (!found) {
    return <p className="panel empty">{t("To see what changed in a file, choose Compare in the Storage Manager.")}</p>;
  }
  const { differences, has_more: hasMore, path } = found;
  const units = space.units.value;
  const headings = [...new Set(differences.map((d) => d.heading))];
  return (
    <div className="panel differences">
      <p className="legend">
        <i className="added" /> {t("Added")} <i className="removed" /> {t("Removed, or where it was")} <i className="modified" />{" "}
        {t("Changed")}
      </p>
      {differences.length === 0 && (
        <p>
          {hasMore
            ? t("The files differ, but in nothing that Altidumb shows.")
            : t("There are no differences.")}
        </p>
      )}
      {headings.map((heading) => {
        const own = differences.filter((d) => d.heading === heading);
        return (
          <section key={heading}>
            <h4>
              {told(heading)} ({own.length})
            </h4>
            {own.map((difference, index) => (
              <Line key={index} difference={difference} path={path} units={units} />
            ))}
          </section>
        );
      })}
    </div>
  );
}

function Line({ difference, path, units }: { difference: RevisionDifference; path: string; units: Units }) {
  const { change, kind, name, details, objects, page, area } = difference;
  const show = () => {
    const place = { path, page };
    attempt(goTo(place, placesOf(difference), undefined, area ?? undefined), t("Differences"));
  };
  return (
    <div className="difference">
      <button className="link" onClick={show}>
        <span className={`change ${change}`}>{CHANGES[change]}</span> {told(kind)} <b>{name}</b>
        {objects.length > 1 && difference.heading === "Objects" && ` \u00d7 ${objects.length}`}
      </button>
      {details.length > 0 && (
        <ul>
          {details.map((detail, index) => (
            <li key={index}>
              {detail.part && `${told(detail.part[0])} ${detail.part[1]} `}
              {detail.part && !detail.before && !detail.after ? told(detail.name) : rowName(kind, detail.name)}
              {(detail.before || detail.after) && ": "}
              {detail.before && (
                <del>
                  <ValueView value={detail.before} space={null} units={units} />
                </del>
              )}
              {detail.before && detail.after && " \u2192 "}
              {detail.after && (
                <ins>
                  <ValueView value={detail.after} space={null} units={units} />
                </ins>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
