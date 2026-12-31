import { save as askWhere } from "@tauri-apps/plugin-dialog";
import { api, type BomLine } from "./api";
import { attempt } from "./app";
import { Dialog } from "./dialogs";
import { t } from "./language";

/** The parts of the project, as Altium's Report Manager lists them. */
export function BillDialog(props: { path: string; variant: string | null; lines: BomLine[] }) {
  const { path, variant, lines } = props;
  const save = async () => {
    const to = await askWhere({
      defaultPath: path.replace(/\.[^.]*$/, variant ? `(${variant.replace(/[\\/:]/g, "_")}).csv` : ".csv"),
      filters: [{ name: t("CSV (Comma Delimited)"), extensions: ["csv"] }],
    });
    if (to) await api.exportBill(path, variant, to);
  };
  const hasValues = lines.some((line) => line.value !== "");
  const total = lines.reduce((sum, line) => sum + line.quantity, 0);
  const others = (
    <button key="export" type="button" onClick={() => attempt(save())}>
      {t("Export...")}
    </button>
  );
  return (
    <Dialog
      title={variant ? t("Bill of Materials ({variant})", { variant }) : t("Bill of Materials")}
      wide
      movable="bom"
      resizable
      buttons={[t("OK"), others]}
    >
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>{t("Comment")}</th>
              {hasValues && <th>{t("Value")}</th>}
              <th>{t("Description")}</th>
              <th>{t("Designator")}</th>
              <th>{t("Footprint")}</th>
              <th>{t("LibRef")}</th>
              <th>{t("Quantity")}</th>
            </tr>
          </thead>
          <tbody>
            {lines.map((line, index) => (
              <tr key={index}>
                <td>{line.comment}</td>
                {hasValues && <td>{line.value}</td>}
                <td>{line.description}</td>
                <td>{line.designators.join(", ")}</td>
                <td>{line.footprint}</td>
                <td>{line.libRef}</td>
                <td>{line.quantity}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="hint">
        {t("{total} parts in {lines} lines", { total, lines: lines.length })}
      </p>
    </Dialog>
  );
}
