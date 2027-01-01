// Tab during interactive routing. Only Resume applies changes to the current connection.
import { useState } from "react";
import type { Conflicts } from "../api";
import { t } from "../language";
import { routingLengths, type PausedRoute } from "../routing";
import { CONFLICTS, MODES } from "../tools/route";
import { length, parseLength, type Units } from "../units";

const PAIR_MODES: readonly Conflicts[] = ["walkAround", "stop", "ignore"];

export function RouteProperties({ route, units }: { route: PausedRoute; units: Units }) {
  const [conflicts, setConflicts] = useState(route.conflicts);
  const [fields, setFields] = useState(() => ({
    width: length(route.width, units),
    gap: route.gap !== undefined ? length(route.gap, units) : "",
    diameter: length(route.via.diameter, units),
    hole: length(route.via.hole, units),
  }));
  const { sizes } = route;
  const values = routingLengths(fields, units, { ...sizes, width: route.width, via: route.via });
  const { width, diameter, hole } = values;
  const gap =
    route.isPair && route.gap !== undefined
      ? fields.gap === length(route.gap, units)
        ? route.gap
        : parseLength(fields.gap, units)
      : undefined;
  const gapValid = !route.isPair || (gap !== null && gap !== undefined && Number.isFinite(gap) && gap > 0);
  const drill = parseLength(fields.hole, units);
  const valid = width !== null && diameter !== null && hole !== null && gapValid;
  const modes = route.isPair ? PAIR_MODES : MODES;
  const field = (
    key: "width" | "diameter" | "hole",
    label: string,
    [min, max]: typeof sizes.limits,
  ) => (
    <label>
      {label}
      <input
        autoFocus={key === "width"}
        value={fields[key]}
        aria-label={label}
        aria-invalid={values[key] === null}
        onFocus={(event) => event.target.select()}
        onChange={(event) => setFields({ ...fields, [key]: event.target.value })}
      />
      <small>
        {min !== null && <span>{t("Minimum")} {length(min, units)}</span>}
        {max !== null && <span>{t("Maximum")} {length(max, units)}</span>}
      </small>
    </label>
  );
  return (
    <form
      className="panel properties route-properties"
      onSubmit={(event) => {
        event.preventDefault();
        if (valid) {
          route.resume({
            width,
            ...(route.isPair && gap !== null && gap !== undefined ? { gap } : {}),
            via: { diameter, hole },
            conflicts,
          });
        }
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") route.resume();
      }}
    >
      <h3>{route.isPair ? t("Interactive Differential Pair Routing") : t("Interactive Routing")}</h3>
      {field("width", t("Track Width"), sizes.limits)}
      {route.isPair && (
        <label>
          {t("Gap")}
          <input
            value={fields.gap}
            aria-label={t("Gap")}
            aria-invalid={!gapValid}
            onFocus={(event) => event.target.select()}
            onChange={(event) => setFields({ ...fields, gap: event.target.value })}
          />
        </label>
      )}
      <h4>{t("Via")}</h4>
      {field("diameter", t("Diameter"), sizes.diameter_limits)}
      {field("hole", t("Hole Size"), sizes.hole_limits)}
      {diameter !== null && drill !== null && drill >= diameter && (
        <p className="hint">{t("The hole must be smaller than the via.")}</p>
      )}
      <label>
        {t("Routing Conflict Resolution")}
        <select value={conflicts} onChange={(e) => setConflicts(e.target.value as Conflicts)}>
          {modes.map((key) => <option key={key} value={key}>{CONFLICTS[key]}</option>)}
        </select>
      </label>
      <p className="buttons">
        <button type="submit" className="main" disabled={!valid}>{t("Resume Routing")}</button>
        <button type="button" onClick={() => route.resume()}>{t("Cancel")}</button>
      </p>
    </form>
  );
}
