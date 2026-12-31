// Design, Layer Stack Manager.

import { useEffect, useMemo, useState } from "react";
import { MULTIPLE_NETS, type StackLayer } from "./api";
import { change, dialog, reason } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import {
  addLayer,
  changeLayer,
  isSymmetric,
  keeps,
  moveLayer,
  preset,
  PRESETS,
  removeLayer,
  totalThickness,
  weightOf,
  WEIGHTS,
} from "./stack";
import { length, parseLength, parseNumber } from "./units";
import { t } from "./language";

const KINDS: Record<StackLayer["kind"], string> = {
  signal: t("Signal"),
  plane: t("Plane"),
  dielectric: t("Dielectric"),
  core: t("Core"),
  prepreg: t("Prepreg"),
  solderMask: t("Solder Mask"),
  overlay: t("Overlay"),
  paste: t("Paste Mask"),
};
const BETWEEN = ["dielectric", "core", "prepreg"] as const;

/** A field that takes over what was typed when the user leaves it or presses Enter. */
function Cell(props: { label: string; value: string; read: (text: string) => boolean }) {
  // While something is typed, the field doesn't follow the value: `0,` would become `0mm`, and get no further.
  const [typed, setTyped] = useState<string | null>(null);
  return (
    <input
      aria-label={props.label}
      value={typed ?? props.value}
      onChange={(event) => {
        setTyped(event.target.value);
        // Taken over at once, because Enter closes the dialog without leaving the field.
        const works = props.read(event.target.value);
        event.target.setCustomValidity(works ? "" : t("This has to be a number that isn't negative"));
      }}
      onBlur={(event) => event.target.validity.valid && setTyped(null)}
    />
  );
}

