import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import type { BoardRegion, Edit, Field, Point, Row, Section, Value } from "../api";
import { active, attempt, change, documents, show } from "../app";
import { RouteProperties } from "./RouteProperties";
import { run } from "../commands";
import {
  isAllSchSelected,
  isAllSelected,
  isAnySchSelected,
  isAnySelected,
  SCH_SELECTION_CATEGORIES,
  SELECTION_CATEGORIES,
  SNAP_TARGETS,
  toggleAll,
  toggleAllSch,
  toggleCategory,
  toggleSchCategory,
  toggleSnapTarget,
} from "../selectionFilter";
import type { ObjectSnap, Space } from "../space";
import { length, parseLength, parseNumber, parsePosition, position, type Units } from "../units";
import { choiceName, rowName, t } from "../language";

export function PropertiesPanel() {
  const space = active.use();
  if (!space) return <p className="panel empty">{t("Nothing selected")}</p>;
  return <Properties space={space} />;
}

function Properties({ space }: { space: Space }) {
  const selection = space.selection.use();
  const pending = space.pending.use();
  const routing = space.routing.use();
  const units = space.units.use();
  space.version.use();
  const panel = useRef<HTMLDivElement>(null);
  const resume = pending?.sections.length ? pending.resume : undefined;
  useEffect(() => {
    if (!resume) return;
    const field = panel.current?.querySelector("textarea");
    field?.focus();
    field?.select();
  }, [resume]);
  if (routing) return <RouteProperties route={routing} units={units} />;
  if (pending) {
    const set = (field: Field, value: Value) => pending.set(field.key, value);
    return (
      <div ref={panel} className="panel properties" onKeyDown={(event) => {
        if (!resume || event.shiftKey || event.key !== "Enter") return;
        event.preventDefault();
        event.stopPropagation();
        resume();
      }}>
        <h3>{pending.title}</h3>
        <Sections sections={pending.sections} space={space} units={units} set={set} />
        {!pending.resume && <p className="hint">{t("Click in the design space to place it")}</p>}
      </div>
    );
  }
  if (!selection) return <PageProperties space={space} units={units} />;
  const set = setter(space);
  const count = space.selectedObjects.length;
  // What several objects of one kind have in common can be changed for all of them.
  if (count > 1 && !(space.editable && selection.sections.length > 0)) {
    return (
      <div className="panel properties">
        <h3>{t("{count} objects selected", { count })}</h3>
        <Fold title={t("Selection")}>
          {Object.entries(selection.kinds).map(([kind, number]) => (
            <RowView key={kind} name={t(kind)}>
              {number}
            </RowView>
          ))}
        </Fold>
      </div>
    );
  }
  // The pieces of a polygon stand for all of it.
  const isPolygon = selection.sections[0]?.title === "Polygon Pour";
  const kind = isPolygon ? "Polygon Pour" : (selection.objects[0]?.kind ?? "");
  return (
    <div className="panel properties">
      <h3>{count > 1 ? t("{kind} ({count} objects)", { kind: t(kind), count }) : t(kind)}</h3>
      <Sections sections={selection.sections} space={space} units={units} set={set} />
      {(kind === "Part" || kind === "Parameter Set") && count === 1 && space.editable && (
        <p className="buttons">
          <button onClick={() => run("tools.addParameter")}>{t("Add Parameter")}</button>
        </p>
      )}
    </div>
  );
}

type Setter = (field: Field, value: Value) => void;

/** Changes the selected objects, or the record that a field names. */
function setter(space: Space): Setter | undefined {
  if (!space.editable) return undefined;
  return (field, value) => {
    const { record, key } = field;
    const edit = (): Edit => {
      return { type: "set", objects: [...space.selectedObjects], record, key, value };
    };
    attempt(change(space, edit));
  };
}

