// The files of the project with what Git says about them, and their revisions.

import { useEffect, useState } from "react";
import { api, type Revision, type Touched } from "../api";
import { attempt, documents, fileName, project, reason } from "../app";
import { language, t } from "../language";
import { openAt } from "../menu";
import type { Entry } from "../menus";
import { pathOf } from "../revisions";
import { settings } from "../settings";
import { Signal } from "../signal";
import type { Sorting } from "../sorting";
import {
  compareRevisions,
  compareWithLast,
  fetchRevisions,
  inStorage,
  openRevision,
  push,
  refreshVersions,
  STATES,
  versions,
  versionsRead,
} from "../versions";
import { askForTag, askToRestore, CAN_COMPARE, isCommitted, pullAndAsk, showCommit } from "../VersionDialogs";
import { Table, type Column } from "./Table";

const filesBy = new Signal<Sorting>({ column: t("File"), down: false });
const revisionsBy = new Signal<Sorting>({ column: t("Date Modified"), down: true });

const TITLE = t("Storage Manager");
const entry = (label: string, act: () => Promise<unknown>): Entry => ({ label, act: () => void attempt(act(), TITLE) });

/** Says why nothing can be shown: there is no repository, or no Git. */
function NoRepository({ path }: { path?: string }) {
  const [problem, setProblem] = useState("");
  useEffect(() => {
    let isCurrent = true;
    setProblem("");
    const say = (error: unknown) => {
      const text = reason(error);
      if (isCurrent) setProblem(text.charAt(0).toUpperCase() + text.slice(1));
    };
    if (path) api.repository(path).catch(say);
    return () => void (isCurrent = false);
  }, [path]);
  return <p className="panel empty">{path ? problem : t("Open a project that is in a Git repository first.")}</p>;
}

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
    return <NoRepository path={paths[0]} />;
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
          onDoubleClick={(path) => {
            if (isCommitted(path) && CAN_COMPARE.test(path)) attempt(compareWithLast(path), TITLE);
          }}
          onContextMenu={(path, event) => {
            inStorage.value = path;
            openAt(fileEntries(path), { x: event.clientX, y: event.clientY });
          }}
        />
      </section>
      <Revisions path={chosen} isWhole={isWhole} paths={paths} />
    </div>
  );
}

/** What can be done with a file and its last revision. */
export function fileEntries(path: string): Entry[] {
  const items = [entry(t("Commit..."), () => showCommit(path))];
  if (!isCommitted(path)) return items;
  if (CAN_COMPARE.test(path)) items.push(entry(t("Compare with Last Revision"), () => compareWithLast(path)));
  items.push(entry(t("Revert to Last Revision..."), () => askToRestore(path)));
  return items;
}

const when = (date: string) => new Date(date).toLocaleString(language());

const COLUMNS: Column<Revision>[] = [
  // By when it was, so that what it is sorted by at first has the latest on top.
  { name: t("Date Modified"), key: (r) => Date.parse(r.date), view: (r) => when(r.date) },
  { name: t("Revision"), key: (r) => r.short },
  { name: t("Author"), key: (r) => r.author },
  {
    name: t("Comment"),
    key: (r) => r.comment.split("\n")[0],
    view: (r) => (
      <>
        {r.tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
        {r.comment.split("\n")[0]}
      </>
    ),
  },
];

/** What can be done with a file as it was at a revision. `own` is where it is now, if it still is. */
function revisionEntries(near: string, own: string | null, revision: Revision, file: Touched | undefined): Entry[] {
  const items: Entry[] = [];
  const at = { id: revision.id, name: file?.path ?? "" };
  if (file && !file.is_deleted) {
    const { before } = file;
    if (CAN_COMPARE.test(file.path)) {
      items.push(entry(t("Open"), () => openRevision(near, at.id, at.name)));
      if (own) items.push(entry(t("Compare with Current"), () => compareRevisions(own, at)));
      if (before) {
        const place = own ?? near.replace(/[^\\/]*$/, "") + file.path.split("/").pop();
        const earlier = { id: revision.parent, name: before };
        items.push(entry(t("Compare with Previous Revision"), () => compareRevisions(place, earlier, at)));
      }
    }
    if (own) items.push(entry(t("Revert to This Revision..."), () => askToRestore(own, at)));
    items.push("-");
  }
  items.push(entry(t("Add Tag..."), () => askForTag(near, revision.id)));
  return items;
}

interface RevisionsProps {
  path: string;
  isWhole: boolean;
  paths: string[];
}

function Revisions({ path, isWhole, paths }: RevisionsProps) {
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
  const only = (r: Revision) => (isWhole ? undefined : r.files[0]);
  return (
    <>
      <section className="objects">
        <h4>
          {t("VCS Revisions")}
          <span className="actions">
            <button onClick={() => attempt(showCommit(), TITLE)}>{t("Commit...")}</button>
            <button onClick={() => attempt(fetchRevisions(), TITLE)}>{t("Fetch")}</button>
            <button onClick={() => attempt(pullAndAsk(), TITLE)}>{t("Pull")}</button>
            <button onClick={() => attempt(push(), TITLE)}>{t("Push")}</button>
            <button onClick={() => attempt(refreshVersions(), TITLE)}>{t("Refresh")}</button>
          </span>
        </h4>
        <Table
          label={t("VCS Revisions")}
          columns={COLUMNS}
          items={list}
          id={(r) => r.id}
          sorting={revisionsBy}
          isChosen={(r) => r.id === revision?.id}
          choose={(r) => setChosen(r.id)}
          text={(r) => `${r.comment} ${r.author} ${r.short} ${r.tags.join(" ")}`}
          onDoubleClick={(r) => {
            const file = only(r);
            if (file && !file.is_deleted && CAN_COMPARE.test(file.path)) void show(r, file.path);
          }}
          onContextMenu={(r, event) => {
            setChosen(r.id);
            openAt(revisionEntries(path, isWhole ? null : path, r, only(r)), { x: event.clientX, y: event.clientY });
          }}
        />
      </section>
      {revision && (
        <section className="revision">
          <p>{revision.comment}</p>
          <ul>
            {revision.files.map((file) => (
              <li
                key={file.path}
                className={file.is_deleted ? "gone" : ""}
                onContextMenu={(event) => {
                  const own = isWhole ? pathOf(file.path, paths) : path;
                  openAt(revisionEntries(path, own, revision, file), { x: event.clientX, y: event.clientY });
                }}
              >
                {!file.is_deleted && CAN_COMPARE.test(file.path) ? (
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
