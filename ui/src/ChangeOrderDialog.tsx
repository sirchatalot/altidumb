import { Fragment, useMemo, useState } from "react";
import { dialog, updateBoard, updateSchematics, reason } from "./app";
import { byHeading, type Order } from "./differences";
import { Dialog } from "./dialogs";
import { t } from "./language";

/** The Engineering Change Order: what to change on a board, on its sheets, or on both. */
export function ChangeOrderDialog({ board, orders }: { board: string; orders: Order[] }) {
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  const [checked, setChecked] = useState(false);
  const [state, setState] = useState<"open" | "working" | "done">("open");
  const [error, setError] = useState("");
  const [onlyErrors, setOnlyErrors] = useState(false);
  const groups = useMemo(() => byHeading(orders), [orders]);
  const set = (indices: number[], on: boolean) => {
    const next = new Set(off);
    for (const index of indices) on ? next.delete(index) : next.add(index);
    setOff(next);
  };
  const chosen = orders.filter((order, index) => !off.has(index) && !order.problem);
  const execute = async () => {
    setState("working");
    setChecked(true);
    try {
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
  const status = (index: number, { problem }: Order) => {
    if (off.has(index)) return "";
    if (problem) return checked ? problem : "";
    return state === "done" ? t("Done") : checked ? t("OK") : "";
  };
  const open = state === "open";
  const buttons: [string, ...React.ReactNode[]] = [
    t("Close"),
    <button key="check" type="button" disabled={!open} onClick={() => setChecked(true)}>
      {t("Validate Changes")}
    </button>,
    <button key="run" type="button" disabled={!open || chosen.length === 0} onClick={execute}>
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
              const shown = rows.filter(([, order]) => !onlyErrors || order.problem);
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
                    <tr key={index} className={checked && order.problem ? "wrong" : ""}>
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
                      <td>{status(index, order)}</td>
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
