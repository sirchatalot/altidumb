import { attempt, goTo, messages } from "../app";

export function MessagesPanel() {
  const list = messages.use();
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
        <tbody>
          {list.map((message, index) => (
            <tr
              key={index}
              className={message.kind.toLowerCase().replace("fatal ", "")}
              // Keeps a double click from selecting a word.
              onMouseDown={(event) => event.detail > 1 && event.preventDefault()}
              onDoubleClick={() => {
                const { place, objects } = message;
                if (place) attempt(goTo(place, objects));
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
