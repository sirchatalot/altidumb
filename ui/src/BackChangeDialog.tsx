import { Fragment, useState } from "react";
import type { BackChange } from "./api";
import { dialog, fileName, updateSchematics } from "./app";
import { Dialog } from "./dialogs";

const HEADINGS: Record<BackChange["kind"], string> = {
  designator: "Change Component Designators",
  comment: "Change Component Comments",
  footprint: "Change Component Footprints",
};
const KINDS = Object.keys(HEADINGS) as BackChange["kind"][];

/** The Engineering Change Order the other way: what a schematic can take over from its board. */
export function BackChangeDialog({ found }: { found: BackChange[] }) {
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  const [checked, setChecked] = useState(false);
  const [state, setState] = useState<"open" | "working" | "done">("open");
  const [error, setError] = useState("");
  const chosen = found.filter((c, index) => !off.has(index) && !c.problem);
  const set = (indices: number[], on: boolean) => {
    const next = new Set(off);
    for (const index of indices) on ? next.delete(index) : next.add(index);
    setOff(next);
  };
  const execute = async () => {
    setState("working");
    setChecked(true);
    try {
      await updateSchematics(chosen);
      setState("done");
    } catch (error) {
      setError(typeof error === "string" ? error : String(error));
      setState("open");
    }
  };
  const status = (index: number, { problem }: BackChange) => {
    if (off.has(index) || !checked) return "";
    return problem ?? (state === "done" ? "Done" : "OK");
  };
  const open = state === "open";
  const describe = ({ kind, designator, from, to }: BackChange) =>
    kind === "designator" ? `${from} -> ${to}` : `${designator}: ${from || "none"} -> ${to || "none"}`;
  const sheets = (change: BackChange) =>
    [...new Set(change.parts.map(([path]) => fileName(path)))].join(", ");
  const box = (label: string, indices: number[]) => (
    <input
      type="checkbox"
      aria-label={`Enable ${label}`}
      disabled={!open}
      checked={indices.some((index) => !off.has(index))}
      onChange={(event) => set(indices, event.target.checked)}
    />
  );
  return (
    <Dialog
      title="Engineering Change Order"
      wide
      onClose={() => (dialog.value = null)}
      buttons={[
        "Close",
        <button key="check" type="button" disabled={!open} onClick={() => setChecked(true)}>
          Validate Changes
        </button>,
        <button key="run" type="button" disabled={!open || chosen.length === 0} onClick={execute}>
          Execute Changes
        </button>,
      ]}
    >
      <div className="table order">
        <table>
          <thead>
            <tr>
              <th>Enable</th>
              <th>Action</th>
              <th>Affected Object</th>
              <th>Affected Document</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {KINDS.map((kind) => {
              const indices = found.flatMap((c, index) => (c.kind === kind ? [index] : []));
              if (indices.length === 0) return null;
              return (
                <Fragment key={kind}>
                  <tr className="title">
                    <td>{box(HEADINGS[kind], indices)}</td>
                    <td colSpan={4}>
                      {HEADINGS[kind]} ({indices.length})
                    </td>
                  </tr>
                  {indices.map((index) => {
                    const change = found[index];
                    return (
                      <tr key={index} className={checked && change.problem ? "wrong" : ""}>
                        <td>{box(describe(change), [index])}</td>
                        <td>Modify</td>
                        <td>{describe(change)}</td>
                        <td>{sheets(change)}</td>
                        <td>{status(index, change)}</td>
                      </tr>
                    );
                  })}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>
      <p className="hint">
        Other differences, such as nets, can only go from the schematic to the board.
      </p>
      {error && (
        <p className="wrong" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
