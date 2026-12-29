// Reports, Before You Order: what usually goes wrong, and what the form of a manufacturer asks for.

import { useState } from "react";
import type { Advice, Readiness } from "./api";
import { attempt, dialog, goTo, makeOutput } from "./app";
import { Dialog } from "./dialogs";
import { set as setPreferences, settings } from "./settings";
import type { Space } from "./space";
import { length } from "./units";

const MARKS = { fine: "\u2713", look: "!", wrong: "\u2717" };
const SAID = { fine: "Fine", look: "Worth a look", wrong: "Wrong" };

/** Whether somebody should see the list before files are written. */
export const needsLook = (list: Readiness) => list.advice.some((line) => line.verdict !== "fine");

export function OrderDialog({ space, list, wasAsked }: { space: Space; list: Readiness; wasAsked: boolean }) {
  const [first, setFirst] = useState(settings.value.checkBeforeOrder);
  const write = "Write Gerber Files";
  const show = (line: Advice) => {
    if (line.objects.length === 0) return;
    dialog.value = null;
    void attempt(goTo(space.place, line.objects));
  };
  return (
    <Dialog
      title="Before You Order"
      wide
      accept={() => {
        dialog.value = null;
        void attempt(makeOutput(space, "gerbers"));
      }}
      buttons={[needsLook(list) ? `${write} Anyway` : write]}
      cancel="Close"
    >
      <div className="table order">
        <table>
          <tbody>
            {list.advice.map((line) => (
              <tr
                key={line.what}
                className={line.objects.length > 0 ? "leads" : ""}
                title={line.objects.length > 0 ? "Show it on the board" : undefined}
                onClick={() => show(line)}
              >
                <td className={line.verdict} aria-label={SAID[line.verdict]}>
                  {MARKS[line.verdict]}
                </td>
                <td>{line.what}</td>
                <td>{line.text}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <h3>For the Order Form</h3>
      <div className="table order">
        <table>
          <tbody>
            {list.order.map(([name, value]) => (
              <tr key={name}>
                <td>{name}</td>
                <td className="selectable">
                  {value.type === "length" ? `${length(value.value, "mm")} (${length(value.value, "mil")})` : null}
                  {value.type === "text" ? value.value : null}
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
        Look at this before writing Gerber files, if there is something to see
      </label>
      {wasAsked ? null : <p className="hint">No files were written yet.</p>}
    </Dialog>
  );
}
