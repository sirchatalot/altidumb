// File, Personal Information: what files say about the people who made them. Altium has nothing like it.

import { useMemo, useState } from "react";
import type { Finding, Privacy } from "./api";
import { attempt, fileName } from "./app";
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

export function PrivacyDialog({ files }: { files: [string, Privacy | null][] }) {
  const [chosen, setChosen] = useState<number | null>(null);
  const [copied, setCopied] = useState(false);
  const rows = useMemo(() => rowsOf(files), [files]);
  const unread = files.filter(([, found]) => !found).map(([path]) => fileName(path));
  const leftover = files.filter(([, found]) => (found?.leftover ?? 0) > 0).map(([path]) => fileName(path));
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
      ]}
    >
      <p>
        What {files.length === 1 ? "this file says" : `these ${files.length} files say`} about people and their
        computers, as saved on the disk. Much of it is not shown anywhere else.
      </p>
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
      {rows.length === 0 && <p>Nothing was found.</p>}
      {leftover.length > 0 && (
        <p className="hint">
          {leftover.join(", ")} still {leftover.length === 1 ? "has" : "have"} data from earlier versions, in parts
          that are no longer in use.
        </p>
      )}
      {unread.length > 0 && <p className="wrong">These couldn't be read: {unread.join(", ")}</p>}
      <p className="hint">
        This finds names in known fields, paths, addresses, times, and what pictures and 3D models say. It can't know
        that a text on a sheet is about somebody.
      </p>
    </Dialog>
  );
}
