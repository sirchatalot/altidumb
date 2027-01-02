// The pages Defaults of Preferences: what new objects start with.

import { useEffect, useState } from "react";
import { api, type ItemKind, type Section } from "./api";
import { attempt } from "./app";
import { canBeDefault, withDefault, withoutDefaults, type Defaults } from "./defaults";
import { rowName, t } from "./language";
import { ValueEditor } from "./panels/PropertiesPanel";
import { NAMES } from "./tools/items";
import type { Units } from "./units";

interface Props {
  kinds: readonly ItemKind[];
  editor: "sch" | "pcb";
  defaults: Defaults;
  units: Units;
  change: (defaults: Defaults) => void;
}

export function DefaultsPage({ kinds, editor, defaults, units, change }: Props) {
  const list = [...kinds].sort((a, b) => NAMES[a].localeCompare(NAMES[b]));
  const [chosen, setChosen] = useState(list[0]);
  const [sections, setSections] = useState<Section[]>([]);
  const own = defaults[chosen];
  useEffect(() => {
    let isCurrent = true;
    const ask = async () => {
      const found = await api.defaultProperties(editor, chosen, own ?? []);
      if (isCurrent) setSections(found);
    };
    void attempt(ask(), t("Preferences"));
    return () => {
      isCurrent = false;
    };
  }, [editor, chosen, own]);
  const rows = sections.flatMap((section) =>
    section.rows
      .filter((row) => row.field && row.value.type !== "net" && canBeDefault(row.field.key))
      .map((row) => ({ row, name: rowName(section.title, row.name) })),
  );
  return (
    <>
      <div className="defaults">
        <ul className="choices" aria-label={t("Primitive List")}>
          {list.map((kind) => (
            <li key={kind} className={kind === chosen ? "chosen" : ""} onClick={() => setChosen(kind)}>
              {NAMES[kind]}
              {defaults[kind] && " *"}
            </li>
          ))}
        </ul>
        <dl className="values">
          {rows.map(({ row, name }) => (
            <div key={`${chosen} ${row.field!.key}`}>
              <dt title={name}>{name}</dt>
              <dd>
                <ValueEditor
                  row={row}
                  name={name}
                  space={null}
                  units={units}
                  set={(value) => change(withDefault(defaults, chosen, row.field!.key, value))}
                />
              </dd>
            </div>
          ))}
        </dl>
      </div>
      <p>
        <button type="button" disabled={!own} onClick={() => change(withoutDefaults(defaults, chosen))}>
          {t("Reset")}
        </button>
      </p>
    </>
  );
}
