import { useEffect } from "react";
import { active, documents, nameLibraryPanel, type OpenDocument } from "../app";
import { isEnabled, run } from "../commands";
import { openAt } from "../menu";
import { component } from "../menus";
import { Signal } from "../signal";
import type { Sorting } from "../sorting";
import { Table } from "./Table";
import { t } from "../language";

/** The components of an open library: SCH Library and PCB Library in Altium. */
export function LibraryPanel() {
  const space = active.use();
  const library = documents.use().find((d) => d.path === space?.place.path);
  const editor = space?.editor;
  useEffect(() => nameLibraryPanel(active.value), [editor]);
  const isLibrary = library && library.info.kind !== "schematic" && library.info.kind !== "board";
  if (!isLibrary) return <p className="panel empty">{t("Open a library to see its components")}</p>;
  return <Library key={library.path} library={library} />;
}

/** Stays while other libraries are looked at. Altium begins with the names, too. */
const order = new Signal<Sorting>({ column: "", down: false });

function Library({ library }: { library: OpenDocument }) {
  const page = library.page.use();
  const pages = library.info.pages.map((p, index) => ({ ...p, index }));
  const groups: [string, string, typeof pages][] = [
    [t("Symbols"), t("Design Item ID"), pages.filter((p) => !p.board)],
    [t("Footprints"), t("Name"), pages.filter((p) => p.board)],
  ];
  const choose = (index: number) => (library.page.value = index);
  return (
    <div className="panel list library">
      {groups.map(
        ([title, name, items]) =>
          items.length > 0 && (
            <section key={title}>
              <header>
                <span>{title}</span>
                <span>{items.length}</span>
              </header>
              <Table
                label={title}
                columns={[
                  { name, key: (p) => p.name },
                  { name: t("Description"), key: (p) => p.description },
                ]}
                items={items}
                id={(p) => p.index}
                sorting={order}
                isChosen={(p) => p.index === page}
                choose={(p) => choose(p.index)}
                text={(p) => `${p.name} ${p.description}`}
                onContextMenu={(p, event) => {
                  event.preventDefault();
                  choose(p.index);
                  openAt(component, { x: event.clientX, y: event.clientY });
                }}
              />
            </section>
          ),
      )}
      {isEnabled("tools.newComponent") && (
        <p className="buttons">
          <button onClick={() => run("tools.newComponent")}>{t("Add")}</button>
          <button onClick={() => run("tools.removeComponent")}>{t("Delete")}</button>
          <button onClick={() => run("tools.rename")}>{t("Edit")}</button>
        </p>
      )}
    </div>
  );
}
