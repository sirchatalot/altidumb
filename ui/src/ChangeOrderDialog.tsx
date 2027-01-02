import { Fragment, useMemo, useState } from "react";
import { api, type Change } from "./api";
import { dialog, project, updateBoard, updateSchematics, reason } from "./app";
import { byHeading, problemsOf, type Order } from "./differences";
import { Dialog } from "./dialogs";
import { t } from "./language";

/** The Engineering Change Order: what to change on a board, on its sheets, or on both. */
export function ChangeOrderDialog({ board, orders }: { board: string; orders: Order[] }) {
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  /** What is wrong with each, once that was looked at. */
  const [problems, setProblems] = useState<(string | null)[] | null>(null);
  const [state, setState] = useState<"open" | "working" | "done">("open");
  const [error, setError] = useState("");
  const [onlyErrors, setOnlyErrors] = useState(false);
  const groups = useMemo(() => byHeading(orders), [orders]);
  const set = (indices: number[], on: boolean) => {
    const next = new Set(off);
    for (const index of indices) on ? next.delete(index) : next.add(index);
    setOff(next);
    setProblems(null);
  };
  const isOn = (index: number) => !off.has(index) && !orders[index].problem;
  const validate = async () => {
    const check = (changes: Change[]) => api.checkChanges(project.value!.path, board, changes);
    const found = await problemsOf(orders, isOn, check);
    setProblems(found);
    return found;
  };
  const execute = async () => {
    setState("working");
    try {
      const found = await validate();
      // As in Altium, those that can't be made are marked, and the others are made.
      const chosen = orders.filter((_, index) => isOn(index) && !found[index]);
      const back = chosen.flatMap((order) => order.back ?? []);
      const changes = chosen.flatMap((order) => order.change ?? []);
      if (back.length > 0) await updateSchematics(back);
      if (changes.length > 0) await updateBoard(board, changes);
      setState("done");
    } catch (error) {
      setError(reason(error));
      setState("open");
    }
  };
  const check = () => {
    validate().catch((error) => setError(reason(error)));
  };
  const status = (index: number) => {
    if (off.has(index) || !problems) return "";
    return problems[index] ?? (state === "done" ? t("Done") : t("OK"));
  };
  const open = state === "open";
  const buttons: [string, ...React.ReactNode[]] = [
    t("Close"),
    <button key="check" type="button" disabled={!open} onClick={check}>
      {t("Validate Changes")}
    </button>,
    <button key="run" type="button" disabled={!open || !orders.some((_, index) => isOn(index))} onClick={execute}>
      {t("Execute Changes")}
    </button>,
  ];
  return (
    <Dialog title={t("Engineering Change Order")} wide buttons={buttons} onClose={() => (dialog.value = null)}>
      <div className="table order">
        <table>
          <thead>
            <tr>
              <th>{t("Enable")}</th>
              <th>{t("Action")}</th>
              <th>{t("Affected Object")}</th>
              <th>{t("Affected Document")}</th>
              <th>{t("Status")}</th>
            </tr>
          </thead>
          <tbody>
            {groups.map(([heading, rows]) => {
              const indices = rows.map(([index]) => index);
              const shown = rows.filter(([index, order]) => !onlyErrors || order.problem || problems?.[index]);
              if (shown.length === 0) return null;
              return (
                <Fragment key={heading}>
                  <tr className="title">
                    <td>
                      <input
                        type="checkbox"
                        aria-label={t("Enable {heading}", { heading })}
                        disabled={!open}
                        checked={indices.some((index) => !off.has(index))}
                        onChange={(event) => set(indices, event.target.checked)}
                      />
                    </td>
                    <td colSpan={4}>
                      {heading} ({rows.length})
                    </td>
                  </tr>
                  {shown.map(([index, order]) => (
                    <tr key={index} className={!off.has(index) && problems?.[index] ? "wrong" : ""}>
                      <td>
                        <input
                          type="checkbox"
                          aria-label={t("Enable {affected}", { affected: order.affected })}
                          disabled={!open}
                          checked={!off.has(index)}
                          onChange={(event) => set([index], event.target.checked)}
                        />
                      </td>
                      <td>{order.action}</td>
                      <td>{order.affected}</td>
                      <td>{order.document}</td>
                      <td>{status(index)}</td>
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
        {t("Only Show Errors")}
      </label>
      {error && (
        <p className="wrong" role="alert">
          {error}
        </p>
      )}
    </Dialog>
  );
}