/** What Altium shows when nothing is selected. */
function PageProperties({ space, units }: { space: Space; units: Units }) {
  const { area, components, nets, sections } = space.info;
  const size: Point = [area[2] - area[0], area[3] - area[1]];
  const snap = space.snapPitch.use();
  const regions = space.regions.use();
  const document = documents.use().find((d) => d.path === space.place.path);
  if (space.kind === "symbolLibrary" || space.kind === "footprintLibrary") {
    const symbol = space.editor === "sch";
    return (
      <div className="panel properties">
        <h3>{symbol ? t("Component") : t("Footprint")}</h3>
        {symbol && document?.info.state && (
          <label className="option">
            <input
              type="checkbox"
              checked={document.info.state.shown.texts}
              onChange={(event) => attempt(show(space, { texts: event.target.checked }))}
            />
            {t("Always Show Comment/Designator")}
          </label>
        )}
        <Sections sections={sections} space={space} units={units} set={setter(space)} />
        {symbol && space.editable && (
          <p className="buttons">
            <button onClick={() => run("tools.addParameter")}>{t("Add Parameter")}</button>
            <button onClick={() => run("tools.addFootprint")}>{t("Add Footprint")}</button>
          </p>
        )}
      </div>
    );
  }
  return (
    <div className="panel properties">
      <h3>{space.kind === "board" ? t("Board") : t("Document Options")}</h3>
      {space.editor === "pcb" && <BoardControls space={space} units={units} />}
      {space.kind === "schematic" && <SheetControls space={space} units={units} />}
      <Fold title={space.kind === "drawing" ? t("Grids") : t("General")}>
        <RowView name={t("Units")}>{units === "mm" ? "mm" : "mils"}</RowView>
        <RowView name={t("Visible Grid")}>{space.gridShown ? t("Shown") : t("Hidden")}</RowView>
        <RowView name={t("Snap Grid")}>{length(snap, units)}</RowView>
        {space.kind === "schematic" && <RowView name={t("Sheet Size")}>{position(size, units)}</RowView>}
        {components.length > 0 && <RowView name={t("Components")}>{components.length}</RowView>}
        {nets.length > 0 && <RowView name={t("Nets")}>{nets.length}</RowView>}
      </Fold>
      {space.border && regions.map((region, i) => <RegionView key={i} region={region} units={units} />)}
      {space.kind === "drawing" && <Sections sections={sections} space={space} units={units} set={setter(space)} />}
      <p className="hint">{t("Nothing selected")}</p>
    </div>
  );
}

/** PCB Selection Filter and Snap Options shown in Properties when nothing is selected. */
function BoardControls({ space, units }: { space: Space; units: Units }) {
  const filter = space.selectionFilter.use();
  const snapOn = space.snapOn.use();
  const objectSnap = space.objectSnap.use();
  const snapTargets = space.snapTargets.use();
  const snapDist = space.snapDistance.use();
  const allOn = isAllSelected(filter);
  const someOn = isAnySelected(filter) && !allOn;
  const allRef = useRef<HTMLInputElement>(null);
  const [distText, setDistText] = useState(length(snapDist, units));
  const [distBad, setDistBad] = useState(false);

  useEffect(() => {
    if (allRef.current) allRef.current.indeterminate = someOn;
  }, [someOn]);

  useEffect(() => {
    setDistText(length(snapDist, units));
    setDistBad(false);
  }, [snapDist, units]);

  const commitDistance = () => {
    const parsed = parseLength(distText, units);
    if (parsed === null || parsed < 0) {
      setDistBad(true);
      return;
    }
    setDistBad(false);
    space.setSnapDistance(parsed);
    setDistText(length(parsed, units));
  };

  return (
    <>
      <Fold title={t("Selection Filter")}>
        <div className="selection-filter">
          <label className="selection-filter-all">
            <input
              ref={allRef}
              type="checkbox"
              checked={allOn}
              onChange={() => space.setSelectionFilter(toggleAll(filter))}
            />
            {t("All Objects")}
          </label>
          <div className="selection-filter-grid">
            {SELECTION_CATEGORIES.map(([key, label]) => (
              <label key={key}>
                <input
                  type="checkbox"
                  checked={filter[key]}
                  onChange={() => space.setSelectionFilter(toggleCategory(filter, key))}
                />
                {label}
              </label>
            ))}
          </div>
        </div>
      </Fold>
      <Fold title={t("Snap Options")}>
        <RowView name={t("Grids")}>
          <input type="checkbox" checked={snapOn} onChange={() => space.toggleSnap()} />
        </RowView>
        <RowView name={t("Object Hotspots")}>
          <select
            value={objectSnap}
            onChange={(event) => space.setObjectSnap(event.target.value as ObjectSnap)}
          >
            <option value="all">{t("All Layers")}</option>
            <option value="current">{t("Current Layer")}</option>
            <option value="off">{t("Off")}</option>
          </select>
        </RowView>
        <div className="snap-targets">
          <p className="snap-targets-title">{t("Objects for Snapping")}</p>
          <div className="selection-filter-grid">
            {SNAP_TARGETS.map(([key, label]) => (
              <label key={key}>
                <input
                  type="checkbox"
                  checked={snapTargets[key]}
                  disabled={objectSnap === "off"}
                  onChange={() => space.setSnapTargets(toggleSnapTarget(snapTargets, key))}
                />
                {label}
              </label>
            ))}
          </div>
        </div>
        <RowView name={t("Snap Distance")}>
          <input
            type="text"
            value={distText}
            aria-invalid={distBad}
            onChange={(event) => {
              setDistText(event.target.value);
              setDistBad(false);
            }}
            onBlur={commitDistance}
            onKeyDown={(event) => {
              if (event.key === "Enter") commitDistance();
              if (event.key === "Escape") {
                setDistText(length(snapDist, units));
                setDistBad(false);
              }
            }}
          />
        </RowView>
        <p className="buttons">
          <button onClick={() => run("grid.cartesian")}>{t("Cartesian Grid Editor...")}</button>
        </p>
      </Fold>
    </>
  );
}

