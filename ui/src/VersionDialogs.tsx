// The dialogs for a Git repository: what to commit, which branch, and what to do if both sides changed a file.

import { useEffect, useRef, useState } from "react";
import { api, type Earlier, type Pulled, type Repository, type Side } from "./api";
import { attempt, dialog, documents, fileName, project } from "./app";
import { askForText, askYesNo, Dialog } from "./dialogs";
import { t } from "./language";
import { openAt } from "./menu";
import type { Entry } from "./menus";
import {
  addTag,
  commit,
  compareRevisions,
  fetchRevisions,
  pull,
  push,
  refreshVersions,
  repositoryFile,
  restore,
  restoreLast,
  showStorage,
  STATES,
  switchBranch,
  versions,
} from "./versions";

const TITLE = t("Version Control");
const close = () => (dialog.value = null);

/** Files that the project lists or that are open are what somebody most likely wants to commit. */
export async function showCommit(only?: string) {
  const repository = await api.repository(repositoryFile());
  if (repository.files.length === 0) {
    await askNothing(t("Nothing has changed since the last commit."));
    return;
  }
  const own = project.value ? [project.value.path, ...project.value.documents.map((d) => d.path)] : [];
  const wanted = new Set(only ? [only] : [...own, ...documents.value.map((d) => d.path)]);
  const isWanted = (path: string) => wanted.has(path) || [...wanted].some((w) => isSame(w, path));
  const chosen = repository.files.filter((f) => f.state !== "conflict" && isWanted(f.path)).map((f) => f.name);
  dialog.value = <CommitDialog repository={repository} first={chosen} />;
}

const plain = (path: string) => path.replace(/^\\\\\?\\/, "").replaceAll("\\", "/").toLowerCase();

/** Windows has several ways to write a path, and links lead to the same file. */
export const isSame = (a: string, b: string) => plain(a) === plain(b);

const askNothing = (text: string) =>
  new Promise<void>((resolve) => {
    const done = () => {
      close();
      resolve();
    };
    dialog.value = (
      <Dialog title={TITLE} onClose={done}>
        <p>{text}</p>
      </Dialog>
    );
  });

function CommitDialog({ repository, first }: { repository: Repository; first: string[] }) {
  const { files, branch } = repository;
  const [chosen, setChosen] = useState(() => new Set(first));
  const [message, setMessage] = useState("");
  const [name, setName] = useState("");
  const [address, setAddress] = useState("");
  const isKnown = repository.author !== null;
  const comment = useRef<HTMLTextAreaElement>(null);
  // The dialog itself goes to its first field.
  useEffect(() => comment.current?.focus(), []);
  const isReady = chosen.size > 0 && message.trim() !== "" && (isKnown || (name.trim() !== "" && address.trim() !== ""));
  const unsaved = documents.value.filter((d) => d.info.state?.modified).map((d) => d.path);
  const open = files.filter((f) => chosen.has(f.name) && unsaved.some((path) => isSame(path, f.path)));
  const run = (isPushed: boolean) => {
    if (!isReady) return;
    close();
    const author: [string, string] | null = isKnown ? null : [name.trim(), address.trim()];
    const work = async () => {
      if ((await commit([...chosen], message, author)) && isPushed) await push();
    };
    attempt(work(), TITLE);
  };
  const toggle = (file: string) => {
    const next = new Set(chosen);
    if (!next.delete(file)) next.add(file);
    setChosen(next);
  };
  const choosable = files.filter((f) => f.state !== "conflict");
  const isAll = chosen.size === choosable.length;
  return (
    <Dialog
      title={t("Commit to Version Control")}
      wide
      accept={() => run(false)}
      buttons={[
        t("Commit"),
        repository.hasServer && (
          <button key="push" type="button" disabled={!isReady} onClick={() => run(true)}>
            {t("Commit and Push")}
          </button>
        ),
      ]}
    >
      <p>{t("Branch {branch}", { branch })}</p>
      <label className="option">
        <input
          type="checkbox"
          checked={isAll}
          onChange={() => setChosen(new Set(isAll ? [] : choosable.map((f) => f.name)))}
        />
        {t("All")}
      </label>
      <div className="commit-files">
        {files.map((file) => (
          <label key={file.name} className="option">
            <input
              type="checkbox"
              checked={chosen.has(file.name)}
              disabled={file.state === "conflict"}
              onChange={() => toggle(file.name)}
            />
            <span className="name">{file.name}</span>
            <span className={`vcs ${file.state}`}>{STATES[file.state].name}</span>
          </label>
        ))}
      </div>
      {open.length > 0 && (
        <p className="hint warning">
          {t("Changes that aren't saved won't be in the commit: {files}", { files: open.map((f) => fileName(f.name)).join(", ") })}
        </p>
      )}
      <label className="tall">
        {t("Comment")}
        <textarea ref={comment} rows={4} value={message} onChange={(event) => setMessage(event.target.value)} />
      </label>
      {!isKnown && (
        <>
          <p className="hint">{t("Git doesn't know who you are yet. Everybody who gets the repository can read this.")}</p>
          <label>
            {t("Name")}
            <input value={name} onChange={(event) => setName(event.target.value)} />
          </label>
          <label>
            {t("Email address")}
            <input value={address} onChange={(event) => setAddress(event.target.value)} />
          </label>
        </>
      )}
    </Dialog>
  );
}

