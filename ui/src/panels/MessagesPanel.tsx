import { useEffect, useRef } from "react";
import { attempt, goTo, messages } from "../app";

export function MessagesPanel() {
  const list = messages.use();
  const body = useRef<HTMLTableSectionElement>(null);
  const before = useRef(list);
  // Shows the first message that is new.
  useEffect(() => {
    const seen = new Set(before.current.map((m) => m.text));
    before.current = list;
    const first = list.findIndex((m) => !seen.has(m.text));
    if (first >= 0) body.current?.children[first]?.scrollIntoView({ block: "nearest" });
  }, [list]);
  return (
    <div className="panel messages">
      <table>
        <thead>
          <tr>
            <th>Class</th>
            <th>Document</th>
            <th>Source</th>
            <th>Message</th>
            <th>
              <button onClick={() => (messages.value = [])}>Clear All</button>
            </th>
          </tr>
        </thead>
        <tbody ref={body}>
          {list.map((message, index) => (
            <tr
              key={index}
              className={`${message.kind.toLowerCase().replace("fatal ", "")} ${message.old ? "old" : ""}`}
              title={message.old ? "The document has changed since. Check it again." : undefined}
              // Keeps a double click from selecting a word.
              onMouseDown={(event) => event.detail > 1 && event.preventDefault()}
              onDoubleClick={() => {
                const { place, objects, area } = message;
                if (place) attempt(goTo(place, objects, undefined, objects && area));
              }}
            >
              <td>[{message.kind}]</td>
              <td>{message.document}</td>
              <td>{message.source}</td>
              <td colSpan={2}>{message.text}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
