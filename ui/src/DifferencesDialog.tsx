import { Fragment, useMemo, useState } from "react";
import type { Comparison } from "./api";
import { dialog, fileName } from "./app";
import { ChangeOrderDialog } from "./ChangeOrderDialog";
import { byHeading, canGo, ordersOf, rowsOf, type Direction } from "./differences";
import { Dialog } from "./dialogs";
import { t } from "./language";

/** Project, Show Differences: what to do about each difference between a board and its sheets. */
export function DifferencesDialog({ board, found }: { board: string; found: Comparison }) {
  const rows = useMemo(() => rowsOf(found), [found]);
  const groups = useMemo(() => byHeading(rows), [rows]);
  const [decided, setDecided] = useState<Direction[]>(() => rows.map(() => "none"));
  const all = rows.map((_, index) => index);
  const decide = (indices: number[], direction: Direction) => {
    const changing = new Set(indices.filter((index) => canGo(rows[index], direction)));
    setDecided(decided.map((old, index) => (changing.has(index) ? direction : old)));
  };
  const orders = ordersOf(board, found, rows, decided);
  const create = () => {
    dialog.value = <ChangeOrderDialog board={board} orders={orders} />;
  };
  const choice = (label: string, indices: number[]) => {
    const [first] = indices.map((index) => decided[index]);
    const isSame = indices.every((index) => decided[index] === first);
    return (
      <select
        aria-label={label}
        value={isSame ? first : ""}
        onChange={(event) => decide(indices, event.target.value as Direction)}
      >
        {!isSame && <option value="">{t("Mixed")}</option>}
        <option value="none">{t("No Action")}</option>
        <option value="board">{t("Update PCB")}</option>
        <option value="schematic" disabled={!indices.some((i) => canGo(rows[i], "schematic"))}>
          {t("Update Schematic")}
        </option>
      </select>
    );
  };
  return (
    <Dialog
      title={t("Differences between the schematic and {board}", { board: fileName(board) })}
      wide
      onClose={() => (dialog.value = null)}
      buttons={[
        t("Close"),
        <button key="create" type="button" disabled={orders.length === 0} onClick={create}>
          {t("Create Engineering Change Order...")}
        </button>,
      ]}
    >
      <div className="actions">
        <button type="button" onClick={() => decide(all, "board")}>
          {t("Update All in PCB")}
        </button>
        <button
          type="button"
          disabled={!rows.some((row) => canGo(row, "schematic"))}
          onClick={() => decide(all, "schematic")}
        >
          {t("Update All in Schematic")}
        </button>
        <button type="button" onClick={() => decide(all, "none")}>
          {t("Set No Action For All")}
        </button>
      </div>
      <div className="table differences">
        <table>
          <thead>
            <tr>
              <th>{t("Schematic")}</th>
              <th>{t("Update")}</th>
              <th>{fileName(board)}</th>
            </tr>
          </thead>
          <tbody>
            {groups.map(([heading, own]) => (
              <Fragment key={heading}>
                <tr className="title">
                  <td>
                    {heading} ({own.length})
                  </td>
                  <td>{choice(t("Update all of {heading}", { heading }), own.map(([index]) => index))}</td>
                  <td />
                </tr>
                {own.map(([index, row]) => (
                  <tr key={index}>
                    <td>{row.schematic}</td>
                    <td title={row.back?.problem ?? undefined}>
                      {choice(t("Update {schematic}", { schematic: row.schematic }), [index])}
                    </td>
                    <td>{row.board}</td>
                  </tr>
                ))}
              </Fragment>
            ))}
          </tbody>
        </table>
      </div>
      <p className="hint">
        {t("The schematic can take over designators, comments and footprints, and swaps of pins and parts.")}
      </p>
    </Dialog>
  );
}
