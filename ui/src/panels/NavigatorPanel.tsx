import { useMemo, useState } from "react";
import { active, attempt, goTo } from "../app";
import type { Space } from "../space";

/** The nets and components of the document: Navigator for sheets, PCB for boards. */
export function NavigatorPanel() {
  const space = active.use();
  if (!space) return <p className="panel empty">No document is open</p>;
  return <Navigator key={`${space.place.path}:${space.place.page}`} space={space} />;
}

function Navigator({ space }: { space: Space }) {
  const [mode, setMode] = useState<"nets" | "components">("nets");
  const [text, setText] = useState("");
  const highlight = space.highlight.use();
  space.selection.use();
  const natural = useMemo(() => new Intl.Collator(undefined, { numeric: true }), []);
  const rows = useMemo(() => {
    const wanted = text.toLowerCase();
    const items =
      mode === "nets"
        ? space.info.nets.map((n) => ({ name: n.name, detail: String(n.nodes), object: -1 }))
        : space.info.components.map((c) => ({ ...c, detail: "" }));
    return items
      .filter((r) => r.name.toLowerCase().includes(wanted))
      .sort((a, b) => natural.compare(a.name, b.name));
  }, [space, mode, text, natural]);

  return (
    <div className="panel list">
      <select value={mode} onChange={(event) => setMode(event.target.value as typeof mode)}>
        <option value="nets">Nets</option>
        <option value="components">Components</option>
      </select>
      <input
        placeholder="Filter"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <header>
        <span>{mode === "nets" ? "Name" : "Designator"}</span>
        <span>{mode === "nets" ? "Nodes" : ""}</span>
      </header>
      <ul>
        {rows.map((row, index) => {
          const chosen =
            mode === "nets"
              ? highlight?.name === row.name
              : space.selectedObjects.includes(row.object);
          return (
            <li
              key={index}
              className={chosen ? "chosen" : ""}
              onClick={() =>
                attempt(
                  mode === "nets"
                    ? space.highlightNet(row.name, true)
                    : goTo(space.place, [row.object]),
                )
              }
            >
              <span>{row.name}</span>
              <span>{row.detail}</span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
