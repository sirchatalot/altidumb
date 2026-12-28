// Design, Layer Stack Manager.

import { useEffect, useMemo, useState } from "react";
import { MULTIPLE_NETS, type StackLayer } from "./api";
import { change, dialog } from "./app";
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
import { length, parseLength } from "./units";

const KINDS: Record<StackLayer["kind"], string> = {
  signal: "Signal",
  plane: "Plane",
  dielectric: "Dielectric",
  core: "Core",
  prepreg: "Prepreg",
  solderMask: "Solder Mask",
  overlay: "Overlay",
  paste: "Paste Mask",
};
const BETWEEN = ["dielectric", "core", "prepreg"] as const;

/** A field that takes over what was typed when the user leaves it or presses Enter. */
function Cell(props: { label: string; value: string; read: (text: string) => boolean }) {
  const [text, setText] = useState(props.value);
  useEffect(() => setText(props.value), [props.value]);
  return (
    <input
      aria-label={props.label}
      value={text}
      onChange={(event) => {
        setText(event.target.value);
        // Taken over at once, because Enter closes the dialog without leaving the field.
        const works = props.read(event.target.value);
        event.target.setCustomValidity(works ? "" : "This has to be a number that isn't negative");
      }}
      onBlur={(event) => event.target.validity.valid && setText(props.value)}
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
      setError(typeof error === "string" ? error : String(error));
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
    const value = Number(text);
    const works = text.trim() !== "" && value >= 0 && Number.isFinite(value);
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
    <Dialog title="Layer Stack Manager" wide accept={() => void accept()}>
      <div className="buttons">
        {button("Signal Above", () => add("signal", true))}
        {button("Signal Below", () => add("signal", false))}
        {button("Plane Above", () => add("plane", true))}
        {button("Plane Below", () => add("plane", false))}
        {button("Delete", () => {
          setStack(removeLayer(stack, chosen, mirrors));
          setChosen(Math.max(0, chosen - 1));
        }, why)}
        {button("Move Up", () => move(-1), moveLayer(stack, chosen, -1)[1] === chosen)}
        {button("Move Down", () => move(1), moveLayer(stack, chosen, 1)[1] === chosen)}
        <select
          aria-label="Presets"
          value=""
          onChange={(event) => {
            const wanted = PRESETS.find(([name]) => name === event.target.value);
            if (wanted) setStack(preset(stack, wanted[1]));
          }}
        >
          <option value="">Presets</option>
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
              <th>Name</th>
              <th>Material</th>
              <th>Type</th>
              <th>Weight</th>
              <th>Thickness</th>
              <th>Dk</th>
              <th>Df</th>
              <th>Net</th>
              <th title="How far a plane ends from the board's edge">Pullback</th>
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
                      aria-label="Name"
                      required
                      value={layer.name}
                      onChange={(event) => set(at, { name: event.target.value })}
                    />
                  </td>
                  <td>
                    {layer.material !== null && (
                      <input
                        aria-label="Material"
                        value={layer.material}
                        onChange={(event) => set(at, { material: event.target.value })}
                      />
                    )}
                  </td>
                  <td>
                    {isBetween ? (
                      <select
                        aria-label="Type"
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
                        aria-label="Weight"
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
                        label="Thickness"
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
                        label="Dielectric constant"
                        value={String(layer.constant)}
                        read={(text) => number(at, "constant", text)}
                      />
                    )}
                  </td>
                  <td>
                    {layer.loss !== null && (
                      <Cell
                        label="Loss tangent"
                        value={String(layer.loss)}
                        read={(text) => number(at, "loss", text)}
                      />
                    )}
                  </td>
                  <td>
                    {layer.kind === "plane" && (
                      <select
                        aria-label="Net"
                        value={layer.net ?? ""}
                        onChange={(event) => set(at, { net: event.target.value || null })}
                      >
                        <option value="">No Net</option>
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
                        label="Pullback"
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
        Stack Symmetry
      </label>
      <p>
        {copper} copper layers. Total thickness {length(totalThickness(stack), units)}, of which{" "}
        {length(totalThickness(stack, "copper"), units)} is conductive and{" "}
        {length(totalThickness(stack, "dielectric"), units)} dielectric.
      </p>
      {error && <p className="error">{error}</p>}
    </Dialog>
  );
}
