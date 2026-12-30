// Design, Classes: the Object Class Explorer.

import { useMemo, useState } from "react";
import { api, type ObjectClass } from "./api";
import { attempt, change, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { t } from "./language";

/** The kinds of class that can be changed, by their numbers in files. */
const KINDS: [number, string][] = [
  [0, t("Net Classes")],
  [1, t("Component Classes")],
  [3, t("Pad Classes")],
  [6, t("Differential Pair Classes")],
  [7, t("Polygon Classes")],
];

const natural = new Intl.Collator(undefined, { numeric: true });

/** Everything that can be in a class of each kind. */
export type Candidates = Record<number, string[]>;

export async function candidates(space: Space): Promise<Candidates> {
  const [components, pads, pairs, polygons] = await Promise.all([
    api.named(space.place, ["Component"]),
    api.named(space.place, ["Pad"]),
    api.pairs(space.place),
    api.polygons(space.place),
  ]);
  const sorted = (names: string[]) => [...new Set(names)].sort(natural.compare);
  return {
    0: sorted(space.info.nets.map((n) => n.name)),
    1: sorted(components.map((c) => c[1])),
    3: sorted(pads.map((p) => p[1])),
    6: sorted(pairs.map((p) => p.name)),
    7: sorted(polygons.map((p) => p.name)),
  };
}

/** A list to choose several names from. */
function Names(props: { title: string; names: string[]; chosen: string[]; choose: (names: string[]) => void }) {
  const [filter, setFilter] = useState("");
  const shown = props.names.filter((n) => n.toLowerCase().includes(filter.toLowerCase()));
  return (
    <section>
      <h3>
        {props.title} ({props.names.length})
      </h3>
      <input placeholder={t("Filter")} value={filter} onChange={(event) => setFilter(event.target.value)} />
      <select
        multiple
        size={14}
        aria-label={props.title}
        value={props.chosen}
        onChange={(event) => props.choose([...event.target.selectedOptions].map((o) => o.value))}
      >
        {shown.map((name) => (
          <option key={name}>{name}</option>
        ))}
      </select>
    </section>
  );
}

interface Props {
  space: Space;
  classes: ObjectClass[];
  all: Candidates;
}

export function ClassesDialog({ space, classes, all }: Props) {
  const [now, setNow] = useState(classes);
  const first = classes.findIndex((c) => c.kind === 1 && !c.isSystem);
  const [at, setAt] = useState(first >= 0 ? first : 0);
  const [leaving, setLeaving] = useState<string[]>([]);
  const [coming, setComing] = useState<string[]>([]);
  const own = now[at] as ObjectClass | undefined;

  const members = useMemo(() => [...(own?.members ?? [])].sort(natural.compare), [own]);
  const others = useMemo(() => {
    const inside = new Set(own?.members);
    return (own ? (all[own.kind] ?? []) : []).filter((name) => !inside.has(name));
  }, [own, all]);

  const set = (changed: Partial<ObjectClass>) => {
    setNow(now.map((c, i) => (i === at ? { ...c, ...changed } : c)));
    setLeaving([]);
    setComing([]);
  };
  const choose = (index: number) => {
    setAt(index);
    setLeaving([]);
    setComing([]);
  };
  const add = (kind: number) => {
    const taken = new Set(now.filter((c) => c.kind === kind).map((c) => c.name.toLowerCase()));
    let n = 1;
    while (taken.has(`new class ${n}`)) n++;
    const made = { position: null, kind, name: `New Class ${n}`, members: [], isSystem: false };
    setNow([...now, made]);
    choose(now.length);
  };
  const remove = () => {
    setNow(now.filter((_, i) => i !== at));
    choose(0);
  };
  const accept = () => {
    dialog.value = null;
    if (JSON.stringify(now) === JSON.stringify(classes)) return;
    attempt(change(space, () => ({ type: "classes", classes: now }), false), t("Object Classes"));
  };
  const listed = (kind: number) =>
    now.map((c, index) => ({ c, index })).filter(({ c }) => c.kind === kind);

  return (
    <Dialog title={t("Object Class Explorer")} wide accept={accept}>
      <div className="classes">
        <ul className="choices">
          {KINDS.map(([kind, title]) => (
            <li key={kind} className="group">
              <div>
                {title}
                <button type="button" title={t("Add to {title}", { title })} onClick={() => add(kind)}>
                  {t("Add")}
                </button>
              </div>
              <ul>
                {listed(kind).map(({ c, index }) => (
                  <li
                    key={index}
                    className={index === at ? "chosen" : ""}
                    onClick={() => choose(index)}
                  >
                    {c.isSystem ? `<${c.name}>` : c.name}
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ul>
        {own && !own.isSystem && (
          <div>
            <label>
              {t("Name")}
              <input value={own.name} onChange={(event) => set({ name: event.target.value })} />
            </label>
            <div className="members">
              <Names title={t("Non-Members")} names={others} chosen={coming} choose={setComing} />
              <div>
                <button
                  type="button"
                  aria-label={t("Add to class")}
                  disabled={coming.length === 0}
                  onClick={() => set({ members: [...own.members, ...coming] })}
                >
                  &gt;
                </button>
                <button
                  type="button"
                  aria-label={t("Remove from class")}
                  disabled={leaving.length === 0}
                  onClick={() => set({ members: own.members.filter((m) => !leaving.includes(m)) })}
                >
                  &lt;
                </button>
              </div>
              <Names title={t("Members")} names={members} chosen={leaving} choose={setLeaving} />
            </div>
            <button type="button" onClick={remove}>
              {t("Delete Class")}
            </button>
          </div>
        )}
        {own?.isSystem && <p className="hint">{t("Altium keeps this class itself, so it can't be changed.")}</p>}
      </div>
    </Dialog>
  );
}
