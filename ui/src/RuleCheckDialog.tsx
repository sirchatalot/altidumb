// Tools, Design Rule Check: which kinds of rule are checked, and running the check.

import { useState } from "react";
import type { RuleKind, RuleSets } from "./api";
import { attempt, change, checkRules, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { set as setPreferences, settings } from "./settings";
import { watch } from "./violations";

interface Props {
  space: Space;
  kinds: RuleKind[];
  /** Null if the board has none of its own. */
  sets: RuleSets | null;
}

type Which = keyof RuleSets;

export function RuleCheckDialog({ space, kinds, sets }: Props) {
  const checked = kinds.filter((kind) => kind.isChecked);
  const all = checked.map((kind) => kind.name);
  const [now, setNow] = useState<RuleSets>(sets ?? { online: [], batch: all });
  const [isOnline, setIsOnline] = useState(settings.value.onlineCheck);

  const set = (which: Which, names: string[], on: boolean) => {
    const others = now[which].filter((name) => !names.includes(name));
    setNow({ ...now, [which]: on ? [...others, ...names] : others });
  };
  const keep = async () => {
    dialog.value = null;
    if (isOnline !== settings.value.onlineCheck) {
      setPreferences({ onlineCheck: isOnline });
      if (!isOnline) space.showViolations([]);
      else await watch(space);
    }
    const same = (which: Which) =>
      now[which].length === sets?.[which].length && now[which].every((n) => sets[which].includes(n));
    if (sets && !(same("online") && same("batch"))) {
      await change(space, () => ({ type: "checks", checks: now }), false);
    }
  };
  const box = (which: Which, names: string[], label: string) => (
    <input
      type="checkbox"
      aria-label={label}
      disabled={!sets}
      checked={names.every((name) => now[which].includes(name))}
      onChange={(event) => set(which, names, event.target.checked)}
    />
  );
  return (
    <Dialog
      title="Design Rule Checker"
      wide
      accept={() => attempt(keep().then(() => checkRules(space)))}
      onClose={() => attempt(keep())}
      buttons={["Run Design Rule Check..."]}
      cancel="Close"
    >
      <label className="option">
        <input
          type="checkbox"
          checked={isOnline}
          onChange={(event) => setIsOnline(event.target.checked)}
        />
        Online DRC: check while editing
      </label>
      <h3>Rules To Check</h3>
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>Rule</th>
              <th>Category</th>
              <th>Online {box("online", all, "All online")}</th>
              <th>Batch {box("batch", all, "All in a batch")}</th>
            </tr>
          </thead>
          <tbody>
            {checked.map((kind) => (
              <tr key={kind.name}>
                <td>{kind.label}</td>
                <td>{kind.group}</td>
                <td>{box("online", [kind.name], `${kind.label} online`)}</td>
                <td>{box("batch", [kind.name], `${kind.label} in a batch`)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {!sets && <p>This board has no settings for this, so all of them are checked.</p>}
    </Dialog>
  );
}
