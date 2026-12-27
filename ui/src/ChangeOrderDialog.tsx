import { Fragment, useMemo, useState } from "react";
import type { Change, Difference } from "./api";
import { dialog, fileName, updateBoard } from "./app";
import { Dialog } from "./dialogs";

/** Altium's headings, in the order the engine lists the changes. */
const GROUPS: Record<Change["type"], [heading: string, action: string]> = {
  removePin: ["Remove Pins From Nets", "Remove"],
  link: ["Change Component Links", "Modify"],
  designator: ["Change Component Designators", "Modify"],
  comment: ["Change Component Comments", "Modify"],
  footprint: ["Change Component Footprints", "Modify"],
  renameNet: ["Change Net Names", "Modify"],
  removeComponent: ["Remove Components", "Remove"],
  removeNet: ["Remove Nets", "Remove"],
  addComponent: ["Add Components", "Add"],
  addNet: ["Add Nets", "Add"],
  addPin: ["Add Pins To Nets", "Add"],
};

function affected(change: Change): string {
  switch (change.type) {
    case "addComponent":
      return change.wanted.designator;
    case "removeComponent":
    case "link":
      return change.target.designator;
    case "designator":
      return `${change.target.designator} -> ${change.to}`;
    case "comment":
    case "footprint":
      return `${change.target.designator}: ${change.from || "none"} -> ${change.to || "none"}`;
    case "renameNet":
      return `${change.from} -> ${change.to}`;
    case "addNet":
    case "removeNet":
      return change.name;
    default:
      return `${change.name}-${change.pad} ${change.type === "addPin" ? "to" : "from"} ${change.net}`;
  }
}

/** The Engineering Change Order: what to change on a board so that it matches its schematic. */
export function ChangeOrderDialog({ board, found }: { board: string; found: Difference[] }) {
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  const [checked, setChecked] = useState(false);
  const [state, setState] = useState<"open" | "working" | "done">("open");
  const [error, setError] = useState("");
  const [onlyErrors, setOnlyErrors] = useState(false);
  const groups = useMemo(() => {
    const groups = new Map<string, [number, Difference][]>();
    found.forEach((difference, index) => {
      const [heading] = GROUPS[difference.change.type];
      groups.set(heading, [...(groups.get(heading) ?? []), [index, difference]]);
    });
    return [...groups];
  }, [found]);
  const set = (indices: number[], on: boolean) => {
    const next = new Set(off);
    for (const index of indices) on ? next.delete(index) : next.add(index);
    setOff(next);
  };
  const chosen = found.filter((d, index) => !off.has(index) && !d.problem);
  const execute = async () => {
    setState("working");
    setChecked(true);
    try {
      await updateBoard(board, chosen.map((d) => d.change));
      setState("done");
    } catch (error) {
      setError(typeof error === "string" ? error : String(error));
      setState("open");
    }
  };
  const status = (index: number, { problem }: Difference) => {
    if (off.has(index)) return "";
    if (problem) return checked ? problem : "";
    return state === "done" ? "Done" : checked ? "OK" : "";
  };
  const open = state === "open";
  const buttons: [string, ...React.ReactNode[]] = [
    "Close",
    <button key="check" type="button" disabled={!open} onClick={() => setChecked(true)}>
      Validate Changes
    </button>,
    <button key="run" type="button" disabled={!open || chosen.length === 0} onClick={execute}>
      Execute Changes
    </button>,
  ];
  return (
    <Dialog title="Engineering Change Order" wide buttons={buttons} onClose={() => (dialog.value = null)}>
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
            {groups.map(([heading, rows]) => {
              const indices = rows.map(([index]) => index);
              const shown = rows.filter(([, d]) => !onlyErrors || d.problem);
              if (shown.length === 0) return null;
              return (
                <Fragment key={heading}>
                  <tr className="title">
                    <td>
                      <input
                        type="checkbox"
                        aria-label={`Enable ${heading}`}
                        disabled={!open}
                        checked={indices.some((index) => !off.has(index))}
                        onChange={(event) => set(indices, event.target.checked)}
                      />
                    </td>
                    <td colSpan={4}>
                      {heading} ({rows.length})
                    </td>
                  </tr>
                  {shown.map(([index, difference]) => (
                    <tr key={index} className={checked && difference.problem ? "wrong" : ""}>
                      <td>
                        <input
                          type="checkbox"
                          aria-label={`Enable ${affected(difference.change)}`}
                          disabled={!open}
                          checked={!off.has(index)}
                          onChange={(event) => set([index], event.target.checked)}
                        />
                      </td>
                      <td>{GROUPS[difference.change.type][1]}</td>
                      <td>{affected(difference.change)}</td>
                      <td>{fileName(board)}</td>
                      <td>{status(index, difference)}</td>
                    </tr>
                  ))}
                </Fragment>
              );
            })}
          </tbody>
        </table>
      </div>
      <label className="option">
        <input
          type="checkbox"
          checked={onlyErrors}
          onChange={(event) => setOnlyErrors(event.target.checked)}
        />
        Only Show Errors
      </label>
      {error && (
        <p className="wrong" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
