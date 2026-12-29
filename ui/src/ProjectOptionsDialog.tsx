// Project, Project Options: how names connect, what is reported, and the project's parameters. The tabs
// and names are Altium's, as far as we have a use for them.

import { useState } from "react";
import { api, LEVELS, type Level, type ProjectSettings } from "./api";
import { attempt, dialog, fileName, reopenProject } from "./app";
import { Dialog } from "./dialogs";

const TABS = ["Error Reporting", "Connection Matrix", "Options", "Parameters"] as const;

const SCOPES = [
  "Automatic (Based on project contents)",
  "Flat (Only ports global)",
  "Hierarchical (Sheet entry <-> port connections, power ports global)",
  "Global (Netlabels and ports global)",
  "Strict Hierarchical (Sheet entry <-> port connections, power ports local)",
];
/** The order in which Altium lists them. */
const SCOPE_ORDER = [0, 1, 2, 4, 3];

const SWITCHES = [
  ["portNames", "Allow Ports to Name Nets"],
  ["entryNames", "Allow Sheet Entries to Name Nets"],
  ["singlePinNets", "Allow Single Pin Nets"],
  ["numberLocalNets", "Append Sheet Numbers to Local Nets"],
  ["powerFirst", "Power Port Names Take Priority"],
  ["swapByLabels", "Allow Pin Swapping by Adding / Removing Net-Labels"],
  ["swapByPins", "Allow Pin Swapping by Changing Schematic Pins"],
] as const;

/** The rows and columns of the matrix, in the order of the file. */
const KINDS = [
  "Input Pin",
  "IO Pin",
  "Output Pin",
  "Open Collector Pin",
  "Passive Pin",
  "HiZ Pin",
  "Open Emitter Pin",
  "Power Pin",
  "Input Port",
  "Output Port",
  "Bidirectional Port",
  "Unspecified Port",
  "Input Sheet Entry",
  "Output Sheet Entry",
  "Bidirectional Sheet Entry",
  "Unspecified Sheet Entry",
  "Unconnected",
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
      return setError("Each parameter needs a name");
    }
    const wanted = { ...now, parameters };
    try {
      if (JSON.stringify(wanted) !== JSON.stringify(settings)) {
        await api.setProjectSettings(path, wanted);
        await reopenProject();
      }
      dialog.value = null;
    } catch (problem) {
      setError(String(problem));
    }
  };
  return (
    <Dialog title={`Options for PCB Project ${fileName(path)}`} wide accept={() => void attempt(accept())}>
      <div className="tabs" role="tablist">
        {TABS.map((name) => (
          <button
            key={name}
            type="button"
            role="tab"
            aria-selected={name === tab}
            onClick={() => setTab(name)}
          >
            {name}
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
              <th>Violation Type Description</th>
              <th>Report Mode</th>
            </tr>
          </thead>
          <tbody>
            {groups.flatMap((group) => [
              <tr key={group} className="title">
                <td colSpan={2}>Violations Associated with {group}</td>
              </tr>,
              ...now.levels
                .filter((l) => l.group === group)
                .map(({ number, name, level }) => (
                  <tr key={number}>
                    <td>{name}</td>
                    <td>
                      <select
                        aria-label={name}
                        value={level}
                        onChange={(event) => change(number, event.target.value as Level)}
                      >
                        {LEVELS.map((l) => (
                          <option key={l}>{l}</option>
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
        These are the kinds that Altidumb checks and can store a mode for. Others in the file stay as
        they are.
      </p>
      <button type="button" onClick={() => set({ levels: usual.levels })}>
        Set To Installation Defaults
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
  const described = over && `${KINDS[over[0]]} connected to ${KINDS[over[1]]}: ${now.matrix[over[0]][over[1]]}`;
  return (
    <div>
      <div className="matrix" role="grid" aria-label="Connection Matrix" onPointerLeave={() => setOver(null)}>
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
              aria-label={`${KINDS[i]} and ${KINDS[j]}: ${level}`}
              onPointerEnter={() => setOver([i, j])}
              onFocus={() => setOver([i, j])}
              onClick={() => click(i, j)}
            />
          )),
        ])}
      </div>
      <p className="hint">{described ?? "Click a square to go through the report modes"}</p>
      <p className="legend">
        {LEVELS.map((level, i) => (
          <span key={level}>
            <i className={`level-${i}`} /> {level}
          </span>
        ))}
      </p>
      <button type="button" onClick={() => set({ matrix: usual.matrix })}>
        Set To Installation Defaults
      </button>
    </div>
  );
}

function Names({ now, set }: Tab) {
  return (
    <div>
      <h3>Netlist Options</h3>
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
      <h3>Net Identifier Scope</h3>
      <select
        aria-label="Net Identifier Scope"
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
              <th>Name</th>
              <th>Value</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {parameters.map((parameter, i) => (
              <tr key={i}>
                {([0, 1] as const).map((part) => (
                  <td key={part}>
                    <input
                      aria-label={`${part === 0 ? "Name" : "Value"} ${i + 1}`}
                      value={parameter[part]}
                      onChange={(event) => change(i, part, event.target.value)}
                    />
                  </td>
                ))}
                <td>
                  <button
                    type="button"
                    title="Remove"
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
        Add
      </button>
    </div>
  );
}
