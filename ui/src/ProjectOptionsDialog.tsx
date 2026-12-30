// Project, Project Options: how names connect, what is reported, and the project's parameters. The tabs
// and names are Altium's, as far as we have a use for them.

import { useState } from "react";
import { api, LEVELS, type Level, type ProjectSettings } from "./api";
import { attempt, dialog, fileName, reopenProject, reason } from "./app";
import { Dialog } from "./dialogs";
import { t } from "./language";

const TABS = ["Error Reporting", "Connection Matrix", "Options", "Parameters"] as const;

const SCOPES = [
  t("Automatic (Based on project contents)"),
  t("Flat (Only ports global)"),
  t("Hierarchical (Sheet entry <-> port connections, power ports global)"),
  t("Global (Netlabels and ports global)"),
  t("Strict Hierarchical (Sheet entry <-> port connections, power ports local)"),
];
/** The order in which Altium lists them. */
const SCOPE_ORDER = [0, 1, 2, 4, 3];

const SWITCHES = [
  ["portNames", t("Allow Ports to Name Nets")],
  ["entryNames", t("Allow Sheet Entries to Name Nets")],
  ["singlePinNets", t("Allow Single Pin Nets")],
  ["numberLocalNets", t("Append Sheet Numbers to Local Nets")],
  ["powerFirst", t("Power Port Names Take Priority")],
  ["swapByLabels", t("Allow Pin Swapping by Adding / Removing Net-Labels")],
  ["swapByPins", t("Allow Pin Swapping by Changing Schematic Pins")],
] as const;

/** The rows and columns of the matrix, in the order of the file. */
const KINDS = [
  t("Input Pin"),
  t("IO Pin"),
  t("Output Pin"),
  t("Open Collector Pin"),
  t("Passive Pin"),
  t("HiZ Pin"),
  t("Open Emitter Pin"),
  t("Power Pin"),
  t("Input Port"),
  t("Output Port"),
  t("Bidirectional Port"),
  t("Unspecified Port"),
  t("Input Sheet Entry"),
  t("Output Sheet Entry"),
  t("Bidirectional Sheet Entry"),
  t("Unspecified Sheet Entry"),
  t("Unconnected"),
];

const next = (level: Level): Level => LEVELS[(LEVELS.indexOf(level) + 1) % LEVELS.length];

export function ProjectOptionsDialog(props: {
  path: string;
  settings: ProjectSettings;
  /** The options of a new project. */
  usual: ProjectSettings;
}) {
  const { path, settings, usual } = props;
  const [tab, setTab] = useState<(typeof TABS)[number]>("Error Reporting");
  const [now, setNow] = useState(settings);
  const [error, setError] = useState("");
  const set = (changed: Partial<ProjectSettings>) => setNow({ ...now, ...changed });
  const accept = async () => {
    const parameters = now.parameters.filter(([name, value]) => name.trim() !== "" || value !== "");
    if (parameters.some(([name]) => name.trim() === "")) {
      setTab("Parameters");
      return setError(t("Each parameter needs a name"));
    }
    const wanted = { ...now, parameters };
    try {
      if (JSON.stringify(wanted) !== JSON.stringify(settings)) {
        await api.setProjectSettings(path, wanted);
        await reopenProject();
      }
      dialog.value = null;
    } catch (problem) {
      setError(reason(problem));
    }
  };
  return (
    <Dialog title={t("Options for PCB Project {path}", { path: fileName(path) })} wide accept={() => void attempt(accept())}>
      <div className="tabs" role="tablist">
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            aria-selected={name === tab}
            onClick={() => setTab(name)}
          >
            {t(name)}
          </button>
        ))}
      </div>
      {tab === "Error Reporting" && <Reporting now={now} usual={usual} set={set} />}
      {tab === "Connection Matrix" && <Connections now={now} usual={usual} set={set} />}
      {tab === "Options" && <Names now={now} set={set} />}
      {tab === "Parameters" && <Parameters now={now} set={set} />}
      {error && <p className="error">{error}</p>}
    </Dialog>
  );
}

interface Tab {
  now: ProjectSettings;
  set: (changed: Partial<ProjectSettings>) => void;
}

