// Reports, Before You Order: what usually goes wrong, and what the form of a manufacturer asks for.

import { useState } from "react";
import type { Advice, Readiness } from "./api";
import { attempt, dialog, goTo, makeOutput } from "./app";
import { Dialog } from "./dialogs";
import { set as setPreferences, settings } from "./settings";
import type { Space } from "./space";
import { length } from "./units";
import { t, told } from "./language";

const MARKS = { fine: "\u2713", look: "!", wrong: "\u2717" };
const SAID = { fine: t("Fine"), look: t("Worth a look"), wrong: t("Wrong") };

/** Whether somebody should see the list before files are written. */
export const needsLook = (list: Readiness) => list.advice.some((line) => line.verdict !== "fine");

export function OrderDialog({ space, list, wasAsked }: { space: Space; list: Readiness; wasAsked: boolean }) {
  const [first, setFirst] = useState(settings.value.checkBeforeOrder);
  const show = (line: Advice) => {
    if (line.objects.length === 0) return;
    dialog.value = null;
    void attempt(goTo(space.place, line.objects));
  };
  return (
    <Dialog
      title={t("Before You Order")}
      wide
      accept={() => {
        dialog.value = null;
        void attempt(makeOutput(space, "gerbers"));
      }}
      buttons={[needsLook(list) ? t("Write Gerber Files Anyway") : t("Write Gerber Files")]}
      cancel={t("Close")}
    >
      <div className="table order">
        <table>
          <tbody>
            {list.advice.map((line) => (
              <tr
                key={line.what}
                className={line.objects.length > 0 ? "leads" : ""}
                title={line.objects.length > 0 ? t("Show it on the board") : undefined}
                onClick={() => show(line)}
              >
                <td className={line.verdict} aria-label={SAID[line.verdict]}>
                  {MARKS[line.verdict]}
                </td>
                <td>{t(line.what)}</td>
                <td>{told(line.text)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <h3>{t("For the Order Form")}</h3>
      <div className="table order">
        <table>
          <tbody>
            {list.order.map(([name, value]) => (
              <tr key={name}>
                <td>{told(name)}</td>
                <td className="selectable">
                  {value.type === "length" ? `${length(value.value, "mm")} (${length(value.value, "mil")})` : null}
                  {value.type === "text" ? told(value.value) : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <label className="option">
        <input
          type="checkbox"
          checked={first}
          onChange={(event) => {
            setFirst(event.target.checked);
            setPreferences({ checkBeforeOrder: event.target.checked });
          }}
        />
        {t("Look at this before writing Gerber files, if there is something to see")}
      </label>
      {wasAsked ? null : <p className="hint">{t("No files were written yet.")}</p>}
    </Dialog>
  );
}
