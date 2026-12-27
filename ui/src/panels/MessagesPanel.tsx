import { attempt, goTo, messages } from "../app";

export function MessagesPanel() {
  const list = messages.use();
  return (
    <div className="panel messages">
      <table>
        <thead>
          <tr>
            <th>Class</th>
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
              className={message.kind.toLowerCase()}
              onDoubleClick={() => {
                const { place, object } = message;
                if (place) attempt(goTo(place, object === undefined ? [] : [object]));
              }}
            >
              <td>[{message.kind}]</td>
              <td>{message.source}</td>
              <td colSpan={2}>{message.text}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