/** Schematic Selection Filter and Snap Options shown in Document Options when nothing is selected. */
function SheetControls({ space, units }: { space: Space; units: Units }) {
  const filter = space.schSelectionFilter.use();
  const snapOn = space.snapOn.use();
  const electricalOn = space.electricalGridOn.use();
  const snapDist = space.snapDistance.use();
  const allOn = isAllSchSelected(filter);
  const someOn = isAnySchSelected(filter) && !allOn;
  const allRef = useRef<HTMLInputElement>(null);
  const [distText, setDistText] = useState(length(snapDist, units));
  const [distBad, setDistBad] = useState(false);

  useEffect(() => {
    if (allRef.current) allRef.current.indeterminate = someOn;
  }, [someOn]);

  useEffect(() => {
    setDistText(length(snapDist, units));
    setDistBad(false);
  }, [snapDist, units]);

  const commitDistance = () => {
    const parsed = parseLength(distText, units);
    if (parsed === null || parsed < 0) {
      setDistBad(true);
      return;
    }
    setDistBad(false);
    space.setSnapDistance(parsed);
    setDistText(length(parsed, units));
  };

  return (
    <>
      <Fold title={t("Selection Filter")}>
        <div className="selection-filter">
          <label className="selection-filter-all">
            <input
              ref={allRef}
              type="checkbox"
              checked={allOn}
              onChange={() => space.setSchSelectionFilter(toggleAllSch(filter))}
            />
            {t("All Objects")}
          </label>
          <div className="selection-filter-grid">
            {SCH_SELECTION_CATEGORIES.map(([key, label]) => (
              <label key={key}>
                <input
                  type="checkbox"
                  checked={filter[key]}
                  onChange={() => space.setSchSelectionFilter(toggleSchCategory(filter, key))}
                />
                {label}
              </label>
            ))}
          </div>
        </div>
      </Fold>
      <Fold title={t("Snap Options")}>
        <RowView name={t("Snap Grid")}>
          <input type="checkbox" checked={snapOn} onChange={() => space.toggleSnap()} />
        </RowView>
        <RowView name={t("Electrical Grid")}>
          <input
            type="checkbox"
            checked={electricalOn}
            onChange={() => space.toggleElectricalGrid()}
          />
        </RowView>
        <RowView name={t("Snap Distance")}>
          <input
            type="text"
            value={distText}
            aria-invalid={distBad}
            onChange={(event) => {
              setDistText(event.target.value);
              setDistBad(false);
            }}
            onBlur={commitDistance}
            onKeyDown={(event) => {
              if (event.key === "Enter") commitDistance();
              if (event.key === "Escape") {
                setDistText(length(snapDist, units));
                setDistBad(false);
              }
            }}
          />
        </RowView>
      </Fold>
    </>
  );
}

