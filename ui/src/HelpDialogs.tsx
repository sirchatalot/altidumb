// Help, Shortcut Keys and About, and Reports, Board Information.

import { useEffect, useMemo, useState } from "react";
import { version } from "../../package.json";
import type { Value } from "./api";
import { Dialog } from "./dialogs";
import { enter, UNLOCKED } from "./duel";
import { DuelView } from "./DuelView";
import { matching, shortcuts } from "./shortcuts";
import { length } from "./units";

export function ShortcutsDialog() {
  const all = useMemo(shortcuts, []);
  const [text, setText] = useState("");
  const found = matching(all, text);
  return (
    <Dialog title="Shortcut Keys" wide buttons={["Close"]}>
      <input
        autoFocus
        aria-label="Find a command"
        placeholder="Find a command, or keys"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <div className="table shortcuts">
        <table>
          <thead>
            <tr>
              <th>Command</th>
              <th>Keys</th>
              <th>Where</th>
            </tr>
          </thead>
          <tbody>
            {found.map(({ name, keys, where }) => (
              <tr key={`${where} ${name} ${keys[0]}`}>
                <td>{name}</td>
                <td>
                  {keys.map((key) => (
                    <kbd key={key}>{key}</kbd>
                  ))}
                </td>
                <td>{where}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="hint">
        Keys with commas are typed one after another. On a Mac, Cmd works like Ctrl, except where macOS needs it.
      </p>
    </Dialog>
  );
}

export function AboutDialog() {
  const [progress, setProgress] = useState(0);
  const isOpen = progress === UNLOCKED;
  useEffect(() => {
    if (isOpen) return;
    const watch = (event: KeyboardEvent) => setProgress((before) => enter(before, event.key));
    window.addEventListener("keydown", watch, true);
    return () => window.removeEventListener("keydown", watch, true);
  }, [isOpen]);
  return (
    <Dialog title="About Altidumb" buttons={["Close"]}>
      <p>
        <b>Altidumb {version}</b>
      </p>
      {isOpen ? (
        <DuelView />
      ) : (
        <>
          <p>An open source schematic and PCB editor for Altium Designer files.</p>
          <p className="selectable">https://github.com/sirchatalot/altidumb</p>
          <p>Licensed under MIT or Apache 2.0, as you like.</p>
          <p>Special shout-outs to the GD32 fan club.</p>
          <p className="hint">
            An independent project. It is not affiliated with or endorsed by Altium. Altium Designer is a trademark of
            its owner.
          </p>
        </>
      )}
    </Dialog>
  );
}

const shown = (value: Value) => {
  if (value.type === "length") return `${length(value.value, "mil")} (${length(value.value, "mm")})`;
  return value.type === "text" ? value.value : "";
};

export function BoardInformationDialog({ facts }: { facts: [string, string, Value][] }) {
  const sections = [...new Set(facts.map(([section]) => section))];
  return (
    <Dialog title="Board Information" buttons={["Close"]}>
      <div className="table information">
        <table>
          {sections.map((section) => (
            <tbody key={section}>
              <tr className="title">
                <td colSpan={2}>{section}</td>
              </tr>
              {facts
                .filter(([own]) => own === section)
                .map(([, name, value]) => (
                  <tr key={name}>
                    <td>{name}</td>
                    <td>{shown(value)}</td>
                  </tr>
                ))}
            </tbody>
          ))}
        </table>
      </div>
    </Dialog>
  );
}
