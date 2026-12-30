import { useState } from "react";
import type { Along } from "./api";
import { attempt, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { arrange } from "./tools";
import { t } from "./language";

type Choice = Along | "none";

/** Lines up the selection in both directions at once. */
export function AlignDialog({ space }: { space: Space }) {
  const [horizontal, setHorizontal] = useState<Choice>("none");
  const [vertical, setVertical] = useState<Choice>("none");
  const [toGrid, setToGrid] = useState(false);
  const isSheet = space.editor === "sch";
  const evenly = isSheet ? t("Distribute equally") : t("Space equally");
  const accept = () => {
    dialog.value = null;
    const how = {
      horizontal: horizontal === "none" ? null : horizontal,
      vertical: vertical === "none" ? null : vertical,
    };
    const grid = toGrid ? { grid: space.snapPitch.value } : {};
    attempt(arrange(space, { ...how, ...grid }));
  };
  return (
    <Dialog title={t("Align Objects")} accept={accept}>
      <label>
        {t("Horizontal")}
        <select
          autoFocus
          value={horizontal}
          onChange={(event) => setHorizontal(event.target.value as Choice)}
        >
          <option value="none">{t("No Change")}</option>
          <option value="low">{t("Left")}</option>
          <option value="center">{t("Center")}</option>
          <option value="high">{t("Right")}</option>
          <option value="distribute">{evenly}</option>
        </select>
      </label>
      <label>
        {t("Vertical")}
        <select value={vertical} onChange={(event) => setVertical(event.target.value as Choice)}>
          <option value="none">{t("No Change")}</option>
          <option value="high">{t("Top")}</option>
          <option value="center">{t("Center")}</option>
          <option value="low">{t("Bottom")}</option>
          <option value="distribute">{evenly}</option>
        </select>
      </label>
      {isSheet && (
        <label className="option">
          <input type="checkbox" checked={toGrid} onChange={(e) => setToGrid(e.target.checked)} />
          {t("Move primitives to grid")}
        </label>
      )}
    </Dialog>
  );
}
