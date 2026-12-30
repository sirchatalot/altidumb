// Edit, Paste Special on a board: what copies have in common with what was copied.

import { useState } from "react";
import type { PasteOptions } from "./api";
import { attempt, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import type { ArrayLayout } from "./arrays";
import { paste, pasteArray } from "./tools";
import { parseLength } from "./units";
import { t } from "./language";

type Flag = "onLayer" | "keepNets" | "sameDesignators" | "joinClasses";

/** What was chosen last. Altium's documentation doesn't say what is ticked at first. */
let last: Record<Flag, boolean> = {
  onLayer: false,
  keepNets: true,
  sameDesignators: false,
  joinClasses: false,
};

/** What was typed last for an array. */
let lastArray = { isCircular: false, count: "8", step: "1", rotate: true, x: "100mil", y: "0mil", degrees: "45" };

export function PasteArrayDialog({ space, how }: { space: Space; how: PasteOptions }) {
  const units = space.units.use();
  const [now, setNow] = useState(lastArray);
  const [count, step, degrees] = [now.count, now.step, now.degrees].map((text) => Number(text.trim() || "NaN"));
  const [x, y] = [now.x, now.y].map((text) => parseLength(text, units));
  const problem = () => {
    if (!Number.isInteger(count) || count < 1 || count > 1000) return t("Item Count has to be from 1 to 1000");
    if (!Number.isInteger(step)) return t("Text Increment has to be a whole number");
    if (now.isCircular) return Number.isFinite(degrees) && degrees !== 0 ? "" : t("The spacing has to be an angle");
    if (x === null || y === null) return t("A spacing isn't a length");
    return x === 0 && y === 0 && count > 1 ? t("All copies would be in the same place") : "";
  };
  const wrong = problem();
  const accept = () => {
    if (wrong) return;
    lastArray = now;
    dialog.value = null;
    const layout: ArrayLayout = now.isCircular
      ? { type: "circular", count, degrees, rotate: now.rotate }
      : { type: "linear", count, spacing: [x!, y!] };
    attempt(pasteArray(space, layout, how, step), t("Paste Array"));
  };
  const field = (key: "count" | "step" | "x" | "y" | "degrees", label: string) => (
    <label>
      {label}
      <input value={now[key]} onChange={(event) => setNow({ ...now, [key]: event.target.value })} />
    </label>
  );
  const kind = (label: string, isCircular: boolean) => (
    <label className="option">
      <input type="radio" checked={now.isCircular === isCircular} onChange={() => setNow({ ...now, isCircular })} />
      {label}
    </label>
  );
  return (
    <Dialog title={t("Setup Paste Array")} accept={accept}>
      {field("count", t("Item Count"))}
      {field("step", t("Text Increment"))}
      {kind(t("Linear"), false)}
      {kind(t("Circular"), true)}
      {now.isCircular ? (
        <>
          {field("degrees", t("Spacing (degrees)"))}
          <label className="option">
            <input
              type="checkbox"
              checked={now.rotate}
              onChange={(event) => setNow({ ...now, rotate: event.target.checked })}
            />
            {t("Rotate Item to Match")}
          </label>
        </>
      ) : (
        <>
          {field("x", t("X-Spacing"))}
          {field("y", t("Y-Spacing"))}
        </>
      )}
      <p className={wrong ? "wrong" : "hint"}>{wrong || t("The increment is for the numbers of pads in a footprint.")}</p>
    </Dialog>
  );
}

export function PasteSpecialDialog({ space }: { space: Space }) {
  const [now, setNow] = useState(last);
  const options = (): PasteOptions => {
    last = now;
    const { onLayer, ...others } = now;
    return { ...others, layer: onLayer ? space.currentLayer : null };
  };
  const accept = () => {
    dialog.value = null;
    attempt(paste(space, false, options()));
  };
  const array = (
    <button
      key="array"
      type="button"
      onClick={() => {
        dialog.value = <PasteArrayDialog space={space} how={options()} />;
      }}
    >
      {t("Paste Array...")}
    </button>
  );
  const flag = (key: Flag, label: string) => (
    <label className="option">
      <input
        type="checkbox"
        checked={now[key]}
        onChange={(event) => setNow({ ...now, [key]: event.target.checked })}
      />
      {label}
    </label>
  );
  return (
    <Dialog title={t("Paste Special")} accept={accept} buttons={[t("Paste"), array]}>
      <h3>{t("Paste Attributes")}</h3>
      {flag("onLayer", t("Paste on current layer"))}
      {flag("keepNets", t("Keep net name"))}
      {flag("sameDesignators", t("Duplicate designator"))}
      {flag("joinClasses", t("Add to component class"))}
    </Dialog>
  );
}
