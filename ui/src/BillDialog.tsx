import { save as askWhere } from "@tauri-apps/plugin-dialog";
import { api, type BomLine } from "./api";
import { attempt } from "./app";
import { Dialog } from "./dialogs";

/** The parts of the project, as Altium's Report Manager lists them. */
export function BillDialog({ path, lines }: { path: string; lines: BomLine[] }) {
  const save = async () => {
    const to = await askWhere({
      defaultPath: path.replace(/\.[^.]*$/, ".csv"),
      filters: [{ name: "CSV (Comma Delimited)", extensions: ["csv"] }],
    });
    if (to) await api.exportBill(path, to);
  };
  const hasValues = lines.some((line) => line.value !== "");
  const total = lines.reduce((sum, line) => sum + line.quantity, 0);
  const others = (
    <button key="export" type="button" onClick={() => attempt(save())}>
      Export...
    </button>
  );
  return (
    <Dialog title="Bill of Materials" wide buttons={["OK", others]}>
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>Comment</th>
              {hasValues && <th>Value</th>}
              <th>Description</th>
              <th>Designator</th>
              <th>Footprint</th>
              <th>LibRef</th>
              <th>Quantity</th>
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
        {total} parts in {lines.length} lines
      </p>
    </Dialog>
  );
}
