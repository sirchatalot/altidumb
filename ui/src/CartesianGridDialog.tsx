// Ctrl+G on boards: Altium's Cartesian Grid Editor for the Global Board Snap Grid.

import { useState } from "react";
import { dialog } from "./app";
import { Dialog } from "./dialogs";
import {
  adjustHex,
  DEFAULT_COARSE_COLOR,
  DEFAULT_FINE_COLOR,
  GRID_PRESETS_MM,
  GRID_PRESETS_MIL,
  type BoardGrid,
  type GridMultiplier,
  type GridStyle,
} from "./grid";
import { t } from "./language";
import type { Space } from "./space";
import { length, parseLength } from "./units";

const STYLE_LABELS: [GridStyle, () => string][] = [
  ["dots", () => t("Dots")],
  ["lines", () => t("Lines")],
  ["none", () => t("Do Not Draw")],
];

const MULTIPLIER_LABELS: [GridMultiplier, () => string][] = [
  [2, () => t("2x Grid Step")],
  [5, () => t("5x Grid Step")],
  [10, () => t("10x Grid Step")],
];

export function CartesianGridDialog({ space }: { space: Space }) {
  const styles = STYLE_LABELS.map(([value, label]) => [value, label()] as const);
  const multipliers = MULTIPLIER_LABELS.map(([value, label]) => [value, label()] as const);
  const units = space.units.value;
  const initial = space.boardGrid.value;
  const [grid, setGrid] = useState<BoardGrid>({ ...initial });
  const [typedX, setTypedX] = useState<string | null>(null);
  const [typedY, setTypedY] = useState<string | null>(null);

  const presets = units === "mm" ? GRID_PRESETS_MM : GRID_PRESETS_MIL;
  const unitTag = units === "mm" ? "mm" : "mil";

  const parseStep = (text: string): number | null => {
    const mils = parseLength(text, units);
    return mils !== null && mils > 0 ? mils : null;
  };

  const invalidX = typedX !== null && parseStep(typedX) === null;
  const invalidY = !grid.linked && typedY !== null && parseStep(typedY) === null;

  const updateX = (text: string) => {
    setTypedX(text);
    const mils = parseStep(text);
    if (mils !== null) {
      setGrid((prev) => ({ ...prev, stepX: mils, stepY: prev.linked ? mils : prev.stepY }));
      if (grid.linked) setTypedY(null);
    }
  };

  const updateY = (text: string) => {
    setTypedY(text);
    const mils = parseStep(text);
    if (mils !== null) setGrid((prev) => ({ ...prev, stepY: mils }));
  };

  const toggleLinked = () => {
    setGrid((prev) => {
      const linked = !prev.linked;
      return { ...prev, linked, stepY: linked ? prev.stepX : prev.stepY };
    });
    setTypedY(null);
  };

  const apply = (): boolean => {
    if (invalidX || invalidY) return false;
    space.setBoardGrid(grid);
    return true;
  };

  const accept = () => {
    if (apply()) dialog.value = null;
  };

  const resetColors = () =>
    setGrid((prev) => ({
      ...prev,
      fine: "dots",
      coarse: "lines",
      multiplier: 10,
      fineColor: DEFAULT_FINE_COLOR,
      coarseColor: DEFAULT_COARSE_COLOR,
    }));

  const shadeColors = (delta: number) =>
    setGrid((prev) => ({
      ...prev,
      fineColor: adjustHex(prev.fineColor, delta),
      coarseColor: adjustHex(prev.coarseColor, delta),
    }));

  const listId = "cartesian-grid-presets";

  return (
    <Dialog
      title={t("Cartesian Grid Editor [{unit}]", { unit: unitTag })}
      wide
      movable="grid"
      accept={accept}
      buttons={[
        t("OK"),
        <button key="apply" type="button" disabled={invalidX || invalidY} onClick={() => apply()}>
          {t("Apply")}
        </button>,
      ]}
    >
      <datalist id={listId}>
        {presets.map((value) => (
          <option key={value} value={`${value}${unitTag}`} />
        ))}
      </datalist>
      <div className="cartesian-grid">
        <div className="grid-column">
          <h4>{t("Settings")}</h4>
          <label>
            {t("Name")}
            <input value={t("Global Board Snap Grid")} disabled />
          </label>
          <h4>{t("Steps")}</h4>
          <div className="grid-steps">
            <div className="grid-step-fields">
              <label>
                {t("Step X")}
                <input
                  list={listId}
                  value={typedX ?? length(grid.stepX, units)}
                  aria-invalid={invalidX}
                  onChange={(e) => updateX(e.target.value)}
                  onBlur={() => {
                    if (typedX !== null && parseStep(typedX) !== null) setTypedX(null);
                  }}
                />
              </label>
              <label>
                {t("Step Y")}
                <input
                  list={listId}
                  value={grid.linked ? length(grid.stepX, units) : (typedY ?? length(grid.stepY, units))}
                  disabled={grid.linked}
                  aria-invalid={invalidY}
                  onChange={(e) => updateY(e.target.value)}
                  onBlur={() => {
                    if (typedY !== null && parseStep(typedY) !== null) setTypedY(null);
                  }}
                />
              </label>
            </div>
            <button
              type="button"
              className={grid.linked ? "link-steps linked" : "link-steps"}
              aria-pressed={grid.linked}
              title={grid.linked ? t("Unlink Step X and Step Y") : t("Link Step X and Step Y")}
              onClick={toggleLinked}
            >
              {grid.linked ? t("Linked") : t("Unlinked")}
            </button>
          </div>
        </div>

        <div className="grid-column">
          <h4>{t("Display")}</h4>
          <div className="grid-display-row">
            <label>
              {t("Fine")}
              <select
                value={grid.fine}
                onChange={(e) => setGrid({ ...grid, fine: e.target.value as GridStyle })}
              >
                {styles.map(([value, text]) => (
                  <option key={value} value={value}>
                    {text}
                  </option>
                ))}
              </select>
            </label>
            <input
              type="color"
              aria-label={t("Fine Grid Color")}
              value={grid.fineColor}
              onChange={(e) => setGrid({ ...grid, fineColor: e.target.value })}
            />
            <button type="button" className="link-button" onClick={resetColors}>
              {t("Reset to Default")}
            </button>
          </div>
          <div className="grid-display-row">
            <label>
              {t("Coarse")}
              <select
                value={grid.coarse}
                onChange={(e) => setGrid({ ...grid, coarse: e.target.value as GridStyle })}
              >
                {styles.map(([value, text]) => (
                  <option key={value} value={value}>
                    {text}
                  </option>
                ))}
              </select>
            </label>
            <input
              type="color"
              aria-label={t("Coarse Grid Color")}
              value={grid.coarseColor}
              onChange={(e) => setGrid({ ...grid, coarseColor: e.target.value })}
            />
            <span className="shade-buttons">
              <button type="button" className="link-button" onClick={() => shadeColors(24)}>
                {t("Lighter")}
              </button>
              <button type="button" className="link-button" onClick={() => shadeColors(-24)}>
                {t("Darker")}
              </button>
            </span>
          </div>
          <label>
            {t("Multiplier")}
            <select
              value={grid.multiplier}
              onChange={(e) => setGrid({ ...grid, multiplier: Number(e.target.value) as GridMultiplier })}
            >
              {multipliers.map(([value, text]) => (
                <option key={value} value={value}>
                  {text}
                </option>
              ))}
            </select>
          </label>
          <p className="hint">
            {t("Global Board Grid is the default grid for areas not covered by a custom grid. The origin of the Global Board Grid is always the Board Origin.")}
          </p>
        </div>
      </div>
    </Dialog>
  );
}
