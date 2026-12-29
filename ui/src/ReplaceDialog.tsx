// Edit, Replace Text: shows each text with what it would become, before anything is changed.

import { useEffect, useState } from "react";
import { api, type Replaced, type Replacement } from "./api";
import { attempt, change, dialog, fileName, goTo, openDocument, reason, searchablePaths, spaceFor } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";

let last: Replacement = {
  find: "",
  replace: "",
  identifiers: "all",
  caseSensitive: false,
  wholeWords: false,
};

const keyOf = (path: string, { record }: Replaced) => `${path}\n${record}`;

export function ReplaceDialog({ space }: { space: Space }) {
  const [how, setHow] = useState(last);
  const [everywhere, setEverywhere] = useState(false);
  const [found, setFound] = useState<[string, Replaced][]>([]);
  const [left, setLeft] = useState<ReadonlySet<string>>(new Set());
  const [error, setError] = useState("");
  const here = space.place.path;

  useEffect(() => {
    let isCurrent = true;
    const paths = everywhere ? searchablePaths() : [here];
    // Not for each key, while somebody is typing.
    const timer = setTimeout(async () => {
      try {
        const all = how.find ? await api.replaceable(how, paths) : [];
        if (isCurrent) [setFound(all), setError("")];
      } catch (problem) {
        if (isCurrent) [setFound([]), setError(reason(problem))];
      }
    }, 150);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [how, everywhere, here]);

  const set = (changed: Partial<Replacement>) => setHow({ ...how, ...changed });
  const chosen = found.filter(([path, one]) => !left.has(keyOf(path, one)));
  const isEmpty = chosen.some(([, one]) => one.after === "");

  const replace = async () => {
    for (const path of new Set(chosen.map(([path]) => path))) {
      const records = chosen.filter(([own]) => own === path).map(([, one]) => one.record);
      // Opened, so that nothing changes out of sight.
      const { info } = await openDocument(path);
      const own = await spaceFor({ path, page: 0 }, info);
      await change(own, () => ({ type: "replaceText", how, records }), false);
    }
    await goTo(space.place);
  };
  const accept = () => {
    if (chosen.length === 0 || isEmpty || error) return;
    last = how;
    dialog.value = null;
    attempt(replace(), "Replace Text");
  };
  const flag = (key: "caseSensitive" | "wholeWords", label: string) => (
    <label className="option">
      <input type="checkbox" checked={how[key]} onChange={(event) => set({ [key]: event.target.checked })} />
      {label}
    </label>
  );
  const toggle = (key: string) => {
    const next = new Set(left);
    if (!next.delete(key)) next.add(key);
    setLeft(next);
  };
  return (
    <Dialog title="Replace Text" wide accept={accept} buttons={[`Replace ${chosen.length}`]}>
      <div className="replace">
        <label>
          Text To Find
          <input autoFocus value={how.find} onChange={(event) => set({ find: event.target.value })} />
        </label>
        <label>
          Replace With
          <input value={how.replace} onChange={(event) => set({ replace: event.target.value })} />
        </label>
        <label>
          Sheet Scope
          <select value={everywhere ? "all" : "one"} onChange={(event) => setEverywhere(event.target.value === "all")}>
            <option value="one">Current Document</option>
            <option value="all">Project and Open Documents</option>
          </select>
        </label>
        <label>
          Identifiers
          <select
            value={how.identifiers}
            onChange={(event) => set({ identifiers: event.target.value as Replacement["identifiers"] })}
          >
            <option value="all">All Identifiers</option>
            <option value="nets">Net Identifiers Only</option>
            <option value="designators">Designators Only</option>
          </select>
        </label>
        {flag("caseSensitive", "Case sensitive")}
        {flag("wholeWords", "Whole words only")}
      </div>
      <div className="table replaced">
        <table>
          <thead>
            <tr>
              <th />
              <th>Now</th>
              <th>Then</th>
              <th>Kind</th>
              <th>Document</th>
            </tr>
          </thead>
          <tbody>
            {found.map(([path, one]) => {
              const key = keyOf(path, one);
              return (
                <tr key={key} className={one.after === "" ? "wrong" : ""}>
                  <td>
                    <input
                      type="checkbox"
                      aria-label={`Replace ${one.before}`}
                      checked={!left.has(key)}
                      onChange={() => toggle(key)}
                    />
                  </td>
                  <td>{one.before}</td>
                  <td>{one.after}</td>
                  <td>{one.kind}</td>
                  <td>{fileName(path)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <p className={error || isEmpty ? "wrong" : "hint"}>
        {error ||
          (isEmpty ? "A text can't become empty. Clear its box to leave it as it is." : `${found.length} found`)}
      </p>
    </Dialog>
  );
}
