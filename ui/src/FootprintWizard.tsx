// Tools, IPC Compliant Footprint Wizard. One window instead of Altium's many steps, with a picture that
// follows what is typed.

import { useEffect, useState } from "react";
import { api, type Designed } from "./api";
import { attempt, change, dialog, reason } from "./app";
import { Dialog } from "./dialogs";
import { COMMON, complete, FAMILIES, starting, type Family, type Goals, type Package, type Range, type RangeKey } from "./packages";
import type { Space } from "./space";
import { t, told } from "./language";

const DENSITIES: [Package["density"], string][] = [
  ["least", t("Level C - High density (L)")],
  ["nominal", t("Level B - Medium density (N)")],
  ["most", t("Level A - Low density (M)")],
];

const GOALS: [keyof Goals, string][] = [
  ["toe", t("Toe Fillet")],
  ["heel", t("Heel Fillet")],
  ["side", t("Side Fillet")],
  ["courtyard", t("Courtyard Excess")],
];

/** The last one, so that a second footprint of the same kind needs less typing. */
let last: Package = starting("sop");

/** A number that may be half typed. */
function Millimeters(props: { value: number; label: string; set: (value: number) => void; whole?: boolean }) {
  const { value, label, set, whole } = props;
  return (
    <input
      type="number"
      step={whole ? 1 : "any"}
      aria-label={label}
      value={Number.isNaN(value) ? "" : value}
      onChange={(event) => set(event.target.valueAsNumber)}
    />
  );
}

