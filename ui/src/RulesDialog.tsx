// The PCB Rules and Constraints Editor.

import { useEffect, useMemo, useRef, useState } from "react";
import { api, type DesignRule, type ObjectClass, type RuleField, type RuleKind, type Value } from "./api";
import { change, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { length, parseLength, type Units } from "./units";

const close = () => {
  dialog.value = null;
};

type Part = "net" | "class" | "layer";

/** The ways to say what a rule is about, in Altium's words. The last can be anything. */
const SCOPES: { label: string; parts: Part[]; read: RegExp; write: (...parts: string[]) => string }[] = [
  { label: "All", parts: [], read: /^(All)?$/i, write: () => "All" },
  { label: "Net", parts: ["net"], read: /^InNet\('([^']*)'\)$/i, write: (net) => `InNet('${net}')` },
  {
    label: "Net Class",
    parts: ["class"],
    read: /^InNetClass\('([^']*)'\)$/i,
    write: (name) => `InNetClass('${name}')`,
  },
  {
    label: "Layer",
    parts: ["layer"],
    read: /^OnLayer\('([^']*)'\)$/i,
    write: (layer) => `OnLayer('${layer}')`,
  },
  {
    label: "Net and Layer",
    parts: ["net", "layer"],
    read: /^InNet\('([^']*)'\) And OnLayer\('([^']*)'\)$/i,
    write: (net, layer) => `InNet('${net}') And OnLayer('${layer}')`,
  },
];
const CUSTOM = "Custom Query";

/** Moves the rules of a kind so that their priorities count up from 1. */
function numbered(rules: DesignRule[], kind: string, order: DesignRule[]): DesignRule[] {
  const place = new Map(order.map((rule, i) => [rule, i + 1]));
  return rules.map((rule) => {
    const priority = place.get(rule);
    return rule.kind === kind && priority && priority !== rule.priority ? { ...rule, priority } : rule;
  });
}

const byPriority = (a: DesignRule, b: DesignRule) => a.priority - b.priority;

