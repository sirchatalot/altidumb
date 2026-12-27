import { useState, type ReactNode } from "react";
import type { Point, Section, Value } from "../api";
import { active, attempt } from "../app";
import type { Space } from "../space";
import { length, position, type Units } from "../units";

export function PropertiesPanel() {
  const space = active.use();
  if (!space) return <p className="panel empty">Nothing selected</p>;
  return <Properties space={space} />;
}

function Properties({ space }: { space: Space }) {
  const selection = space.selection.use();
  const units = space.units.use();
  space.version.use();
  if (!selection) return <PageProperties space={space} units={units} />;
  const count = space.selectedObjects.length;
  if (count > 1) {
    const kinds = new Map<string, number>();
    for (const { kind } of selection.objects) kinds.set(kind, (kinds.get(kind) ?? 0) + 1);
    return (
      <div className="panel properties">
        <h3>{count} objects selected</h3>
        <Fold title="Selection">
          {[...kinds].map(([kind, number]) => (
            <Row key={kind} name={kind}>
              {number}
            </Row>
          ))}
        </Fold>
      </div>
    );
  }
  return (
    <div className="panel properties">
      <h3>{selection.objects[0]?.kind}</h3>
      {selection.sections.map((section) => (
        <SectionView key={section.title} section={section} space={space} units={units} />
      ))}
    </div>
  );
}

/** What Altium shows when nothing is selected. */
function PageProperties({ space, units }: { space: Space; units: Units }) {
  const { area, components, nets } = space.info;
  const size: Point = [area[2] - area[0], area[3] - area[1]];
  return (
    <div className="panel properties">
      <h3>{space.kind === "board" ? "Board" : "Document Options"}</h3>
      <Fold title="General">
        <Row name="Units">{units === "mm" ? "mm" : "mils"}</Row>
        <Row name="Visible Grid">{space.gridShown ? "Shown" : "Hidden"}</Row>
        {space.kind === "schematic" && <Row name="Sheet Size">{position(size, units)}</Row>}
        {components.length > 0 && <Row name="Components">{components.length}</Row>}
        {nets.length > 0 && <Row name="Nets">{nets.length}</Row>}
      </Fold>
      <p className="hint">Nothing selected</p>
    </div>
  );
}

function SectionView({ section, space, units }: { section: Section; space: Space; units: Units }) {
  return (
    <Fold title={section.title}>
      {section.rows.map((row, index) => (
        <Row key={index} name={row.name}>
          <ValueView value={row.value} space={space} units={units} />
        </Row>
      ))}
    </Fold>
  );
}

function ValueView({ value, space, units }: { value: Value; space: Space; units: Units }) {
  switch (value.type) {
    case "text":
      return value.value;
    case "length":
      return length(value.value, units);
    case "point": {
      const [x, y] = space.info.datum;
      return position([value.value[0] - x, value.value[1] - y], units);
    }
    case "angle":
      return `${Number((((value.value % 360) + 360) % 360).toFixed(3))}\u00b0`;
    case "flag":
      return value.value ? "Yes" : "No";
    case "color": {
      const color = `rgb(${value.value.join(" ")})`;
      return <i className="swatch" style={{ background: color }} title={color} />;
    }
    case "net":
      return (
        <button className="link" onClick={() => attempt(space.highlightNet(value.value))}>
          {value.value}
        </button>
      );
  }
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

function Row({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </div>
  );
}