function Reporting({ now, usual, set }: Tab & { usual: ProjectSettings }) {
  const groups = [...new Set(now.levels.map((l) => l.group))];
  const change = (number: number, level: Level) =>
    set({ levels: now.levels.map((l) => (l.number === number ? { ...l, level } : l)) });
  return (
    <div>
      <div className="table project-options">
        <table>
          <thead>
            <tr>
              <th>{t("Violation Type Description")}</th>
              <th>{t("Report Mode")}</th>
            </tr>
          </thead>
          <tbody>
            {groups.flatMap((group) => [
              <tr key={group} className="title">
                <td colSpan={2}>{t("Violations Associated with {group}", { group: t(group) })}</td>
              </tr>,
              ...now.levels
                .filter((l) => l.group === group)
                .map(({ number, name, level }) => (
                  <tr key={number}>
                    <td>{t(name)}</td>
                    <td>
                      <select
                        aria-label={t(name)}
                        value={level}
                        onChange={(event) => change(number, event.target.value as Level)}
                      >
                        {LEVELS.map((l) => (
                          <option key={l} value={l}>
                            {t(l)}
                          </option>
                        ))}
                      </select>
                    </td>
                  </tr>
                )),
            ])}
          </tbody>
        </table>
      </div>
      <p className="hint">
        {t("These are the kinds that Altidumb checks and can store a mode for. Others in the file stay as they are.")}
      </p>
      <button type="button" onClick={() => set({ levels: usual.levels })}>
        {t("Set To Installation Defaults")}
      </button>
    </div>
  );
}

function Connections({ now, usual, set }: Tab & { usual: ProjectSettings }) {
  const [over, setOver] = useState<[number, number] | null>(null);
  // Which of two things comes first makes no difference, so both squares change.
  const click = (a: number, b: number) => {
    const level = next(now.matrix[a][b]);
    const isIt = (i: number, j: number) => (i === a && j === b) || (i === b && j === a);
    set({ matrix: now.matrix.map((row, i) => row.map((l, j) => (isIt(i, j) ? level : l))) });
  };
  const described = over && t("{one} connected to {other}: {level}", { one: KINDS[over[0]], other: KINDS[over[1]], level: t(now.matrix[over[0]][over[1]]) });
  return (
    <div>
      <div className="matrix" role="grid" aria-label={t("Connection Matrix")} onPointerLeave={() => setOver(null)}>
        <span />
        {KINDS.map((kind) => (
          <span key={kind} className="column">
            {kind}
          </span>
        ))}
        {now.matrix.map((row, i) => [
          <span key={KINDS[i]} className="row">
            {KINDS[i]}
          </span>,
          ...row.map((level, j) => (
            <button
              key={`${i} ${j}`}
              type="button"
              className={`level-${LEVELS.indexOf(level)}`}
              aria-label={t("{one} and {other}: {level}", { one: KINDS[i], other: KINDS[j], level: t(level) })}
              onPointerEnter={() => setOver([i, j])}
              onFocus={() => setOver([i, j])}
              onClick={() => click(i, j)}
            />
          )),
        ])}
      </div>
      <p className="hint">{described ?? t("Click a square to go through the report modes")}</p>
      <p className="legend">
        {LEVELS.map((level, i) => (
          <span key={level}>
            <i className={`level-${i}`} /> {t(level)}
          </span>
        ))}
      </p>
      <button type="button" onClick={() => set({ matrix: usual.matrix })}>
        {t("Set To Installation Defaults")}
      </button>
    </div>
  );
}

function Names({ now, set }: Tab) {
  return (
    <div>
      <h3>{t("Netlist Options")}</h3>
      {SWITCHES.map(([key, label]) => (
        <label key={key} className="option">
          <input
            type="checkbox"
            checked={now[key]}
            onChange={(event) => set({ [key]: event.target.checked })}
          />
          {label}
        </label>
      ))}
      <h3>{t("Net Identifier Scope")}</h3>
      <select
        aria-label={t("Net Identifier Scope")}
        value={now.scope}
        onChange={(event) => set({ scope: Number(event.target.value) })}
      >
        {SCOPE_ORDER.map((scope) => (
          <option key={scope} value={scope}>
            {SCOPES[scope]}
          </option>
        ))}
      </select>
    </div>
  );
}

function Parameters({ now, set }: Tab) {
  const { parameters } = now;
  const change = (at: number, part: 0 | 1, text: string) => {
    const changed = parameters.map(([name, value], i): [string, string] => {
      if (i !== at) return [name, value];
      return part === 0 ? [text, value] : [name, text];
    });
    set({ parameters: changed });
  };
  return (
    <div>
      <div className="table project-options">
        <table>
          <thead>
            <tr>
              <th>{t("Name")}</th>
              <th>{t("Value")}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {parameters.map((parameter, i) => (
              <tr key={i}>
                {([0, 1] as const).map((part) => (
                  <td key={part}>
                    <input
                      aria-label={`${part === 0 ? t("Name") : t("Value")} ${i + 1}`}
                      value={parameter[part]}
                      onChange={(event) => change(i, part, event.target.value)}
                    />
                  </td>
                ))}
                <td>
                  <button
                    type="button"
                    title={t("Remove")}
                    onClick={() => set({ parameters: parameters.filter((_, n) => n !== i) })}
                  >
                    &times;
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <button type="button" onClick={() => set({ parameters: [...parameters, ["", ""]] })}>
        {t("Add")}
      </button>
    </div>
  );
}
