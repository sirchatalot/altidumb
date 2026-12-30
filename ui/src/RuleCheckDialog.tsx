// Tools, Design Rule Check: which kinds of rule are checked, and running the check.

import { useState } from "react";
import type { RuleKind, RuleSets } from "./api";
import { attempt, change, checkRules, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { set as setPreferences, settings } from "./settings";
import { watch } from "./violations";
import { t } from "./language";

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
      title={t("Design Rule Checker")}
      wide
      accept={() => attempt(keep().then(() => checkRules(space)))}
      onClose={() => attempt(keep())}
      buttons={[t("Run Design Rule Check...")]}
      cancel={t("Close")}
    >
      <label className="option">
        <input
          type="checkbox"
          checked={isOnline}
          onChange={(event) => setIsOnline(event.target.checked)}
        />
        {t("Online DRC: check while editing")}
      </label>
      <h3>{t("Rules To Check")}</h3>
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>{t("Rule")}</th>
              <th>{t("Category")}</th>
              <th>{t("Online")} {box("online", all, t("All online"))}</th>
              <th>{t("Batch")} {box("batch", all, t("All in a batch"))}</th>
            </tr>
          </thead>
          <tbody>
            {checked.map((kind) => (
              <tr key={kind.name}>
                <td>{t(kind.label)}</td>
                <td>{t(kind.group)}</td>
                <td>{box("online", [kind.name], t("{label} online", { label: t(kind.label) }))}</td>
                <td>{box("batch", [kind.name], t("{label} in a batch", { label: t(kind.label) }))}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {!sets && <p>{t("This board has no settings for this, so all of them are checked.")}</p>}
    </Dialog>
  );
}
