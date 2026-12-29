// Tools, Symbol Wizard: a symbol from a table of pins, which can be typed or pasted from a datasheet.

import { useEffect, useState, type ClipboardEvent } from "react";
import { api, type Designed } from "./api";
import { attempt, change, dialog, reason } from "./app";
import { Dialog } from "./dialogs";
import {
  ELECTRICAL,
  LAYOUTS,
  pinsFrom,
  resized,
  SIDES,
  sidesOf,
  type Layout,
  type Side,
  type SymbolPlan,
  type WizardPin,
} from "./pins";
import type { Space } from "./space";

const MOST = 3000;

export function SymbolWizard({ space }: { space: Space }) {
  const [plan, setPlan] = useState<SymbolPlan>({
    name: "",
    description: "",
    designator: "U?",
    layout: "dualInLine",
    pins: resized([], 8),
  });
  const [made, setMade] = useState<Designed | null>(null);
  const [problem, setProblem] = useState("");
  const [pasting, setPasting] = useState(false);
  const { pins, layout } = plan;

  useEffect(() => {
    let isCurrent = true;
    const timer = setTimeout(async () => {
      try {
        const found = await api.designSymbol(plan);
        if (isCurrent) [setMade(found), setProblem("")];
      } catch (error) {
        if (isCurrent) setProblem(reason(error));
      }
    }, 150);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [plan]);

  const set = (changed: Partial<SymbolPlan>) => setPlan({ ...plan, ...changed });
  const setPin = (at: number, changed: Partial<WizardPin>) =>
    set({ pins: pins.with(at, { ...pins[at], ...changed }) });
  const sides = sidesOf(layout, pins);
  /** Choosing a side by hand makes the layout manual, starting from where everything was. */
  const setSide = (at: number, side: Side) => {
    const placed = pins.map((pin, i) => ({ ...pin, side: i === at ? side : sides[i] }));
    set({ layout: "manual", pins: placed });
  };
  const setLayout = (next: Layout) =>
    set({ layout: next, pins: next === "manual" ? pins.map((pin, i) => ({ ...pin, side: sides[i] })) : pins });
  const move = (at: number, by: -1 | 1) => {
    const to = at + by;
    if (to < 0 || to >= pins.length) return;
    set({ pins: pins.with(at, pins[to]).with(to, pins[at]) });
  };
  const take = (text: string) => {
    const found = pinsFrom(text).slice(0, MOST);
    if (found.length === 0) return;
    const hasSides = found.some((pin) => pin.side !== "left");
    set({ pins: found, layout: hasSides ? "manual" : layout });
    setPasting(false);
  };
  /** Several cells pasted into the table are a table. */
  const paste = (event: ClipboardEvent) => {
    const text = event.clipboardData.getData("text");
    if (!/[\t\n]/.test(text.trim())) return;
    event.preventDefault();
    take(text);
  };
  const isNamed = plan.name.trim() !== "";
  const accept = () => {
    if (!made || problem || !isNamed) return;
    dialog.value = null;
    const { edits } = made.design;
    const added = change(space, () => ({ type: "addDesigned", name: plan.name.trim(), edits }), false);
    attempt(added.then(() => space.fit()));
  };
  const text = (at: number, key: "designator" | "name" | "description" | "group", label: string) => (
    <td>
      <input
        aria-label={`${label} of pin ${at + 1}`}
        value={pins[at][key]}
        onChange={(event) => setPin(at, { [key]: event.target.value })}
      />
    </td>
  );
  return (
    <Dialog title="Symbol Wizard" wide accept={accept} buttons={["Place New Symbol"]}>
      <div className="wizard symbol">
        <section>
          <label>
            Name
            <input
              autoFocus
              value={plan.name}
              aria-invalid={!isNamed}
              onChange={(event) => set({ name: event.target.value })}
            />
          </label>
          <label>
            Designator
            <input value={plan.designator} onChange={(event) => set({ designator: event.target.value })} />
          </label>
          <label>
            Description
            <input value={plan.description} onChange={(event) => set({ description: event.target.value })} />
          </label>
          <label>
            Number of Pins
            <input
              type="number"
              min="1"
              max={MOST}
              value={pins.length}
              onChange={(event) => {
                const count = event.target.valueAsNumber;
                if (count >= 1 && count <= MOST) set({ pins: resized(pins, Math.round(count)) });
              }}
            />
          </label>
          <label>
            Layout Style
            <select value={layout} onChange={(event) => setLayout(event.target.value as Layout)}>
              {LAYOUTS.map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <figure>{made && <img src={made.picture} alt="The symbol" className={problem ? "old" : ""} />}</figure>
        </section>
        <section onPaste={paste}>
          {pasting ? (
            <textarea
              autoFocus
              aria-label="Table of pins"
              placeholder={"Paste a table of pins here, from a spreadsheet or a datasheet. For example:\n\nPin\tName\tType\n1\tVCC\tPower\n2\tSDA\tI/O"}
              onPaste={(event) => {
                event.preventDefault();
                event.stopPropagation();
                take(event.clipboardData.getData("text"));
              }}
              onChange={(event) => event.target.value.includes("\n") && take(event.target.value)}
            />
          ) : (
            <div className="table">
              <table>
                <thead>
                  <tr>
                    {["", "Group", "Display Name", "Designator", "Electrical Type", "Description", "Side"].map((h) => (
                      <th key={h}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {pins.map((pin, at) => (
                    <tr key={at}>
                      <td>
                        <button type="button" title="Move Up" disabled={at === 0} onClick={() => move(at, -1)}>
                          ▴
                        </button>
                        <button type="button" title="Remove" disabled={pins.length === 1} onClick={() => set({ pins: pins.toSpliced(at, 1) })}>
                          ×
                        </button>
                      </td>
                      {text(at, "group", "Group")}
                      {text(at, "name", "Name")}
                      {text(at, "designator", "Designator")}
                      <td>
                        <select
                          aria-label={`Type of pin ${at + 1}`}
                          value={pin.electrical}
                          onChange={(event) => setPin(at, { electrical: Number(event.target.value) })}
                        >
                          {ELECTRICAL.map((name, number) => (
                            <option key={name} value={number}>
                              {name}
                            </option>
                          ))}
                        </select>
                      </td>
                      {text(at, "description", "Description")}
                      <td>
                        <select
                          aria-label={`Side of pin ${at + 1}`}
                          value={sides[at]}
                          onChange={(event) => setSide(at, event.target.value as Side)}
                        >
                          {SIDES.map(([value, label]) => (
                            <option key={value} value={value}>
                              {label}
                            </option>
                          ))}
                        </select>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="buttons">
            <button type="button" onClick={() => setPasting(!pasting)}>
              {pasting ? "Back to the Table" : "Paste a Table..."}
            </button>
            <button type="button" onClick={() => set({ pins: resized(pins, Math.min(pins.length + 1, MOST)) })}>
              Add Pin
            </button>
          </p>
        </section>
      </div>
      {problem ? (
        <p className="wrong">{problem}</p>
      ) : (
        made?.design.warnings.map((warning) => (
          <p key={warning} className="wrong">
            {warning}
          </p>
        ))
      )}
      <p className="hint">Pins in different groups have a space between them. A backslash after a letter draws a line over it.</p>
    </Dialog>
  );
}
