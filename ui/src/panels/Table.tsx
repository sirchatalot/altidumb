import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { Signal } from "../signal";
import { findTyped, sorted, type Key, type Sorting } from "../sorting";
import { SortHeader } from "./SortHeader";
import { t } from "../language";

export interface Column<T> {
  name: string;
  /** What it is sorted by, and what it shows if there is no `view`. */
  key: (item: T) => Key;
  view?: (item: T) => ReactNode;
}

interface Props<T> {
  label: string;
  /** The first one has the names that typing finds. */
  columns: Column<T>[];
  items: readonly T[];
  id: (item: T) => Key;
  sorting: Signal<Sorting>;
  isChosen: (item: T) => boolean;
  choose: (item: T) => void;
  /** What a filter looks in. Without it there is no filter. */
  text?: (item: T) => string;
  onDoubleClick?: (item: T) => void;
  onContextMenu?: (item: T, event: MouseEvent) => void;
}

/** How long to wait, in milliseconds, before typing begins a new name. */
const PAUSE = 1000;

/**
 * A list to find something in, as Altium's panels have. A click on a header sorts it. Typing goes to what
 * begins with that, arrows go to the next one, and the first that the filter finds is chosen at once.
 */
export function Table<T>(props: Props<T>) {
  const { label, columns, items, id, isChosen, choose, text, onDoubleClick, onContextMenu } = props;
  const [filter, setFilter] = useState("");
  const { down, ...now } = props.sorting.use();
  const by = columns.find((column) => column.name === now.column) ?? columns[0];
  const sorting = { column: by.name, down };
  const filtered = (wanted: string) => {
    const has = (item: T) => !text || text(item).toLowerCase().includes(wanted.toLowerCase());
    return sorted(items.filter(has), by.key, down);
  };
  const rows = filtered(filter);
  const at = rows.findIndex(isChosen);
  const chosen = at < 0 ? null : id(rows[at]);
  const list = useRef<HTMLDivElement>(null);
  const typed = useRef({ text: "", at: 0 });
  useEffect(() => {
    list.current?.querySelector("tr.chosen")?.scrollIntoView({ block: "nearest" });
  }, [chosen, by.name, down]);

  const press = (event: KeyboardEvent) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const last = rows.length - 1;
    const places: Partial<Record<string, number>> = {
      ArrowDown: Math.min(at + 1, last),
      ArrowUp: Math.max(at - 1, 0),
      Home: 0,
      End: last,
    };
    let next = places[event.key];
    if (event.key.length === 1) {
      const isNew = event.timeStamp - typed.current.at > PAUSE;
      typed.current = { text: (isNew ? "" : typed.current.text) + event.key, at: event.timeStamp };
      next = findTyped(rows.map((row) => String(columns[0].key(row))), typed.current.text);
    }
    if (next === undefined) return;
    // These keys would start commands otherwise.
    event.preventDefault();
    event.stopPropagation();
    if (rows[next] && next !== at) choose(rows[next]);
  };
  return (
    <>
      {text && (
        <input
          placeholder={t("Filter")}
          value={filter}
          onChange={(event) => {
            const wanted = event.target.value;
            setFilter(wanted);
            const found = filtered(wanted);
            if (wanted && found[0] && !found.some(isChosen)) choose(found[0]);
          }}
        />
      )}
      <div className="rows" ref={list} tabIndex={0} aria-label={label} onKeyDown={press}>
        <table>
          <thead>
            <tr>
              {columns.map(({ name }) => (
                <SortHeader
                  key={name}
                  column={name}
                  sorting={sorting}
                  sort={(next) => (props.sorting.value = next)}
                />
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((item) => (
              <tr
                key={id(item)}
                className={isChosen(item) ? "chosen" : ""}
                onClick={() => choose(item)}
                onDoubleClick={() => onDoubleClick?.(item)}
                onContextMenu={onContextMenu && ((event) => onContextMenu(item, event))}
              >
                {columns.map(({ name, key, view }) => (
                  <td key={name} title={view ? undefined : String(key(item))}>
                    {view ? view(item) : key(item)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
