// The files of the project with what Git says about them, and their revisions.

import { useEffect, useState } from "react";
import { api, type Revision } from "../api";
import { attempt, documents, fileName, project } from "../app";
import { language, t } from "../language";
import { openAt } from "../menu";
import { settings } from "../settings";
import { Signal } from "../signal";
import type { Sorting } from "../sorting";
import { inStorage, openRevision, refreshVersions, STATES, versions, versionsRead } from "../versions";
import { Table, type Column } from "./Table";

const filesBy = new Signal<Sorting>({ column: t("File"), down: false });
const revisionsBy = new Signal<Sorting>({ column: t("Date Modified"), down: true });

/** What this program can open. */
const CAN_OPEN = /\.(SchDoc|PcbDoc|SchLib|PcbLib|PCBDwf)$/i;

export function StoragePanel() {
  const open = project.use();
  const status = versions.use();
  const loose = documents.use().filter((d) => /[\\/]/.test(d.path));
  const wanted = inStorage.use();
  const isOn = settings.use().vcsStatus;
  const own = open ? [open.path, ...open.documents.map((d) => d.path)] : [];
  const paths = [...new Set([...own, ...loose.map((d) => d.path)])];
  if (!isOn) return <p className="panel empty">{t("Show VCS status is off in Preferences, System - Projects Panel.")}</p>;
  if (paths.length === 0 || !status) {
    return (
      <p className="panel empty">{t("The open files are in no Git repository, or Git isn't installed on this computer.")}</p>
    );
  }
  const chosen = wanted && paths.includes(wanted) ? wanted : paths[0];
  // The project's own row stands for all of its files.
  const isWhole = chosen === open?.path;
  const stateOf = (path: string) => {
    const state = status.files[path];
    return state ? STATES[state].name : t("Not in version control");
  };
  const columns: Column<string>[] = [
    { name: t("File"), key: fileName },
    { name: t("Status"), key: stateOf },
  ];
  return (
    <div className="panel storage">
      <section className="objects">
        <Table
          label={t("Files")}
          columns={columns}
          items={paths}
          id={(path) => path}
          sorting={filesBy}
          isChosen={(path) => path === chosen}
          choose={(path) => (inStorage.value = path)}
        />
      </section>
      <Revisions path={chosen} isWhole={isWhole} />
    </div>
  );
}

const when = (date: string) => new Date(date).toLocaleString(language());

const COLUMNS: Column<Revision>[] = [
  // By when it was, so that what it is sorted by at first has the latest on top.
  { name: t("Date Modified"), key: (r) => Date.parse(r.date), view: (r) => when(r.date) },
  { name: t("Revision"), key: (r) => r.short },
  { name: t("Author"), key: (r) => r.author },
  { name: t("Comment"), key: (r) => r.comment.split("\n")[0] },
];

function Revisions({ path, isWhole }: { path: string; isWhole: boolean }) {
  const read = versionsRead.use();
  const [found, setFound] = useState<{ path: string; list: Revision[] } | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  useEffect(() => {
    let isCurrent = true;
    const ask = async () => {
      const list = await api.revisions(path, isWhole);
      if (isCurrent) setFound({ path, list });
    };
    void attempt(ask(), t("Storage Manager"));
    return () => {
      isCurrent = false;
    };
  }, [path, isWhole, read]);
  const list = found?.path === path ? found.list : [];
  const revision = list.find((r) => r.id === chosen) ?? list[0];
  const show = (r: Revision, name: string) => attempt(openRevision(path, r.id, name), t("Storage Manager"));
  // Of a file there is only one to open.
  const only = (r: Revision) => (isWhole ? undefined : r.files.find((f) => !f.is_deleted && CAN_OPEN.test(f.path)));
  return (
    <>
      <section className="objects">
        <h4>
          {t("VCS Revisions")}
          <button onClick={() => attempt(refreshVersions(), t("Storage Manager"))}>{t("Refresh")}</button>
        </h4>
        <Table
          label={t("VCS Revisions")}
          columns={COLUMNS}
          items={list}
          id={(r) => r.id}
          sorting={revisionsBy}
          isChosen={(r) => r.id === revision?.id}
          choose={(r) => setChosen(r.id)}
          text={(r) => `${r.comment} ${r.author} ${r.short}`}
          onDoubleClick={(r) => {
            const file = only(r);
            if (file) void show(r, file.path);
          }}
          onContextMenu={(r, event) => {
            const file = only(r);
            setChosen(r.id);
            if (file) openAt([{ label: t("Open"), act: () => show(r, file.path) }], { x: event.clientX, y: event.clientY });
          }}
        />
      </section>
      {revision && (
        <section className="revision">
          <p>{revision.comment}</p>
          <ul>
            {revision.files.map((file) => (
              <li key={file.path} className={file.is_deleted ? "gone" : ""}>
                {!file.is_deleted && CAN_OPEN.test(file.path) ? (
                  <button onClick={() => show(revision, file.path)}>{file.path}</button>
                ) : (
                  file.path
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}
