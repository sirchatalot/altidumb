import { useEffect, useRef, useState } from "react";
import { attempt, goTo, messages, type Message } from "../app";
import { sorted, type Key, type Sorting } from "../sorting";
import { SortHeader } from "./SortHeader";
import { t, told } from "../language";

const COLUMNS: Record<string, (message: Message) => Key> = {
  Class: (message) => message.kind,
  Document: (message) => message.document ?? "",
  Source: (message) => message.source,
  Message: (message) => message.text,
};

export function MessagesPanel() {
  const all = messages.use();
  // In the order they came, until a header is clicked.
  const [sorting, setSorting] = useState<Sorting>({ column: "", down: false });
  const key = COLUMNS[sorting.column];
  const list = key ? sorted(all, key, sorting.down) : all;
  const body = useRef<HTMLTableSectionElement>(null);
  const before = useRef(all);
  // Shows the first message that is new.
  useEffect(() => {
    const seen = new Set(before.current.map((m) => m.text));
    before.current = all;
    const first = list.findIndex((m) => !seen.has(m.text));
    if (first >= 0) body.current?.children[first]?.scrollIntoView({ block: "nearest" });
  }, [all]);
  return (
    <div className="panel messages">
      <table>
        <thead>
          <tr>
            {Object.keys(COLUMNS).map((column) => (
              <SortHeader key={column} column={column} label={t(column)} sorting={sorting} sort={setSorting} />
            ))}
            <th>
              <button onClick={() => (messages.value = [])}>{t("Clear All")}</button>
            </th>
          </tr>
        </thead>
        <tbody ref={body}>
          {list.map((message, index) => (
            <tr
              key={index}
              className={`${message.kind.toLowerCase().replace("fatal ", "")} ${message.old ? "old" : ""}`}
              title={message.old ? t("The document has changed since. Check it again.") : undefined}
              // Keeps a double click from selecting a word.
              onMouseDown={(event) => event.detail > 1 && event.preventDefault()}
              onDoubleClick={() => {
                const { place, objects, area } = message;
                if (place) attempt(goTo(place, objects, undefined, objects && area));
              }}
            >
              <td>[{t(message.kind)}]</td>
              <td>{message.document}</td>
              <td>{message.source}</td>
              <td colSpan={2}>{told(message.text)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
