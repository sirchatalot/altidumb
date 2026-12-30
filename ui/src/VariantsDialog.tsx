// Project, Variants: Altium's Variant Management. Parts above, with a column for each variant, and the
// parameters of the chosen one below.

import { useMemo, useState } from "react";
import { api, type Fitting, type ProjectPart, type Variant } from "./api";
import { attempt, dialog, fileName, reopenProject, reason } from "./app";
import { Dialog } from "./dialogs";
import { t } from "./language";

const FITTINGS: [Fitting, string][] = [
  ["fitted", t("Fitted")],
  ["notFitted", t("Not Fitted")],
];

const isSame = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** What a variant says about a part. Ids stay when designators change. */
const variationOf = (variant: Variant, part: ProjectPart) =>
  variant.variations.find((v) => v.id !== "" && isSame(v.id, part.id)) ??
  variant.variations.find((v) => isSame(v.designator, part.designator));

const valueOf = (variant: Variant, part: ProjectPart, name: string) =>
  variant.parameters.find((p) => isSame(p.designator, part.designator) && isSame(p.name, name))?.value;

export function VariantsDialog(props: { path: string; parts: ProjectPart[]; variants: Variant[] }) {
  const { path, parts, variants } = props;
  const [now, setNow] = useState(variants);
  const [filter, setFilter] = useState("");
  const [onlyVaried, setOnlyVaried] = useState(false);
  const [at, setAt] = useState(0);
  /** The variant that the buttons are about. */
  const [column, setColumn] = useState(0);
  const [error, setError] = useState("");
  const change = (index: number, changed: Partial<Variant>) =>
    setNow(now.map((v, i) => (i === index ? { ...v, ...changed } : v)));

  const isVaried = (part: ProjectPart) =>
    now.some(
      (v) => variationOf(v, part) || v.parameters.some((p) => isSame(p.designator, part.designator)),
    );
  const shown = useMemo(() => {
    const words = filter.toLowerCase().split(/\s+/);
    const all = (p: ProjectPart) => `${p.designator} ${p.comment} ${p.document}`.toLowerCase();
    return parts.filter((p) => words.every((w) => all(p).includes(w)) && (!onlyVaried || isVaried(p)));
  }, [parts, filter, onlyVaried, now]);
  const part = shown[at];

  const fit = (index: number, part: ProjectPart, fitting: Fitting) => {
    const variant = now[index];
    const known = variationOf(variant, part);
    const others = variant.variations.filter((v) => v !== known);
    const { designator, id } = part;
    // Those that are fitted aren't listed, unless the file has more to say about them.
    if (fitting === "fitted") {
      // The values of an alternate part go with it.
      const isOther = known?.fitting === "alternate";
      const parameters = variant.parameters.filter((p) => !isOther || !isSame(p.designator, designator));
      return change(index, { variations: others, parameters });
    }
    const changed = known && { ...known, fitting };
    const variations = changed
      ? variant.variations.map((v) => (v === known ? changed : v))
      : [...variant.variations, { designator, id, fitting, rest: "" }];
    change(index, { variations });
  };
  const vary = (index: number, part: ProjectPart, name: string, value: string, usual: string) => {
    const variant = now[index];
    const { designator } = part;
    const isIt = (p: Variant["parameters"][number]) =>
      isSame(p.designator, designator) && isSame(p.name, name);
    const isKnown = variant.parameters.some(isIt);
    if (value === usual) change(index, { parameters: variant.parameters.filter((p) => !isIt(p)) });
    else if (isKnown) {
      change(index, { parameters: variant.parameters.map((p) => (isIt(p) ? { ...p, value } : p)) });
    } else change(index, { parameters: [...variant.parameters, { designator, name, value }] });
  };

  const add = (like?: Variant) => {
    const base = like ? `${like.name} Copy` : `Variant of ${fileName(path).replace(/\.[^.]*$/, "")}`;
    let name = base;
    for (let n = 2; now.some((v) => isSame(v.name, name)); n++) name = `${base} ${n}`;
    const { variations = [], parameters = [] } = like ?? {};
    setNow([...now, { number: null, name, variations, parameters }]);
    setColumn(now.length);
  };
  const remove = () => {
    setNow(now.filter((_, i) => i !== column));
    setColumn(Math.max(0, column - 1));
  };
  const accept = async () => {
    const names = now.map((v) => v.name.trim().toLowerCase());
    if (names.includes("")) return setError(t("Each variant needs a name"));
    if (new Set(names).size < names.length) return setError(t("Two variants have the same name"));
    try {
      if (JSON.stringify(now) !== JSON.stringify(variants)) {
        await api.setProjectVariants(path, now);
        await reopenProject();
      }
      dialog.value = null;
    } catch (problem) {
      setError(reason(problem));
    }
  };

  return (
    <Dialog title={t("Variant Management for {path}", { path: fileName(path) })} wide accept={() => void attempt(accept())}>
      <div className="variant-tools">
        <input placeholder={t("Filter")} value={filter} onChange={(e) => (setFilter(e.target.value), setAt(0))} />
        <label className="option">
          <input
            type="checkbox"
            checked={onlyVaried}
            onChange={(e) => (setOnlyVaried(e.target.checked), setAt(0))}
          />
          {t("Only varied components")}
        </label>
        <button type="button" onClick={() => add()}>
          {t("Add Variant")}
        </button>
        <button type="button" disabled={now.length === 0} onClick={() => add(now[column])}>
          {t("Copy Variant")}
        </button>
        <button type="button" disabled={now.length === 0} onClick={remove}>
          {t("Delete Variant")}
        </button>
      </div>
      <div className="table variants">
        <table>
          <thead>
            <tr>
              <th>{t("Designator")}</th>
              <th>{t("Comment")}</th>
              <th>{t("Document")}</th>
              {now.map((variant, i) => (
                <th key={i} className={i === column ? "chosen" : ""}>
                  <input
                    aria-label={t("Name of variant {number}", { number: i + 1 })}
                    value={variant.name}
                    onFocus={() => setColumn(i)}
                    onChange={(event) => change(i, { name: event.target.value })}
                  />
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {shown.slice(0, 500).map((p, row) => (
              <tr key={p.id || p.designator} className={row === at ? "chosen" : ""} onClick={() => setAt(row)}>
                <td>{p.designator}</td>
                <td>{p.comment}</td>
                <td>{p.document}</td>
                {now.map((variant, i) => {
                  const fitting = variationOf(variant, p)?.fitting ?? "fitted";
                  return (
                    <td key={i}>
                      <select
                        aria-label={t("{designator} in {name}", { designator: p.designator, name: variant.name })}
                        className={fitting}
                        value={fitting}
                        onFocus={() => setColumn(i)}
                        onChange={(event) => fit(i, p, event.target.value as Fitting)}
                      >
                        {FITTINGS.map(([value, label]) => (
                          <option key={value} value={value}>
                            {label}
                          </option>
                        ))}
                        {fitting === "alternate" && <option value="alternate">{t("Alternate Part")}</option>}
                      </select>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="hint">
        {shown.length > 500
          ? t("{shown} of {all} components. Use the filter to see those after the first 500", { shown: shown.length, all: parts.length })
          : t("{shown} of {all} components", { shown: shown.length, all: parts.length })}
      </p>
      <h3>{part ? t("Component Parameters of {part}", { part: part.designator }) : t("Component Parameters")}</h3>
      <div className="table variant-parameters">
        <table>
          <thead>
            <tr>
              <th>{t("Parameter Name")}</th>
              <th>{t("Original Value")}</th>
              {now.map((variant, i) => (
                <th key={i}>{variant.name}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {part?.parameters.map(([name, usual]) => (
              <tr key={name}>
                <td>{name}</td>
                <td>{usual}</td>
                {now.map((variant, i) => {
                  const own = valueOf(variant, part, name);
                  return (
                    <td key={i}>
                      <input
                        aria-label={t("{name} in {name2}", { name, name2: variant.name })}
                        className={own === undefined ? "" : "varied"}
                        value={own ?? usual}
                        onChange={(event) => vary(i, part, name, event.target.value, usual)}
                      />
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {error && <p className="error">{error}</p>}
    </Dialog>
  );
}
