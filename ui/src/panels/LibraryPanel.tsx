import { useState } from "react";
import { active, documents, type OpenDocument } from "../app";

/** The components of an open library: SCH Library and PCB Library in Altium. */
export function LibraryPanel() {
  const space = active.use();
  const library = documents.use().find((d) => d.path === space?.place.path);
  const isLibrary = library && library.info.kind !== "schematic" && library.info.kind !== "board";
  if (!isLibrary) return <p className="panel empty">Open a library to see its components</p>;
  return <Library key={library.path} library={library} />;
}

function Library({ library }: { library: OpenDocument }) {
  const [text, setText] = useState("");
  const page = library.page.use();
  const wanted = text.toLowerCase();
  const pages = library.info.pages.map((p, index) => ({ ...p, index }));
  const found = pages.filter((p) => `${p.name} ${p.description}`.toLowerCase().includes(wanted));
  const groups: [string, typeof found][] = [
    ["Symbols", found.filter((p) => !p.board)],
    ["Footprints", found.filter((p) => p.board)],
  ];
  return (
    <div className="panel list">
      <input
        placeholder="Filter"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      {groups.map(
        ([title, items]) =>
          items.length > 0 && (
            <section key={title}>
              <header>
                <span>{title}</span>
                <span>{items.length}</span>
              </header>
              <ul>
                {items.map((item) => (
                  <li
                    key={item.index}
                    className={item.index === page ? "chosen" : ""}
                    onClick={() => (library.page.value = item.index)}
                  >
                    <span>{item.name}</span>
                    <small>{item.description}</small>
                  </li>
                ))}
              </ul>
            </section>
          ),
      )}
    </div>
  );
}
