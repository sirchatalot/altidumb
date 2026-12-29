// File, Personal Information: what files say about the people who made them. Altium has nothing like it.

import { open } from "@tauri-apps/plugin-dialog";
import { useMemo, useState } from "react";
import { api, type Finding, type Privacy } from "./api";
import { attempt, dialog, fileName, reason } from "./app";
import { Dialog } from "./dialogs";
import { Table, type Column } from "./panels/Table";
import { Signal } from "./signal";
import type { Sorting } from "./sorting";

const KINDS: Record<Finding["kind"], string> = {
  name: "Name",
  email: "E-mail address",
  folder: "Folder",
  server: "Server",
  workspace: "Workspace ID",
  position: "Position",
  time: "Time",
  program: "Program",
};

const order = new Signal<Sorting>({ column: "", down: false });

interface Row extends Finding {
  /** The files that say it. */
  files: string[];
  at: number;
}

/** The same in several files is one row. */
function rowsOf(files: [string, Privacy | null][]): Row[] {
  const rows = new Map<string, Row>();
  for (const [path, found] of files) {
    for (const finding of found?.findings ?? []) {
      const key = `${finding.kind} ${finding.value.toLowerCase()}`;
      const own = rows.get(key);
      if (!own) {
        rows.set(key, { ...finding, files: [fileName(path)], at: rows.size });
        continue;
      }
      own.files.push(fileName(path));
      own.count += finding.count;
      own.leftover &&= finding.leftover;
      own.places = [...new Set([...own.places, ...finding.places])];
    }
  }
  return [...rows.values()];
}

/** As lines with tabs between, for a spreadsheet or a text. */
const asText = (rows: readonly Row[]) =>
  [["Kind", "What it says", "Files", "Where", "Times"], ...rows.map(cells)].map((r) => r.join("\t")).join("\n");

const where = (row: Row) => (row.leftover ? "No longer in use: " : "") + row.places.join("; ");
const cells = (row: Row) => [KINDS[row.kind], row.value, row.files.join(", "), where(row), String(row.count)];

const filesColumn: Column<Row> = {
  name: "Files",
  key: (row) => row.files.length,
  view: ({ files }) => <span title={files.join("\n")}>{files.length === 1 ? files[0] : files.length}</span>,
};

/** What programs write about themselves is about nobody, so it stays unless the user wants it gone. */
const USUAL = Object.keys(KINDS).filter((kind) => kind !== "program") as Finding["kind"][];

interface Props {
  files: [string, Privacy | null][];
  /** The folder that these were just written to, without what was in the originals. */
  cleaned?: string;
}

export function PrivacyDialog({ files, cleaned }: Props) {
  const [kinds, setKinds] = useState(USUAL);
  const [wrong, setWrong] = useState<string | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [copied, setCopied] = useState(false);
  const rows = useMemo(() => rowsOf(files), [files]);
  const unread = files.filter(([, found]) => !found).map(([path]) => fileName(path));
  const leftover = files.filter(([, found]) => (found?.leftover ?? 0) > 0).map(([path]) => fileName(path));
  const clean = async () => {
    const folder = await open({ directory: true, title: "An empty folder for the copies" });
    if (typeof folder !== "string") return;
    const copies = await api.cleanCopies(files.map(([path]) => path), folder, kinds);
    dialog.value = <PrivacyDialog key="cleaned" files={copies} cleaned={folder} />;
  };
  const there = (Object.keys(KINDS) as Finding["kind"][]).filter((kind) => rows.some((row) => row.kind === kind));
  const copy = async () => {
    await navigator.clipboard.writeText(asText(rows));
    setCopied(true);
  };
  return (
    <Dialog
      title="Personal Information"
      wide
      buttons={[
        "OK",
        <button key="copy" type="button" disabled={rows.length === 0} onClick={() => attempt(copy())}>
          {copied ? "Copied" : "Copy All"}
        </button>,
        cleaned || rows.length === 0 ? null : (
          <button key="clean" type="button" disabled={kinds.length === 0} onClick={() => void clean().catch((error) => setWrong(reason(error)))}>
            Save Cleaned Copies...
          </button>
        ),
      ]}
    >
      {cleaned ? (
        <p>
          {files.length === 1 ? "The copy is" : "The copies are"} in {cleaned}.{" "}
          {rows.length === 0 ? "Nothing that we know of is left." : "This is what is left:"}
        </p>
      ) : (
        <p>
          What {files.length === 1 ? "this file says" : `these ${files.length} files say`} about people and their
          computers, as saved on the disk. Much of it is not shown anywhere else.
        </p>
      )}
      <div className="list privacy">
        <Table
          label="Personal Information"
          columns={[
            // Names come first, as they matter most.
            { name: "Kind", key: (row) => Object.keys(KINDS).indexOf(row.kind), view: (row) => KINDS[row.kind] },
            { name: "What It Says", key: (row) => row.value, view: (row) => <span title={row.value}>{row.value}</span> },
            ...(files.length > 1 ? [filesColumn] : []),
            { name: "Where", key: where, view: (row) => <span title={where(row)}>{where(row)}</span> },
            { name: "Times", key: (row) => row.count },
          ]}
          items={rows}
          id={(row) => row.at}
          sorting={order}
          isChosen={(row) => row.at === chosen}
          choose={(row) => setChosen(row.at)}
          text={(row) => cells(row).join(" ")}
        />
      </div>
      {rows.length === 0 && !cleaned && <p>Nothing was found.</p>}
      {!cleaned && rows.length > 0 && (
        <fieldset className="kinds">
          <legend>To take out in copies</legend>
          {there.map((kind) => (
            <label key={kind} className="option">
              <input
                type="checkbox"
                checked={kinds.includes(kind)}
                onChange={(event) =>
                  setKinds(event.target.checked ? [...kinds, kind] : kinds.filter((other) => other !== kind))
                }
              />
              {KINDS[kind]}
            </label>
          ))}
        </fieldset>
      )}
      {leftover.length > 0 && (
        <p className="hint">
          {leftover.join(", ")} still {leftover.length === 1 ? "has" : "have"} data from earlier versions, in parts
          that are no longer in use.
        </p>
      )}
      {wrong && <p className="wrong">{wrong}</p>}
      {unread.length > 0 && <p className="wrong">These couldn't be read: {unread.join(", ")}</p>}
      <p className="hint">
        This finds names in known fields, paths, addresses, times, and what pictures and 3D models say. It can't know
        that a text on a sheet is about somebody.
        {cleaned
          ? " Names of files stay, and so do older versions in a History folder, which aren't among the copies."
          : " Copies lose data from earlier versions, too. Folders become x, so links to files elsewhere stop working."}
      </p>
    </Dialog>
  );
}