export function RulesDialog(props: { space: Space; rules: DesignRule[]; kinds: RuleKind[] }) {
  const { space, kinds } = props;
  const [rules, setRules] = useState(props.rules);
  const [kind, setKind] = useState(kinds[0].name);
  /** Where the chosen rule is in the list. None shows all rules of the kind. */
  const [chosen, setChosen] = useState<number | null>(null);
  const [error, setError] = useState("");
  // What was wrong may be right now.
  useEffect(() => setError(""), [rules]);
  // Kinds this version doesn't know can be turned off and on.
  const all = useMemo(() => {
    const known = new Set(kinds.map((k) => k.name));
    const names = [...new Set(props.rules.map((r) => r.kind))].filter((name) => !known.has(name));
    const other = names.map((name): RuleKind => ({ name, group: "Other", label: name, isPair: true, isChecked: false, fields: [] }));
    return [...kinds, ...other];
  }, [kinds, props.rules]);
  const groups = [...new Set(all.map((k) => k.group))];
  const about = all.find((k) => k.name === kind)!;
  const own = rules.filter((r) => r.kind === kind).sort(byPriority);
  const rule = chosen === null ? null : rules[chosen];

  const set = (index: number, change: Partial<DesignRule>) =>
    setRules(rules.map((r, i) => (i === index ? { ...r, ...change } : r)));
  const add = () => {
    const taken = new Set(rules.map((r) => r.name.toLowerCase()));
    let name = kind;
    for (let n = 1; taken.has(name.toLowerCase()); n++) name = `${kind}_${n}`;
    const added: DesignRule = {
      position: null,
      kind,
      name,
      comment: "",
      uniqueId: "",
      enabled: true,
      priority: 1,
      scopes: ["All", "All"],
      fields: about.fields
        .filter((f) => !f.isSpecial)
        .map((f): [string, Value] => [f.key, f.value]),
    };
    // A new rule comes first, as in Altium.
    setRules([...numbered(rules, kind, [added, ...own]), added]);
    setChosen(rules.length);
  };
  const remove = (gone: DesignRule) => {
    const left = rules.filter((r) => r !== gone);
    setRules(numbered(left, kind, own.filter((r) => r !== gone)));
    setChosen(null);
  };
  const raise = (index: number, by: number) => {
    const order = [...own];
    [order[index], order[index + by]] = [order[index + by], order[index]];
    setRules(numbered(rules, kind, order));
  };
  const accept = async () => {
    try {
      if (rules !== props.rules) await change(space, () => ({ type: "rules", rules }), false);
      close();
    } catch (error) {
      setError(typeof error === "string" ? error : String(error));
    }
  };

  return (
    <Dialog title="PCB Rules and Constraints Editor" wide accept={() => void accept()}>
      <div className="rules">
        <ul className="rule-tree">
          {groups.map((group) => (
            <li key={group}>
              <strong>{group}</strong>
              <ul>
                {all
                  .filter((k) => k.group === group)
                  .map((k) => (
                    <li key={k.name}>
                      <button
                        type="button"
                        className={k.name === kind && !rule ? "chosen" : ""}
                        onClick={() => {
                          setKind(k.name);
                          setChosen(null);
                        }}
                      >
                        {k.label}
                      </button>
                      <ul>
                        {rules
                          .map((r, index) => ({ r, index }))
                          .filter(({ r }) => r.kind === k.name)
                          .sort((a, b) => byPriority(a.r, b.r))
                          .map(({ r, index }) => (
                            <li key={index}>
                              <button
                                type="button"
                                className={`${index === chosen ? "chosen" : ""} ${r.enabled ? "" : "off"}`}
                                onClick={() => {
                                  setKind(k.name);
                                  setChosen(index);
                                }}
                              >
                                {r.name}
                              </button>
                            </li>
                          ))}
                      </ul>
                    </li>
                  ))}
              </ul>
            </li>
          ))}
        </ul>
        {rule && chosen !== null ? (
          <Rule
            key={chosen}
            space={space}
            rule={rule}
            about={about}
            set={(change) => set(chosen, change)}
            remove={() => remove(rule)}
          />
        ) : (
          <div className="rule-page">
            <h3>{about.label}</h3>
            <div className="table">
              <table>
                <thead>
                  <tr>
                    <th>Priority</th>
                    <th>Enabled</th>
                    <th>Name</th>
                    <th>Scope</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {own.map((r, i) => {
                    const index = rules.indexOf(r);
                    return (
                      <tr key={index} onDoubleClick={() => setChosen(index)}>
                        <td>{r.priority}</td>
                        <td>
                          <input
                            type="checkbox"
                            aria-label={`Enable ${r.name}`}
                            checked={r.enabled}
                            onChange={(event) => set(index, { enabled: event.target.checked })}
                          />
                        </td>
                        <td>{r.name}</td>
                        <td>{about.isPair ? r.scopes.join(" - ") : r.scopes[0]}</td>
                        <td className="order">
                          <button type="button" disabled={i === 0} onClick={() => raise(i, -1)}>
                            Increase
                          </button>
                          <button type="button" disabled={i === own.length - 1} onClick={() => raise(i, 1)}>
                            Decrease
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {own.length === 0 && <p className="hint">There are no rules of this kind.</p>}
            {about.group !== "Other" && (
              <button type="button" onClick={add}>
                New Rule
              </button>
            )}
          </div>
        )}
      </div>
      {error && <p className="wrong">{error}</p>}
    </Dialog>
  );
}

function Rule(props: {
  space: Space;
  rule: DesignRule;
  about: RuleKind;
  set: (change: Partial<DesignRule>) => void;
  remove: () => void;
}) {
  const { space, rule, about, set } = props;
  const units = space.units.use();
  const scope = (index: 0 | 1, text: string) => {
    const scopes: [string, string] = [...rule.scopes];
    scopes[index] = text;
    set({ scopes });
  };
  const field = (key: string, value: Value) =>
    set({ fields: rule.fields.map(([k, old]): [string, Value] => [k, k === key ? value : old]) });
  return (
    <div className="rule-page">
      <label>
        Name
        <input value={rule.name} onChange={(event) => set({ name: event.target.value })} />
      </label>
      <label>
        Comment
        <input value={rule.comment} onChange={(event) => set({ comment: event.target.value })} />
      </label>
      <label>
        Enabled
        <input
          type="checkbox"
          checked={rule.enabled}
          onChange={(event) => set({ enabled: event.target.checked })}
        />
      </label>
      <h3>{about.isPair ? "Where The First Object Matches" : "Where The Object Matches"}</h3>
      <Scope space={space} text={rule.scopes[0]} set={(text) => scope(0, text)} />
      {about.isPair && (
        <>
          <h3>Where The Second Object Matches</h3>
          <Scope space={space} text={rule.scopes[1]} set={(text) => scope(1, text)} />
        </>
      )}
      <h3>Constraints</h3>
      {rule.fields.map(([key, value]) => {
        const known = about.fields.find((f) => f.key === key);
        return known && <Constraint key={key} about={known} value={value} units={units} set={(v) => field(key, v)} />;
      })}
      {rule.fields.length === 0 && <p className="hint">Nothing can be changed here yet.</p>}
      <button type="button" onClick={props.remove}>
        Delete Rule
      </button>
    </div>
  );
}

function Constraint(props: { about: RuleField; value: Value; units: Units; set: (value: Value) => void }) {
  const { about, value, units, set } = props;
  const shown = value.type === "length" ? length(value.value, units) : value.type === "text" ? value.value : "";
  const [text, setText] = useState(shown);
  const input = useRef<HTMLInputElement>(null);
  // Not while the user is typing in it.
  useEffect(() => {
    if (document.activeElement !== input.current) setText(shown);
  }, [shown]);
  if (value.type === "flag") {
    return (
      <label>
        {about.label}
        <input
          type="checkbox"
          checked={value.value}
          onChange={(event) => set({ type: "flag", value: event.target.checked })}
        />
      </label>
    );
  }
  if (about.choices.length > 0) {
    const known = about.choices.some(([name]) => name === shown);
    return (
      <label>
        {about.label}
        <select value={shown} onChange={(event) => set({ type: "text", value: event.target.value })}>
          {!known && <option value={shown}>{shown}</option>}
          {about.choices.map(([name, label]) => (
            <option key={name} value={name}>
              {label}
            </option>
          ))}
        </select>
      </label>
    );
  }
  // Taken over at once, because Enter closes the dialog without leaving the field.
  const type = (text: string) => {
    setText(text);
    if (value.type === "text") return set({ type: "text", value: text });
    const mils = parseLength(text, units);
    // The browser shows this at the field, and doesn't let the dialog close.
    input.current?.setCustomValidity(mils === null ? "This has to be a length, such as 10mil" : "");
    if (mils !== null) set({ type: "length", value: Math.round(mils * 1e4) / 1e4 });
  };
  return (
    <label>
      {about.label}
      <input
        ref={input}
        value={text}
        onChange={(event) => type(event.target.value)}
        // What makes no sense stays, so that the user sees why the dialog doesn't close.
        onBlur={() => input.current?.validity.valid && setText(shown)}
      />
    </label>
  );
}

/** What a rule is about: something simple to choose, or any query. */
function Scope({ space, text, set }: { space: Space; text: string; set: (text: string) => void }) {
  const found = SCOPES.find((s) => s.read.test(text.trim()));
  const [custom, setCustom] = useState(!found);
  const [matches, setMatches] = useState("");
  const [classes, setClasses] = useState<string[]>([]);
  const simple = custom ? undefined : found;
  const parts = simple ? (simple.read.exec(text.trim())?.slice(1) ?? []) : [];
  const nets = space.info.nets.map((n) => n.name).sort((a, b) => a.localeCompare(b));
  const layers = space.info.layers.filter((l) => l.group === "signal").map((l) => l.name);
  const choices: Record<Part, string[]> = { net: nets, class: classes, layer: layers };
  useEffect(() => {
    const ofNets = (all: ObjectClass[]) => all.filter((c) => c.kind === 0).map((c) => c.name);
    void api.classes(space.place.path).then((all) => setClasses(ofNets(all).sort((a, b) => a.localeCompare(b))));
  }, [space]);
  useEffect(() => {
    let current = true;
    // Not at every key.
    const timer = setTimeout(() => {
      void api.matching(space.place, text).then(
        (count) => current && setMatches(`Matches ${count} ${count === 1 ? "object" : "objects"}`),
        (problem) => current && setMatches(`Altidumb doesn't know this yet, so the rule applies to nothing: ${problem}`),
      );
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [space, text]);
  const choose = (label: string) => {
    const next = SCOPES.find((s) => s.label === label);
    setCustom(!next);
    if (next) set(next.write(...next.parts.map((part) => choices[part][0] ?? "")));
  };
  return (
    <div className="scope">
      <select aria-label="Scope" value={simple?.label ?? CUSTOM} onChange={(event) => choose(event.target.value)}>
        {[...SCOPES.map((s) => s.label), CUSTOM].map((label) => (
          <option key={label}>{label}</option>
        ))}
      </select>
      {simple?.parts.map((part, i) => {
        const put = (value: string) => set(simple.write(...parts.map((old, at) => (at === i ? value : old))));
        return (
          <select key={part} aria-label={part} value={parts[i]} onChange={(event) => put(event.target.value)}>
            {!choices[part].includes(parts[i]) && <option>{parts[i]}</option>}
            {choices[part].map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        );
      })}
      {!simple && (
        <textarea aria-label="Query" rows={2} value={text} onChange={(event) => set(event.target.value)} />
      )}
      <p className="hint">{matches}</p>
    </div>
  );
}
