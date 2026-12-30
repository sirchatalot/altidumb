// Place, 3D Body: a STEP model, or an outline with a height.

import { open } from "@tauri-apps/plugin-dialog";
import { useState } from "react";
import { api } from "./api";
import { attempt, dialog, reason } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { placeBody, placeModel } from "./tools";
import { length, parseLength } from "./units";
import { t } from "./language";

type Rotation = [string, string, string];

/** What was typed last, except for the file. Lengths are in mils. */
let last = { isModel: true, rotation: ["0", "0", "0"] as Rotation, standoff: 0, overall: 40 };

export function BodyDialog({ space }: { space: Space }) {
  const units = space.units.use();
  const [isModel, setIsModel] = useState(last.isModel);
  const [name, setName] = useState("");
  const [isReading, setReading] = useState(false);
  const [rotation, setRotation] = useState(last.rotation);
  /** Empty for a model that stands as its file says. */
  const [raised, setRaised] = useState("");
  const [standoff, setStandoff] = useState(length(last.standoff, units));
  const [overall, setOverall] = useState(length(last.overall, units));
  const [error, setError] = useState("");
  const degrees = rotation.map((text) => Number(text || "NaN")) as [number, number, number];
  const [above, low, high] = [raised, standoff, overall].map((text) => parseLength(text, units));

  const choose = async () => {
    const chosen = await open({ filters: [{ name: t("STEP Files"), extensions: ["step", "stp"] }] });
    if (!chosen) return;
    setReading(true);
    setError("");
    try {
      setName(await api.chooseModel(chosen));
    } catch (problem) {
      setName("");
      setError(reason(problem));
    }
    setReading(false);
  };
  const problem = () => {
    if (isModel) {
      if (!name) return isReading ? t("The file is still being read") : t("Choose a STEP file");
      if (!degrees.every(Number.isFinite)) return t("A rotation isn't a number");
      return raised.trim() !== "" && above === null ? t("The standoff height isn't a length") : "";
    }
    if (low === null || high === null) return t("A height isn't a length");
    return high > low ? "" : t("The overall height has to be more than the standoff height");
  };
  const accept = () => {
    const wrong = problem();
    if (wrong) return setError(wrong);
    last = { ...last, isModel, rotation };
    dialog.value = null;
    if (isModel) {
      attempt(placeModel(space, { rotation: degrees, standoff: raised.trim() === "" ? null : above }));
    } else {
      last = { ...last, standoff: low!, overall: high! };
      attempt(placeBody(space, low!, high!));
    }
  };
  const kind = (label: string, model: boolean) => (
    <label className="option">
      <input type="radio" checked={isModel === model} onChange={() => [setIsModel(model), setError("")]} />
      {label}
    </label>
  );
  const field = (label: string, value: string, set: (value: string) => void, placeholder?: string) => (
    <label key={label}>
      {label}
      <input value={value} placeholder={placeholder} onChange={(event) => set(event.target.value)} />
    </label>
  );
  return (
    <Dialog title={t("3D Body")} accept={accept} buttons={[t("Place")]}>
      {kind(t("Generic (STEP model)"), true)}
      {kind(t("Extruded"), false)}
      {isModel ? (
        <>
          <label>
            {t("Source")}
            <span className="buttons">
              <button type="button" onClick={() => attempt(choose())} disabled={isReading}>
                {t("Choose...")}
              </button>{" "}
              {isReading ? t("Reading...") : name || t("No file")}
            </span>
          </label>
          {["X", "Y", "Z"].map((axis, at) =>
            field(t("Rotation {axis}°", { axis }), rotation[at], (value) => setRotation(rotation.with(at, value) as Rotation)),
          )}
          {field(t("Standoff Height"), raised, setRaised, t("As in the file"))}
          <p className="hint">{t("The file is kept in the document. Rotation and height can be changed in Properties.")}</p>
        </>
      ) : (
        <>
          {field(t("Overall Height"), overall, setOverall)}
          {field(t("Standoff Height"), standoff, setStandoff)}
          <p className="hint">{t("Draw the outline next.")}</p>
        </>
      )}
      {error && (
        <p className="wrong" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