export function StackDialog({ space, stack: before }: { space: Space; stack: StackLayer[] }) {
  const [stack, setStack] = useState(before);
  const [symmetric, setSymmetric] = useState(() => isSymmetric(before));
  const [chosen, setChosen] = useState(() => before.findIndex((l) => l.kind === "signal"));
  const [error, setError] = useState("");
  useEffect(() => setError(""), [stack]);
  const units = space.units.use();
  const nets = useMemo(() => space.info.nets.map((net) => net.name).sort(), [space]);
  const canMirror = isSymmetric(stack);
  const mirrors = symmetric && canMirror;

  const accept = async () => {
    try {
      if (stack !== before) await change(space, () => ({ type: "layerStack", layers: stack }), false);
      dialog.value = null;
    } catch (error) {
      setError(reason(error));
    }
  };
  const add = (kind: "signal" | "plane", above: boolean) => {
    const [all, at] = addLayer(stack, chosen, kind, above, mirrors);
    setStack(all);
    setChosen(at);
  };
  const move = (by: 1 | -1) => {
    const [all, at] = moveLayer(stack, chosen, by);
    setStack(all);
    setChosen(at);
  };
  const set = (at: number, changed: Partial<StackLayer>) =>
    setStack(changeLayer(stack, at, changed, mirrors));
  const number = (at: number, key: "constant" | "loss", text: string) => {
    const value = parseNumber(text);
    const works = value >= 0;
    if (works) set(at, { [key]: value });
    return works;
  };
  const why = keeps(stack, chosen);
  const copper = stack.filter((l) => l.kind === "signal" || l.kind === "plane").length;
  const button = (text: string, act: () => void, off: string | null | boolean = false) => (
    <button type="button" onClick={act} disabled={!!off} title={off || undefined ? String(off) : undefined}>
      {text}
    </button>
  );
  return (
    <Dialog title={t("Layer Stack Manager")} wide accept={() => void accept()}>
      <div className="buttons">
        {button(t("Signal Above"), () => add("signal", true))}
        {button(t("Signal Below"), () => add("signal", false))}
        {button(t("Plane Above"), () => add("plane", true))}
        {button(t("Plane Below"), () => add("plane", false))}
        {button(t("Delete"), () => {
          setStack(removeLayer(stack, chosen, mirrors));
          setChosen(Math.max(0, chosen - 1));
        }, why)}
        {button(t("Move Up"), () => move(-1), moveLayer(stack, chosen, -1)[1] === chosen)}
        {button(t("Move Down"), () => move(1), moveLayer(stack, chosen, 1)[1] === chosen)}
        <select
          aria-label={t("Presets")}
          value=""
          onChange={(event) => {
            const wanted = PRESETS.find(([name]) => name === event.target.value);
            if (wanted) setStack(preset(stack, wanted[1]));
          }}
        >
          <option value="">{t("Presets")}</option>
          {PRESETS.map(([name]) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </div>
      <div className="table stack">
        <table>
          <thead>
            <tr>
              <th>#</th>
              <th>{t("Name")}</th>
              <th>{t("Material")}</th>
              <th>{t("Type")}</th>
              <th>{t("Weight")}</th>
              <th>{t("Thickness")}</th>
              <th>{t("Dk")}</th>
              <th>{t("Df")}</th>
              <th>{t("Net")}</th>
              <th title={t("How far a plane ends from the board's edge")}>{t("Pullback")}</th>
            </tr>
          </thead>
          <tbody>
            {stack.map((layer, at) => {
              const isCopper = layer.kind === "signal" || layer.kind === "plane";
              const isBetween = BETWEEN.some((kind) => kind === layer.kind);
              const above = stack.slice(0, at + 1);
              return (
                <tr
                  key={layer.id ?? `new ${layer.name}`}
                  className={at === chosen ? "chosen" : ""}
                  onPointerDown={() => setChosen(at)}
                  onFocus={() => setChosen(at)}
                >
                  <td>
                    {isCopper && above.filter((l) => l.kind === "signal" || l.kind === "plane").length}
                  </td>
                  <td>
                    <input
                      aria-label={t("Name")}
                      required
                      value={layer.name}
                      onChange={(event) => set(at, { name: event.target.value })}
                    />
                  </td>
                  <td>
                    {layer.material !== null && (
                      <input
                        aria-label={t("Material")}
                        value={layer.material}
                        onChange={(event) => set(at, { material: event.target.value })}
                      />
                    )}
                  </td>
                  <td>
                    {isBetween ? (
                      <select
                        aria-label={t("Type")}
                        value={layer.kind}
                        onChange={(event) =>
                          set(at, { kind: event.target.value as StackLayer["kind"] })
                        }
                      >
                        {BETWEEN.map((kind) => (
                          <option key={kind} value={kind}>
                            {KINDS[kind]}
                          </option>
                        ))}
                      </select>
                    ) : (
                      KINDS[layer.kind]
                    )}
                  </td>
                  <td>
                    {isCopper && layer.thickness !== null && (
                      <select
                        aria-label={t("Weight")}
                        value={weightOf(layer.thickness) ?? ""}
                        onChange={(event) => {
                          const own = WEIGHTS.find(([name]) => name === event.target.value);
                          if (own) set(at, { thickness: own[1] });
                        }}
                      >
                        <option value="" disabled />
                        {WEIGHTS.map(([name]) => (
                          <option key={name}>{name}</option>
                        ))}
                      </select>
                    )}
                  </td>
                  <td>
                    {layer.thickness !== null && (
                      <Cell
                        label={t("Thickness")}
                        value={length(layer.thickness, units)}
                        read={(text) => {
                          const mils = parseLength(text, units);
                          if (mils === null || mils < 0) return false;
                          set(at, { thickness: Math.round(mils * 1e4) / 1e4 });
                          return true;
                        }}
                      />
                    )}
                  </td>
                  <td>
                    {layer.constant !== null && (
                      <Cell
                        label={t("Dielectric constant")}
                        value={String(layer.constant)}
                        read={(text) => number(at, "constant", text)}
                      />
                    )}
                  </td>
                  <td>
                    {layer.loss !== null && (
                      <Cell
                        label={t("Loss tangent")}
                        value={String(layer.loss)}
                        read={(text) => number(at, "loss", text)}
                      />
                    )}
                  </td>
                  <td>
                    {layer.kind === "plane" && (
                      <select
                        aria-label={t("Net")}
                        value={layer.net ?? ""}
                        onChange={(event) => set(at, { net: event.target.value || null })}
                      >
                        <option value="">{t("No Net")}</option>
                        {layer.net === MULTIPLE_NETS && <option>{MULTIPLE_NETS}</option>}
                        {nets.map((net) => (
                          <option key={net}>{net}</option>
                        ))}
                      </select>
                    )}
                  </td>
                  <td>
                    {layer.kind === "plane" && (
                      <Cell
                        label={t("Pullback")}
                        value={length(layer.pullback ?? 20, units)}
                        read={(text) => {
                          const mils = parseLength(text, units);
                          if (mils === null || mils < 0) return false;
                          set(at, { pullback: Math.round(mils * 1e4) / 1e4 });
                          return true;
                        }}
                      />
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <label className="option">
        <input
          type="checkbox"
          checked={mirrors}
          disabled={!canMirror}
          onChange={(event) => setSymmetric(event.target.checked)}
        />
        {t("Stack Symmetry")}
      </label>
      <p>
        {t("{copper} copper layers. Total thickness {total}, of which {conductive} is conductive and {dielectric} dielectric.", { copper, total: length(totalThickness(stack), units), conductive: length(totalThickness(stack, "copper"), units), dielectric: length(totalThickness(stack, "dielectric"), units) })}
      </p>
      {error && <p className="error">{error}</p>}
    </Dialog>
  );
}