export function FootprintWizard({ space }: { space: Space }) {
  const [own, setOwn] = useState(last);
  const [made, setMade] = useState<Designed | null>(null);
  const [problem, setProblem] = useState("");
  /** What was typed instead of the suggested name and description. */
  const [name, setName] = useState<string | null>(null);
  const [about, setAbout] = useState<string | null>(null);
  const family = FAMILIES[own.family];
  const isLand = !["bga", "dip", "header"].includes(own.family);

  useEffect(() => {
    let isCurrent = true;
    // Not for each key, while somebody is typing.
    const timer = setTimeout(async () => {
      if (JSON.stringify(own, (_, v) => (Number.isNaN(v) ? "?" : v)).includes('"?"')) {
        return setProblem(t("A number is missing"));
      }
      try {
        const found = await api.designFootprint(complete(own));
        if (isCurrent) [setMade(found), setProblem("")];
      } catch (error) {
        if (isCurrent) setProblem(reason(error));
      }
    }, 120);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [own]);

  const set = (changed: Partial<Package>) => setOwn({ ...own, ...changed });
  const start = (kind: Family) => {
    const { density, tolerances, rounded, courtyard, assembly, model, silkscreen } = own;
    setOwn({ ...starting(kind), density, tolerances, rounded, courtyard, assembly, model, silkscreen });
    setName(null);
    setAbout(null);
  };
  const range = (key: RangeKey, label: string) => {
    const change = (part: Partial<Range>) => set({ [key]: { ...own[key], ...part } });
    return (
      <tr key={key}>
        <td>{label}</td>
        <td>
          <Millimeters label={t("{label}, minimum", { label })} value={own[key].min} set={(min) => change({ min })} />
        </td>
        <td>
          <Millimeters label={t("{label}, maximum", { label })} value={own[key].max} set={(max) => change({ max })} />
        </td>
      </tr>
    );
  };
  const goals = own.goals ?? made?.goals ?? null;
  const flag = (key: "rounded" | "courtyard" | "assembly" | "model", label: string) => (
    <label className="option">
      <input type="checkbox" checked={own[key]} onChange={(event) => set({ [key]: event.target.checked })} />
      {label}
    </label>
  );
  const accept = () => {
    if (!made || problem) return;
    last = own;
    dialog.value = null;
    const design = made.design;
    const title = (name ?? design.name).trim();
    const description = {
      type: "set" as const,
      objects: [],
      record: 0,
      key: "Description",
      value: { type: "text" as const, value: about ?? design.description },
    };
    const edits = [...design.edits, description];
    attempt(change(space, () => ({ type: "addDesigned", name: title, edits }), false).then(() => space.fit()));
  };

  return (
    <Dialog title={t("IPC Compliant Footprint Wizard")} wide accept={accept} buttons={[t("Finish")]}>
      <div className="wizard">
        <ul className="choices">
          {(Object.keys(FAMILIES) as Family[]).map((kind) => (
            <li
              key={kind}
              className={kind === own.family ? "chosen" : ""}
              title={FAMILIES[kind].about}
              onClick={() => start(kind)}
            >
              {FAMILIES[kind].name}
            </li>
          ))}
        </ul>
        <section>
          <p>{family.about}</p>
          <label>
            {t("Start From")}
            <select
              value=""
              onChange={(event) => {
                const [, sizes] = COMMON[own.family][Number(event.target.value)];
                set({ ...sizes, prefix: own.prefix || sizes.prefix, goals: null });
                setName(null);
                setAbout(null);
              }}
            >
              <option value="" disabled>
                {t("Common sizes...")}
              </option>
              {COMMON[own.family].map(([label], at) => (
                <option key={label} value={at}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          {family.prefixes && (
            <label>
              {t("Component")}
              <select value={own.prefix} onChange={(event) => set({ prefix: event.target.value })}>
                {family.prefixes.map(([prefix, label]) => (
                  <option key={prefix} value={prefix}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
          )}
          <table>
            <thead>
              <tr>
                <th>{t("Dimensions (mm)")}</th>
                <th>{t("Minimum")}</th>
                <th>{t("Maximum")}</th>
              </tr>
            </thead>
            <tbody>
              {family.ranges.map(([key, label]) => range(key, label))}
              {family.numbers.map(([key, label]) => (
                <tr key={key}>
                  <td>{label}</td>
                  <td />
                  <td>
                    <Millimeters
                      label={label}
                      value={own[key]}
                      whole={["pins", "pinsLeft", "rows"].includes(key)}
                      set={(value) => {
                        const isSquare = key === "pins" && own.pinsLeft * 4 === own.pins && value % 4 === 0;
                        set({ [key]: value, ...(isSquare ? { pinsLeft: value / 4 } : {}) });
                      }}
                    />
                  </td>
                </tr>
              ))}
              {family.thermal && (
                <tr>
                  <td>
                    <label className="option">
                      <input
                        type="checkbox"
                        checked={own.thermal !== null}
                        onChange={(event) => set({ thermal: event.target.checked ? [2, 2] : null })}
                      />
                      {t("Thermal Pad")}
                    </label>
                  </td>
                  {own.thermal ? (
                    own.thermal.map((size, axis) => (
                      <td key={axis}>
                        <Millimeters
                          label={axis === 0 ? t("Thermal pad, width") : t("Thermal pad, length")}
                          value={size}
                          set={(value) => set({ thermal: own.thermal!.with(axis, value) as [number, number] })}
                        />
                      </td>
                    ))
                  ) : (
                    <td colSpan={2} />
                  )}
                </tr>
              )}
            </tbody>
          </table>
        </section>
        <section>
          <label>
            {t("Board Density")}
            <select
              value={own.density}
              onChange={(event) => set({ density: event.target.value as Package["density"], goals: null })}
            >
              {DENSITIES.map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <table>
            <thead>
              <tr>
                <th>{t("Solder and Tolerances (mm)")}</th>
                <th>
                  {own.goals && (
                    <button type="button" onClick={() => set({ goals: null })}>
                      {t("Default")}
                    </button>
                  )}
                </th>
              </tr>
            </thead>
            <tbody>
              {GOALS.filter(([key]) => isLand || key === "courtyard").map(([key, label]) => (
                <tr key={key}>
                  <td>{label}</td>
                  <td>
                    <Millimeters
                      label={label}
                      value={goals?.[key] ?? 0}
                      set={(value) => goals && set({ goals: { ...goals, [key]: value } })}
                    />
                  </td>
                </tr>
              ))}
              {isLand &&
                (["fabrication", "placement"] as const).map((key) => (
                  <tr key={key}>
                    <td>{key === "fabrication" ? t("Fabrication Tolerance") : t("Placement Tolerance")}</td>
                    <td>
                      <Millimeters
                        label={key === "fabrication" ? t("Fabrication Tolerance") : t("Placement Tolerance")}
                        value={own.tolerances[key]}
                        set={(value) => set({ tolerances: { ...own.tolerances, [key]: value } })}
                      />
                    </td>
                  </tr>
                ))}
              <tr>
                <td>{t("Silkscreen Line Width")}</td>
                <td>
                  <Millimeters label={t("Silkscreen line width")} value={own.silkscreen} set={(silkscreen) => set({ silkscreen })} />
                </td>
              </tr>
            </tbody>
          </table>
          {isLand && flag("rounded", t("Rounded pads"))}
          {flag("courtyard", t("Courtyard on Mechanical 15"))}
          {flag("assembly", t("Assembly outline on Mechanical 13"))}
          {flag("model", t("3D body"))}
        </section>
        <figure>{made && <img src={made.picture} alt={t("The footprint")} className={problem ? "old" : ""} />}</figure>
      </div>
      <label>
        {t("Name")}
        <input value={name ?? made?.design.name ?? ""} onChange={(event) => setName(event.target.value)} />
      </label>
      <label>
        {t("Description")}
        <input value={about ?? made?.design.description ?? ""} onChange={(event) => setAbout(event.target.value)} />
      </label>
      {problem ? (
        <p className="wrong">{problem}</p>
      ) : (
        made?.design.warnings.map((text) => (
          <p key={text} className="wrong">
            {told(text)}
          </p>
        ))
      )}
      <p className="hint">
        {t("Pads are worked out as in IPC-7351B. Compare the result with the datasheet before you order boards.")}
      </p>
    </Dialog>
  );
}
