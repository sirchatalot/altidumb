// Tools, Teardrops: adds them to pads, vias and tracks, or takes them away.

import { useState } from "react";
import { api, type TeardropOptions, type TeardropSize } from "./api";
import { attempt, change, dialog, report, showPanel, type Message } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";

type Kind = "vias" | "pads" | "tracks" | "junctions";

const KINDS: { kind: Kind; label: string; of: string }[] = [
  { kind: "vias", label: "Via / TH Pad", of: "of the diameter" },
  { kind: "pads", label: "SMD Pad", of: "of the track's width" },
  { kind: "tracks", label: "Tracks", of: "of the narrow track's width" },
  { kind: "junctions", label: "T-Junction", of: "of the primary track's width" },
];

/** What was chosen last, except for the sizes, which are in the board. */
let last = { curved: true, force: false, adjust: true, report: false, off: [] as Kind[] };

/** Adds teardrops, or takes them away, and says where there couldn't be any. */
async function run(space: Space, options: TeardropOptions, withReport: boolean) {
  const [count] = options.remove ? [0] : await api.planTeardrops(space.place, options);
  await change(space, () => ({ type: "teardrops", options }), false);
  if (options.remove) return;
  // Objects have other numbers now, so places are looked up again.
  const [, failed] = await api.planTeardrops(space.place, options);
  const source = "Teardrops";
  const { path, page } = space.place;
  const about = failed.map(
    ({ name, object, at, reason }): Message => ({
      kind: "Warning",
      text: `${reason}: ${name || "track"} has no teardrop`,
      source,
      place: { path, page },
      objects: [object],
      area: [at[0] - 50, at[1] - 50, at[0] + 50, at[1] + 50],
    }),
  );
  const done = `${count} teardrops added, ${failed.length} failed`;
  report({ kind: "Info", text: done, source }, ...(withReport ? about : []));
  if (withReport || failed.length > 0) showPanel("messages");
}

export function TeardropsDialog({ space, sizes }: { space: Space; sizes: TeardropOptions }) {
  const selected = [...space.selectedObjects];
  const [remove, setRemove] = useState(false);
  const [only, setOnly] = useState(selected.length > 0);
  const [now, setNow] = useState(last);
  const [size, setSize] = useState<Record<Kind, TeardropSize>>({
    vias: sizes.vias!,
    pads: sizes.pads!,
    tracks: { length: sizes.tracks!, width: 100 },
    junctions: sizes.junctions!,
  });
  const isOn = (kind: Kind) => !now.off.includes(kind);
  const wrong = KINDS.some(({ kind }) => {
    const { length, width } = size[kind];
    return isOn(kind) && !(length > 0 && width > 0);
  });

  const accept = () => {
    if (wrong) return;
    last = now;
    dialog.value = null;
    const given = (kind: Kind) => (isOn(kind) ? size[kind] : null);
    const { curved, force, adjust } = now;
    const options: TeardropOptions = {
      remove,
      objects: only ? selected : null,
      curved,
      force,
      adjust,
      vias: given("vias"),
      pads: given("pads"),
      tracks: given("tracks")?.length ?? null,
      junctions: given("junctions"),
    };
    attempt(run(space, options, now.report), "Teardrops");
  };
  const radio = (label: string, checked: boolean, choose: () => void, disabled = false) => (
    <label className="option">
      <input type="radio" checked={checked} disabled={disabled} onChange={choose} />
      {label}
    </label>
  );
  const flag = (key: "force" | "adjust" | "report", label: string) => (
    <label className="option">
      <input
        type="checkbox"
        checked={now[key]}
        disabled={remove}
        onChange={(event) => setNow({ ...now, [key]: event.target.checked })}
      />
      {label}
    </label>
  );
  const percent = (kind: Kind, key: keyof TeardropSize, label: string) => (
    <input
      type="number"
      min="1"
      aria-label={`${label} ${key}`}
      disabled={!isOn(kind) || remove}
      value={Number.isNaN(size[kind][key]) ? "" : size[kind][key]}
      onChange={(event) =>
        setSize({ ...size, [kind]: { ...size[kind], [key]: event.target.valueAsNumber } })
      }
    />
  );
  return (
    <Dialog title="Teardrops" wide accept={accept}>
      <div className="teardrops">
        <section>
          <h3>Working Mode</h3>
          {radio("Add", !remove, () => setRemove(false))}
          {radio("Remove", remove, () => setRemove(true))}
        </section>
        <section>
          <h3>Objects</h3>
          {radio("All", !only, () => setOnly(false))}
          {radio("Selected only", only, () => setOnly(true), selected.length === 0)}
        </section>
        <section>
          <h3>Options</h3>
          <label>
            Teardrop style
            <select
              value={now.curved ? "curved" : "line"}
              disabled={remove}
              onChange={(event) => setNow({ ...now, curved: event.target.value === "curved" })}
            >
              <option value="curved">Curved</option>
              <option value="line">Line</option>
            </select>
          </label>
          {flag("force", "Force teardrops")}
          {flag("adjust", "Adjust teardrop size")}
          {flag("report", "Generate report")}
        </section>
      </div>
      <h3>Scope</h3>
      <div className="table">
        <table>
          <thead>
            <tr>
              <th>Objects</th>
              <th>Length (%)</th>
              <th>Width (%)</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {KINDS.map(({ kind, label, of }) => (
              <tr key={kind}>
                <td>
                  <label className="option">
                    <input
                      type="checkbox"
                      checked={isOn(kind)}
                      disabled={remove}
                      onChange={() => {
                        const others = now.off.filter((k) => k !== kind);
                        setNow({ ...now, off: isOn(kind) ? [...others, kind] : others });
                      }}
                    />
                    {label}
                  </label>
                </td>
                <td>{percent(kind, "length", label)}</td>
                <td>{kind === "tracks" ? "Auto" : percent(kind, "width", label)}</td>
                <td>{of}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Dialog>
  );
}