export async function pullAndAsk(choices: Record<string, Side> = {}) {
  const open = await pull(choices);
  if (open) dialog.value = <ChooseDialog open={open} known={choices} />;
}

function ChooseDialog(props: { open: Extract<Pulled, { type: "choose" }>; known: Record<string, Side> }) {
  const { files, own, server } = props.open;
  const [choices, setChoices] = useState(props.known);
  const near = repositoryFile();
  const accept = () => {
    if (!files.every((file) => choices[file])) return;
    close();
    attempt(pullAndAsk(choices), TITLE);
  };
  const look = (name: string) => {
    close();
    attempt(compareRevisions(beside(near, name), { id: own, name }, { id: server, name }), TITLE);
  };
  return (
    <Dialog title={t("Changed Here and on the Server")} wide accept={accept} buttons={[t("Pull")]}>
      <p>
        {t("Both you and somebody else changed these files. Two versions of a design can't be put together, so choose which one to keep. The other one stays in the history.")}
      </p>
      {files.map((file) => (
        <div key={file} className="both">
          <span>{file}</span>
          <select
            aria-label={file}
            value={choices[file] ?? ""}
            onChange={(event) => setChoices({ ...choices, [file]: event.target.value as Side })}
          >
            <option value="" disabled>
              {t("Choose...")}
            </option>
            <option value="own">{t("Keep Mine")}</option>
            <option value="server">{t("Take the Server's")}</option>
          </select>
          <button type="button" disabled={!CAN_COMPARE.test(file)} onClick={() => look(file)}>
            {t("Compare")}
          </button>
        </div>
      ))}
      <p className="hint">{t("Nothing has been changed yet. To compare, this closes. Pull again when you know.")}</p>
    </Dialog>
  );
}

/** What this program can show two revisions of. */
export const CAN_COMPARE = /\.(SchDoc|PcbDoc|SchLib|PcbLib|PCBDwf)$/i;

/** A path for a file that may not be here now, next to one that is. */
const beside = (near: string, name: string) => near.replace(/[^\\/]*$/, "") + name.split("/").pop();

export async function askForBranch() {
  const found = await askForText(t("New Branch"), [{ label: t("Name") }]);
  if (found) await switchBranch(found[0].trim(), true);
}

export async function askForTag(near: string, id: string) {
  const found = await askForText(t("Add Tag"), [{ label: t("Name") }, { label: t("Comment"), optional: true }]);
  if (found) await addTag(near, id, found[0].trim(), found[1]);
}

/** Asks before a file goes back to a revision, or to the last one. */
export async function askToRestore(path: string, before?: Earlier) {
  const values = { name: fileName(path), revision: before?.id.slice(0, 7) ?? "" };
  const question = before
    ? t("Put {name} back to revision {revision}? What the file has now goes to the History folder. Changes that aren't saved are lost.", values)
    : t("Put {name} back to the last revision? What the file has now goes to the History folder. Changes that aren't saved are lost.", values);
  if (!(await askYesNo(t("Revert"), question))) return;
  await (before ? restore(path, before) : restoreLast(path));
}

/** Asks whether a repository may start what it names. */
export const askAboutPrograms = (title: string, question: string, lines: string[] = []) =>
  new Promise<boolean>((resolve) => {
    const answer = (value: boolean) => {
      close();
      resolve(value);
    };
    dialog.value = (
      <Dialog title={title} wide accept={() => answer(true)} onClose={() => answer(false)} buttons={[t("Allow")]}>
        <p>{question}</p>
        <ul className="programs">
          {lines.map((line) => (
            <li key={line}>
              <code>{line}</code>
            </li>
          ))}
        </ul>
      </Dialog>
    );
  });

/** What can be done with the repository, with its branches. */
export async function openBranchMenu(at: { x: number; y: number }) {
  const { branches, branch, hasServer } = await api.repository(repositoryFile());
  const entry = (label: string, act: () => unknown): Entry => ({
    label,
    act: () => void attempt(Promise.resolve().then(act), TITLE),
  });
  const withServer = [entry(t("Fetch"), fetchRevisions), entry(t("Pull"), () => pullAndAsk()), entry(t("Push"), push)];
  const others = branches.filter((b) => b.name !== branch);
  const items: Entry[] = [
    entry(t("Commit..."), () => showCommit()),
    ...(hasServer ? withServer : []),
    "-",
    entry(t("New Branch..."), askForBranch),
    ...others.slice(0, 30).map((b) => entry(t("Switch to {branch}", { branch: b.name }), () => switchBranch(b.name))),
    "-",
    entry(t("Refresh"), refreshVersions),
    entry(t("Storage Manager"), () => showStorage()),
  ];
  openAt(items, at);
}

export const isCommitted = (path: string) => {
  const state = versions.value?.files[path];
  return state !== undefined && state !== "unversioned" && state !== "scheduledForAddition";
};
