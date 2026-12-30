import { useEffect, useState } from "react";
import { api, type NetLength, type Pair, type PlanePart, type Rgb } from "../api";
import { active, attempt, change, goTo } from "../app";
import { changeNetColor, overrideNets } from "../ColorDialog";
import { askForText } from "../dialogs";
import { openAt } from "../menu";
import type { Item } from "../menus";
import { hex } from "../colors";
import { pairsByName } from "../pairs";
import { choosePlaneNet } from "../planes";
import { Signal } from "../signal";
import type { Sorting } from "../sorting";
import type { Space } from "../space";
import { length } from "../units";
import { Table, type Column } from "./Table";
import { menuLabel, t } from "../language";

/** The color of nets that have none of their own. */
const USUAL: Rgb = [158, 161, 117];

/** How each list is sorted, which stays while others are looked at. */
const orders = {
  nets: new Signal<Sorting>({ column: "", down: false }),
  components: new Signal<Sorting>({ column: "", down: false }),
  pairs: new Signal<Sorting>({ column: "", down: false }),
  planes: new Signal<Sorting>({ column: "", down: false }),
};

type Mode = "nets" | "components" | "pairs" | "planes";

/** The nets and components of the document: Navigator for sheets, PCB for boards. */
export function NavigatorPanel() {
  const space = active.use();
  if (!space) return <p className="panel empty">{t("No document is open")}</p>;
  return <Navigator key={`${space.place.path}:${space.place.page}`} space={space} />;
}

function Navigator({ space }: { space: Space }) {
  const [mode, setMode] = useState<Mode>("nets");
  const isBoard = space.kind === "board";
  return (
    <div className={`panel list${isBoard && mode === "nets" ? " lengths" : ""}`}>
      <select value={mode} onChange={(event) => setMode(event.target.value as Mode)}>
        <option value="nets">{t("Nets")}</option>
        <option value="components">{t("Components")}</option>
        {isBoard && <option value="pairs">{t("Differential Pairs Editor")}</option>}
        {isBoard && <option value="planes">{t("Split Plane Editor")}</option>}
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
        ? t("The rules ask for {least} to {most}", { least: length(least, units), most: length(most, units) })
        : undefined;
    return (
      <span className={isWrong ? "wrong" : ""} title={wanted}>
        {length(own.length, units)}
      </span>
    );
  };
  if (mode === "components") {
    return (
      <Table
        label={t("Components")}
        columns={[{ name: t("Designator"), key: (c) => c.name }]}
        items={info.components}
        id={(c) => c.object}
        sorting={orders.components}
        isChosen={(c) => space.selectedObjects.includes(c.object)}
        choose={(c) => attempt(goTo(space.place, [c.object]))}
        text={(c) => c.name}
      />
    );
  }
  const at = (event: { clientX: number; clientY: number }) => ({ x: event.clientX, y: event.clientY });
  const menuFor = (net: string): Item[] => [
    { label: menuLabel("Change Net &Color..."), act: () => attempt(changeNetColor(space, net)) },
    {
      label: menuLabel("&Display Override"),
      items: [
        { label: menuLabel("Selected &On"), act: () => attempt(overrideNets(space, [net], true)) },
        { label: menuLabel("Selected O&ff"), act: () => attempt(overrideNets(space, [net], false)) },
        "-",
        {
          label: menuLabel("&All Off"),
          act: () => attempt(overrideNets(space, info.nets.filter((n) => n.shown).map((n) => n.name), false)),
        },
      ],
    },
  ];
  type Net = (typeof info.nets)[number];
  const named = ({ name, color, shown }: Net) => (
    <span className="netcolor">
      <input
        type="checkbox"
        title={t("Show its copper in this color")}
        aria-label={t("Color of {name}", { name })}
        checked={shown}
        onClick={(event) => event.stopPropagation()}
        onChange={() => attempt(overrideNets(space, [name], !shown))}
      />
      <i className="swatch" style={{ background: hex(color ?? USUAL) }} />
      <span>{name}</span>
    </span>
  );
  const columns: Column<Net>[] = [
    { name: t("Name"), key: (net) => net.name, view: isRouted ? named : undefined },
    { name: t("Nodes"), key: (net) => net.nodes },
  ];
  if (isRouted) {
    const key = (net: { name: string }) => lengths?.get(net.name)?.length ?? -1;
    columns.push({ name: t("Routed Length"), key, view: (net) => routed(net.name) });
  }
  return (
    <Table
      label={t("Nets")}
      columns={columns}
      items={info.nets}
      id={(net) => net.name}
      sorting={orders.nets}
      isChosen={(net) => highlight?.name === net.name}
      choose={(net) => attempt(space.highlightNet(net.name, true))}
      text={(net) => net.name}
      onContextMenu={isRouted ? (net, event) => openAt(menuFor(net.name), at(event)) : undefined}
    />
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
  if (parts.length === 0) return <p className="empty">{t("The layer stack has no internal planes.")}</p>;
  const name = (layer: number) => space.info.layers.find((l) => l.id === layer)?.name;
  const show = async (part: PlanePart, at: number) => {
    setChosen(at);
    space.setLayer(part.layer);
    const [x, y] = [0, 1].map((i) => part.outline.map((p) => p[i]));
    space.show([Math.min(...x), Math.min(...y), Math.max(...x), Math.max(...y)]);
    if (part.net) await space.highlightNet(part.net);
  };
  return (
      <Table
        label={t("Split Planes")}
        columns={[
          { name: t("Split Planes"), key: ({ part }) => `${part.net ?? t("No Net")} (${name(part.layer)})` },
          { name: t("Nodes"), key: ({ part }) => part.objects.length },
        ]}
        items={parts.map((part, at) => ({ part, at }))}
        id={({ at }) => at}
        sorting={orders.planes}
        isChosen={({ at }) => at === chosen}
        choose={({ part, at }) => attempt(show(part, at))}
        onDoubleClick={({ part }) => attempt(choosePlaneNet(space, part.layer, inside(part)))}
      />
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
    const texts = await askForText(t("Differential Pair"), [
      { label: t("Positive Net"), text: old?.positive },
      { label: t("Negative Net"), text: old?.negative },
      { label: t("Name"), text: old?.name },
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
        <button onClick={() => attempt(edit())}>{t("Add...")}</button>
        <button disabled={!own} onClick={() => attempt(edit(own))}>
          {t("Edit...")}
        </button>
        <button disabled={!own} onClick={() => set(pairs.filter((p) => p !== own))}>
          {t("Delete")}
        </button>
        <button
          disabled={names().length === 0}
          title={t("Makes a pair of each two nets whose names end with _P and _N, for example")}
          onClick={() => set([...pairs, ...names()])}
        >
          {t("Create From Nets")}
        </button>
      </div>
      <Table
        label={t("Differential Pairs")}
        columns={[
          { name: t("Differential Pair"), key: (pair) => pair.name },
          { name: t("Nets"), key: (pair) => `${pair.positive}, ${pair.negative}` },
        ]}
        items={pairs}
        id={(pair) => pair.name}
        sorting={orders.pairs}
        isChosen={(pair) => pair === own}
        choose={(pair) => attempt(show(pair))}
        onDoubleClick={(pair) => attempt(edit(pair))}
      />
    </>
  );
}
