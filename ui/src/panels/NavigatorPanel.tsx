import { useEffect, useMemo, useState } from "react";
import { api, type Pair } from "../api";
import { active, attempt, change, goTo } from "../app";
import { askForText } from "../dialogs";
import { pairsByName } from "../pairs";
import type { Space } from "../space";

type Mode = "nets" | "components" | "pairs";

/** The nets and components of the document: Navigator for sheets, PCB for boards. */
export function NavigatorPanel() {
  const space = active.use();
  if (!space) return <p className="panel empty">No document is open</p>;
  return <Navigator key={`${space.place.path}:${space.place.page}`} space={space} />;
}

function Navigator({ space }: { space: Space }) {
  const [mode, setMode] = useState<Mode>("nets");
  const isBoard = space.kind === "board";
  return (
    <div className="panel list">
      <select value={mode} onChange={(event) => setMode(event.target.value as Mode)}>
        <option value="nets">Nets</option>
        <option value="components">Components</option>
        {isBoard && <option value="pairs">Differential Pairs Editor</option>}
      </select>
      {mode === "pairs" ? <Pairs space={space} /> : <Names key={mode} space={space} mode={mode} />}
    </div>
  );
}

function Names({ space, mode }: { space: Space; mode: "nets" | "components" }) {
  const [text, setText] = useState("");
  const highlight = space.highlight.use();
  space.selection.use();
  space.version.use();
  const { info } = space;
  const natural = useMemo(() => new Intl.Collator(undefined, { numeric: true }), []);
  const rows = useMemo(() => {
    const wanted = text.toLowerCase();
    const items =
      mode === "nets"
        ? info.nets.map((n) => ({ name: n.name, detail: String(n.nodes), object: -1 }))
        : info.components.map((c) => ({ ...c, detail: "" }));
    return items
      .filter((r) => r.name.toLowerCase().includes(wanted))
      .sort((a, b) => natural.compare(a.name, b.name));
  }, [info, mode, text, natural]);

  return (
    <>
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
    </>
  );
}

/** The differential pairs of a board, as in the PCB panel of Altium. */
function Pairs({ space }: { space: Space }) {
  const [pairs, setPairs] = useState<Pair[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const version = space.version.use();
  useEffect(() => {
    let isCurrent = true;
    void attempt(api.pairs(space.place).then((found) => isCurrent && setPairs(found)));
    return () => {
      isCurrent = false;
    };
  }, [space, version]);
  const own = pairs.find((p) => p.name === chosen);
  const set = (pairs: Pair[]) => attempt(change(space, () => ({ type: "pairs", pairs }), false));

  const show = async (pair: Pair) => {
    setChosen(pair.name);
    const nets = [pair.positive, pair.negative].map((net) => api.netObjects(space.place, net));
    const objects = (await Promise.all(nets)).flat();
    if (objects.length === 0) return;
    space.setHighlight({ name: pair.name, objects });
    const { bounds } = await api.describe(space.place, objects);
    if (bounds) space.show(bounds);
  };
  const edit = async (old?: Pair) => {
    const texts = await askForText("Differential Pair", [
      { label: "Positive Net", text: old?.positive },
      { label: "Negative Net", text: old?.negative },
      { label: "Name", text: old?.name },
    ]);
    if (!texts) return;
    const [positive, negative, name] = texts.map((text) => text.trim());
    setChosen(name);
    await set([...pairs.filter((p) => p !== old), { name, positive, negative }]);
  };
  const names = () => pairsByName(space.info.nets.map((net) => net.name), pairs);
  return (
    <>
      <div className="buttons">
        <button onClick={() => attempt(edit())}>Add...</button>
        <button disabled={!own} onClick={() => attempt(edit(own))}>
          Edit...
        </button>
        <button disabled={!own} onClick={() => set(pairs.filter((p) => p !== own))}>
          Delete
        </button>
        <button
          disabled={names().length === 0}
          title="Makes a pair of each two nets whose names end with _P and _N, for example"
          onClick={() => set([...pairs, ...names()])}
        >
          Create From Nets
        </button>
      </div>
      <header>
        <span>Differential Pair</span>
        <span>Nets</span>
      </header>
      <ul>
        {pairs.map((pair) => (
          <li
            key={pair.name}
            className={pair === own ? "chosen" : ""}
            onClick={() => attempt(show(pair))}
            onDoubleClick={() => attempt(edit(pair))}
          >
            <span>{pair.name}</span>
            <span>
              {pair.positive}, {pair.negative}
            </span>
          </li>
        ))}
      </ul>
    </>
  );
}
