// Tools, Polygon Pours, Polygon Manager: all polygons of a board, and the order they are poured in.

import { useMemo, useState } from "react";
import type { PolygonEntry } from "./api";
import { change, dialog } from "./app";
import { Dialog } from "./dialogs";
import { byArea, moved, reordered } from "./polygons";
import type { Space } from "./space";
import { length } from "./units";

export function PolygonDialog({ space, polygons }: { space: Space; polygons: PolygonEntry[] }) {
  const [now, setNow] = useState(() => reordered(polygons));
  const [chosen, setChosen] = useState<number | null>(null);
  const [error, setError] = useState("");
  const units = space.units.use();
  const layers = useMemo(
    () => new Map(space.info.layers.map((layer) => [layer.id, layer.name])),
    [space],
  );
  const set = (index: number, changed: Partial<PolygonEntry>) =>
    setNow(now.map((p) => (p.index === index ? { ...p, ...changed } : p)));
  const accept = async () => {
    const old = new Map(polygons.map((p) => [p.index, p]));
    const isNew = (p: PolygonEntry) => JSON.stringify(p) !== JSON.stringify(old.get(p.index));
    const changed = now.filter(isNew);
    try {
      if (changed.length > 0) {
        await change(space, () => ({ type: "polygons", polygons: changed }), false);
      }
      dialog.value = null;
    } catch (error) {
      setError(String(error));
    }
  };
  const move = (by: 1 | -1) => chosen !== null && setNow(moved(now, chosen, by));
  const all = (key: "shelved" | "locked", on: boolean) =>
    setNow(now.map((p) => ({ ...p, [key]: on })));
  const box = (p: PolygonEntry, key: "shelved" | "locked" | "ignoreViolations", label: string) => (
    <input
      type="checkbox"
      aria-label={label}
      checked={p[key]}
      onChange={(event) => set(p.index, { [key]: event.target.checked })}
    />
  );
  // Areas are in squares of the unit.
  const side = (area: number) => {
    const unit = units === "mm" ? 0.0254 : 1;
    return `${(area * unit * unit).toFixed(units === "mm" ? 2 : 0)} sq ${units}`;
  };
  const wouldMove = (by: 1 | -1) => chosen !== null && moved(now, chosen, by) !== now;
  return (
    <Dialog title="Polygon Pour Manager" wide accept={() => void accept()}>
      <div className="buttons">
        <button type="button" disabled={!wouldMove(-1)} onClick={() => move(-1)}>
          Move Up
        </button>
        <button type="button" disabled={!wouldMove(1)} onClick={() => move(1)}>
          Move Down
        </button>
        <button
          type="button"
          title="The smallest first on each layer, so that larger ones make way for them"
          onClick={() => setNow(byArea(now))}
        >
          Auto Generate
        </button>
        <button type="button" onClick={() => all("shelved", true)}>
          Shelve All
        </button>
        <button type="button" onClick={() => all("shelved", false)}>
          Unshelve All
        </button>
      </div>
      <div className="table stack">
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Layer</th>
              <th>Net</th>
              <th>Area</th>
              <th>Shelved</th>
              <th>Locked</th>
              <th title="Ignore On-Line DRC Violations">Ignore DRC</th>
              <th>Modified</th>
            </tr>
          </thead>
          <tbody>
            {now.map((p) => (
              <tr
                key={p.index}
                className={p.index === chosen ? "chosen" : ""}
                onPointerDown={() => setChosen(p.index)}
                onFocus={() => setChosen(p.index)}
              >
                <td>
                  <input
                    aria-label="Name"
                    value={p.name}
                    onChange={(event) => set(p.index, { name: event.target.value })}
                  />
                </td>
                <td>{layers.get(p.layer)}</td>
                <td>{p.net ?? "No Net"}</td>
                <td title={`As a square: ${length(Math.sqrt(p.area), units)}`}>{side(p.area)}</td>
                <td>{box(p, "shelved", "Shelved")}</td>
                <td>{box(p, "locked", "Locked")}</td>
                <td>{box(p, "ignoreViolations", "Ignore On-Line DRC Violations")}</td>
                <td>{p.modified ? "Yes" : ""}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p>On each layer, polygons are poured from the top of the list down. Later ones make way.</p>
      {error && <p className="error">{error}</p>}
    </Dialog>
  );
}
