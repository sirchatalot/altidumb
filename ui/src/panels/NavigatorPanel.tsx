import { useEffect, useMemo, useState } from "react";
import { api, type NetLength, type Pair, type PlanePart } from "../api";
import { active, attempt, change, goTo } from "../app";
import { askForText } from "../dialogs";
import { pairsByName } from "../pairs";
import { choosePlaneNet } from "../planes";
import type { Space } from "../space";
import { length } from "../units";

type Mode = "nets" | "components" | "pairs" | "planes";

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
    <div className={`panel list${isBoard && mode === "nets" ? " lengths" : ""}`}>
      <select value={mode} onChange={(event) => setMode(event.target.value as Mode)}>
        <option value="nets">Nets</option>
        <option value="components">Components</option>
        {isBoard && <option value="pairs">Differential Pairs Editor</option>}
        {isBoard && <option value="planes">Split Plane Editor</option>}
      </select>
      {mode === "pairs" && <Pairs space={space} />}
      {mode === "planes" && <Planes space={space} />}
      {(mode === "nets" || mode === "components") && (
        <Names key={mode} space={space} mode={mode} />
      )}
    </div>
  );
}

function Names({ space, mode }: { space: Space; mode: "nets" | "components" }) {
  const [text, setText] = useState("");
  const highlight = space.highlight.use();
  const units = space.units.use();
  space.selection.use();
  const version = space.version.use();
  const { info } = space;
  const [lengths, setLengths] = useState<Map<string, NetLength> | null>(null);
  const isRouted = mode === "nets" && space.kind === "board";
  useEffect(() => {
    if (!isRouted) return;
    let isCurrent = true;
    const load = async () => {
      const found = await api.netLengths(space.place);
      if (isCurrent) setLengths(new Map(found.map((l) => [l.net, l])));
    };
    void attempt(load());
    return () => {
      isCurrent = false;
    };
  }, [space, version, isRouted]);
  const routed = (net: string) => {
    const own = lengths?.get(net);
    if (!own) return <span />;
    const { least, most } = own;
    const isWrong = least !== null && most !== null && (own.length < least || own.length > most);
    const wanted =
      least !== null && most !== null
        ? `The rules ask for ${length(least, units)} to ${length(most, units)}`
        : undefined;
    return (
      <span className={isWrong ? "wrong" : ""} title={wanted}>
        {length(own.length, units)}
      </span>
    );
  };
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
        {isRouted && <span>Routed Length</span>}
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
              {isRouted && routed(row.name)}
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** The internal planes of a board, and the parts that lines split them into. */
function Planes({ space }: { space: Space }) {
  const [parts, setParts] = useState<PlanePart[]>([]);
  const [chosen, setChosen] = useState<number | null>(null);
  const version = space.version.use();
  useEffect(() => {
    let isCurrent = true;
    void attempt(api.planes(space.place).then((found) => isCurrent && setParts(found)));
    return () => {
      isCurrent = false;
    };
  }, [space, version]);
  if (parts.length === 0) return <p className="empty">The layer stack has no internal planes.</p>;
  const name = (layer: number) => space.info.layers.find((l) => l.id === layer)?.name;
  const show = async (part: PlanePart, at: number) => {
    setChosen(at);
    space.setLayer(part.layer);
    const [x, y] = [0, 1].map((i) => part.outline.map((p) => p[i]));
    space.show([Math.min(...x), Math.min(...y), Math.max(...x), Math.max(...y)]);
    if (part.net) await space.highlightNet(part.net);
  };
  return (
    <>
      <header>
        <span>Split Planes</span>
        <span>Nodes</span>
      </header>
      <ul>
        {parts.map((part, at) => (
          <li
            key={at}
            className={at === chosen ? "chosen" : ""}
            onClick={() => attempt(show(part, at))}
            onDoubleClick={() => attempt(choosePlaneNet(space, part.layer, inside(part)))}
          >
            <span>
              {part.net ?? "No Net"} ({name(part.layer)})
            </span>
            <span>{part.objects.length}</span>
          </li>
        ))}
      </ul>
    </>
  );
}

/** A point that is nearer to this part than to any other. */
const inside = (part: PlanePart) => part.outline[0];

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