/** A part of a board with a layer stack of its own, and how it is bent. */
function RegionView({ region, units }: { region: BoardRegion; units: Units }) {
  return (
    <Fold title={t("Board Region")}>
      <RowView name={t("Name")}>{region.name}</RowView>
      {region.stack !== null && <RowView name={t("Layer Stack")}>{region.stack}</RowView>}
      <RowView name={t("Type")}>{region.is_flexible ? t("Flex") : t("Rigid")}</RowView>
      {region.bends.map((bend, i) => (
        <Fragment key={i}>
          <RowView name={t("Bending Line")}>{bend.name}</RowView>
          <RowView name={t("Bending Angle")}>{`${bend.angle}\u00b0`}</RowView>
          <RowView name={t("Radius")}>{length(bend.radius, units)}</RowView>
          <RowView name={t("Affected Area Width")}>{length(bend.width, units)}</RowView>
          <RowView name={t("Fold Index")}>{bend.order}</RowView>
        </Fragment>
      ))}
    </Fold>
  );
}

interface SectionsProps {
  sections: Section[];
  space: Space;
  units: Units;
  set?: Setter;
}

function Sections({ sections, space, units, set }: SectionsProps) {
  return sections.map((section) => (
    <Fold key={section.title} title={t(section.title)}>
      {section.rows.map((row, index) => (
        <RowView key={`${index} ${row.name}`} name={rowName(section.title, row.name)}>
          {row.field && set ? (
            <ValueEditor
              row={row}
              name={rowName(section.title, row.name)}
              space={space}
              units={units}
              set={(v) => set(row.field!, v)}
            />
          ) : (
            <ValueView value={row.value} space={space} units={units} name={row.name} choices={row.field?.choices} />
          )}
          {row.remove !== null && space.editable && (
            <button
              className="remove"
              title={t("Remove {name}", { name: rowName(section.title, row.name) })}
              onClick={() => {
                const record = row.remove!;
                attempt(change(space, () => ({ type: "removeRecord", record })));
              }}
            >
              &times;
            </button>
          )}
        </RowView>
      ))}
      {section.rows.length === 0 && <p className="hint">{t("None")}</p>}
    </Fold>
  ));
}

const degrees = (value: number) => Number((((value % 360) + 360) % 360).toFixed(3));

interface ViewProps {
  value: Value;
  /** Nothing in Preferences, where values belong to no document. */
  space: Space | null;
  units: Units;
  /** Which property it is, and what its choices are called. */
  name?: string;
  choices?: [number, string][];
}

export function ValueView({ value, space, units, name = "", choices }: ViewProps) {
  switch (value.type) {
    case "text":
      return value.value;
    case "length":
      return length(value.value, units);
    case "point": {
      const [x, y] = space?.info.datum ?? [0, 0];
      return position([value.value[0] - x, value.value[1] - y], units);
    }
    case "angle":
      return `${degrees(value.value)}\u00b0`;
    case "flag":
      return value.value ? t("Yes") : t("No");
    case "color": {
      const color = `rgb(${value.value.join(" ")})`;
      return <i className="swatch" style={{ background: color }} title={color} />;
    }
    case "net":
      return (
        <button className="link" onClick={() => space && attempt(space.highlightNet(value.value))}>
          {value.value}
        </button>
      );
    case "choice": {
      const choice = choices?.find(([number]) => number === value.value);
      return choice ? choiceName(name, choice[1]) : value.value;
    }
    case "mixed":
      return "*";
  }
}

interface EditorProps {
  row: Row;
  /** What it is called on the screen. */
  name: string;
  space: Space | null;
  units: Units;
  set: (value: Value) => void;
  /** In the List panel the focused value may already be the one wanted for the other rows. */
  multiple?: boolean;
}

export function ValueEditor({ row, name, space, units, set, multiple }: EditorProps) {
  const { value, field } = row;
  if (field!.choices.length > 0) {
    const known = value.type === "choice" && field!.choices.some(([n]) => n === value.value);
    return (
      <select
        aria-label={name}
        value={value.type === "choice" ? value.value : ""}
        onChange={(event) => set({ type: "choice", value: Number(event.target.value) })}
      >
        {!known && (
          <option value={value.type === "choice" ? value.value : ""} disabled>
            {value.type === "choice" ? t("Other ({value})", { value: value.value }) : "*"}
          </option>
        )}
        {field!.choices.map(([number, text]) => (
          <option key={number} value={number}>
            {choiceName(row.name, text)}
          </option>
        ))}
      </select>
    );
  }
  switch (value.type) {
    case "flag":
      return (
        <input
          type="checkbox"
          aria-label={name}
          checked={value.value}
          onChange={(event) => set({ type: "flag", value: event.target.checked })}
        />
      );
    case "color": {
      const hex = `#${value.value.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
      return <ColorInput name={name} hex={hex} set={set} />;
    }
    case "text":
      return (
        <TextInput
          multiple={multiple}
          name={name}
          text={value.value}
          accept={(text) => set({ type: "text", value: text })}
        />
      );
    case "length":
      return (
        <TextInput
          multiple={multiple}
          name={name}
          text={length(value.value, units)}
          accept={(text) => {
            const mils = parseLength(text, units);
            if (mils === null) return false;
            set({ type: "length", value: mils });
          }}
        />
      );
    case "angle":
      return (
        <TextInput
          multiple={multiple}
          name={name}
          text={String(degrees(value.value))}
          accept={(text) => {
            const angle = parseNumber(text.replace("\u00b0", ""));
            if (Number.isNaN(angle)) return false;
            set({ type: "angle", value: angle });
          }}
        />
      );
    case "point": {
      const [x, y] = space?.info.datum ?? [0, 0];
      return (
        <TextInput
          multiple={multiple}
          name={name}
          text={position([value.value[0] - x, value.value[1] - y], units)}
          accept={(text) => {
            const at = parsePosition(text, units);
            if (at === null) return false;
            set({ type: "point", value: [at[0] + x, at[1] + y] });
          }}
        />
      );
    }
    default:
      return <ValueView value={value} space={space} units={units} />;
  }
}

/** Takes effect with Enter or when the user goes elsewhere. Esc brings the old text back. */
function TextInput(props: {
  name: string;
  text: string;
  multiple?: boolean;
  accept: (text: string) => false | void;
}) {
  const { name, text, accept } = props;
  const [typed, setTyped] = useState<string | null>(null);
  const [wrong, setWrong] = useState(false);
  // Leaving the field comes before the next drawing, so `typed` would still have what was given up (#69).
  const isGivenUp = useRef(false);
  const finish = () => {
    if (isGivenUp.current) return;
    if (typed !== null && (typed !== text || props.multiple) && accept(typed) === false) {
      setWrong(true);
      return;
    }
    setTyped(null);
    setWrong(false);
  };
  return (
    <textarea
      rows={Math.min(6, (typed ?? text).split("\n").length)}
      spellCheck={false}
      aria-label={name}
      aria-invalid={wrong}
      value={typed ?? text}
      onChange={(event) => setTyped(event.target.value)}
      onBlur={finish}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.shiftKey) {
          event.preventDefault();
          finish();
        } else if (event.key === "Escape") {
          setTyped(null);
          setWrong(false);
          isGivenUp.current = true;
          event.currentTarget.blur();
          isGivenUp.current = false;
        }
      }}
    />
  );
}

/** Pickers report every color the user passes, so this waits for the last one. */
function ColorInput(props: { name: string; hex: string; set: (value: Value) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const { name, hex, set } = props;
  useEffect(() => {
    const element = input.current!;
    element.value = hex;
    const chosen = () => {
      const number = parseInt(element.value.slice(1), 16);
      set({ type: "color", value: [number >> 16, (number >> 8) & 255, number & 255] });
    };
    // React's own `onChange` is the browser's `input` event.
    element.addEventListener("change", chosen);
    return () => element.removeEventListener("change", chosen);
  });
  return <input ref={input} type="color" aria-label={name} defaultValue={hex} />;
}

function Fold({ title, children }: { title: string; children: ReactNode }) {
  const [open, setOpen] = useState(true);
  return (
    <section>
      <h4 onClick={() => setOpen(!open)}>
        <span className="fold">{open ? "\u25be" : "\u25b8"}</span>
        {title}
      </h4>
      {open && <dl>{children}</dl>}
    </section>
  );
}

function RowView({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </div>
  );
}
