import type { DockviewPanelApi } from "dockview-react";
import { useEffect, useRef, useState } from "react";
import { api, type LayerInfo } from "./api";
import { ActiveBar } from "./ActiveBar";
import { active, attempt, documents, type OpenDocument, openPath, project, showPanel, spaceFor } from "./app";
import { run } from "./commands";
import { openAt } from "./menu";
import { contextMenu, type Entry } from "./menus";
import { childSheet } from "./paths";
import { choosePlaneNet, isPlane } from "./planes";
import { SPHERE, type Space, type Turning } from "./space";
import { moveObjects, reshape, reshapeBorder } from "./tools";
import { coordinate, length } from "./units";
import { violationsHere } from "./violations";
import { menuLabel, t } from "./language";

/** A document's tab: its design space, and for boards the layer tabs below it. */
export function DocumentView({ path, panel }: { path: string; panel: DockviewPanelApi }) {
  const document = documents.use().find((d) => d.path === path);
  const page = document?.page.use() ?? 0;
  const [space, setSpace] = useState<Space | null>(null);
  const [visible, setVisible] = useState(panel.isVisible);
  const [current, setCurrent] = useState(panel.isActive);

  useEffect(() => {
    const watching = [
      panel.onDidVisibilityChange((event) => setVisible(event.isVisible)),
      panel.onDidActiveChange((event) => setCurrent(event.isActive)),
    ];
    return () => watching.forEach((w) => w.dispose());
  }, [panel]);

  useEffect(() => {
    if (!document || document.info.pages.length === 0) return;
    let wanted = true;
    const opening = spaceFor({ path, page }, document.info).then((opened) => {
      if (wanted) setSpace(opened);
    });
    attempt(opening, document.name);
    return () => {
      wanted = false;
    };
  }, [document, path, page]);

  // Panels such as Projects can be active too, which doesn't change what is being worked on. But they can
  // choose another component of the library in front.
  useEffect(() => {
    const isInFront = current || active.value?.place.path === path;
    if (space && isInFront && visible) active.value = space;
  }, [space, current, visible, path]);

  if (document && document.info.pages.length === 0) {
    return <p className="empty">{t("This library has no components.")}</p>;
  }
  if (!space) return <p className="empty">{t("Opening")}</p>;
  return (
    <div className="document">
      {visible && <Canvas key={space.id} space={space} />}
      {space.editor === "pcb" && <LayerTabs space={space} />}
      {space.kind === "drawing" && document && <SheetTabs document={document} space={space} />}
    </div>
  );
}

/** A double-click opens properties, a child sheet or the net of an internal plane. */
async function openHere(space: Space, child: boolean) {
  if (child) {
    if (space.kind !== "schematic") return;
    const found = await space.hit(space.pointer.value);
    const hit = found.find((o) => o.kind.startsWith("Sheet Symbol") || o.kind === "Sheet Entry");
    if (!hit) return;
    const symbol = await api.sheetSymbol(space.place, hit.object);
    const path = childSheet(space.place.path, symbol.file, project.value);
    if (!path) throw new Error(t("{name} is missing", { name: symbol.file }));
    return openPath(path);
  }
  const { currentLayer } = space;
  if (isPlane(space, currentLayer)) {
    const at = space.pointer.value;
    // A component covers all of its place, and isn't on the plane.
    const [top] = await space.hit(at);
    if (!top || top.kind === "Component") return choosePlaneNet(space, currentLayer, at);
  }
  showPanel("properties");
}

/** Board Insight: a list of all that is under the pointer, to choose from. */
async function insight(space: Space, at: { x: number; y: number }) {
  const found = await space.hit(space.pointer.value);
  if (found.length === 0) return;
  const items = found.map(({ object, kind, name }) => ({
    // An ampersand would underline the letter after it.
    label: `${t(kind)} ${name}`.replaceAll("&", "+"),
    act: () => space.select([object]),
  }));
  openAt(items, at);
}

function Canvas({ space }: { space: Space }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const resume = space.pending.use()?.resume;
  useEffect(() => {
    space.onOpen = (child) => attempt(openHere(space, child));
    space.onGrab = (objects, at, keep) => attempt(moveObjects(space, objects, at, keep, true));
    space.onHandle = (object, handle, control) =>
      attempt(space.border ? reshapeBorder(space, handle, control) : reshape(space, object, handle, control));
    space.onMenu = (at) => {
      const found = violationsHere(space);
      const violations: Entry[] = found.length > 0 ? [{ label: menuLabel("V&iolations"), items: found }, "-"] : [];
      openAt([...violations, ...contextMenu(space.editor)], at);
    };
    space.onInsight = (at) => attempt(insight(space, at));
    return space.attach(canvas.current!);
  }, [space]);
  return (
    <div className="canvas">
      <canvas
        ref={canvas}
        tabIndex={0}
        onPointerDown={() => (active.value = space)}
      />
      <Measurements space={space} />
      {resume && (
        <button className="resume-placement" onClick={resume} title={t("Resume Placement")}>
          Ⅱ {t("Resume Placement")}
        </button>
      )}
      {space.editor === "pcb" && <HeadsUp space={space} />}
      {space.editor === "pcb" && <Sphere space={space} />}
      <Filter space={space} />
      <ActiveBar space={space} />
    </div>
  );
}

/** Distance and witness marks stay readable at any magnification. */
function Measurements({ space }: { space: Space }) {
  const dimensions = space.dimensions.use();
  const units = space.units.use();
  if (!dimensions.length) return null;
  return (
    <svg className="measurements" aria-label={t("Measure Distance")}>
      {dimensions.map(({ from: [x, y], to: [a, b], distance }, i) => {
        const label = length(distance, units);
        const width = 14 + 7.5 * label.length;
        const dx = a - x, dy = b - y;
        const span = Math.hypot(dx, dy);
        const angle = Math.atan2(dy, dx) * 180 / Math.PI;
        const turn = angle > 90 || angle < -90 ? angle + 180 : angle;
        return (
          <g key={i}>
            {Math.min(Math.abs(dx), Math.abs(dy)) > 16 && (
              <path className="legs" d={`M${x} ${y} H${a} V${b}`} />
            )}
            <g transform={`translate(${(x + a) / 2} ${(y + b) / 2}) rotate(${turn})`}>
              <line x1={-span / 2} x2={span / 2} />
              {[-span / 2, span / 2].map((end, j) => (
                <g key={j}>
                  <line x1={end} x2={end} y1="-7" y2="7" />
                  <circle cx={end} r="2.5" />
                </g>
              ))}
              <rect x={-width / 2} y="-24" width={width} height="19" rx="3" />
              <text textAnchor="middle" y="-10">{label}</text>
            </g>
          </g>
        );
      })}
    </svg>
  );
}

/** Altium's heads-up display: the position, how far it is from the last click, and what is there. */
function HeadsUp({ space }: { space: Space }) {
  space.pointer.use();
  const units = space.units.use();
  const hover = space.hover.use();
  const mode = space.mode.use();
  space.snapPitch.use();
  space.snapPitchY.use();
  space.snapOn.use();
  space.ctrlHeld.use();
  space.version.use();
  const at = space.displayedPointer();
  const [x, y] = space.toUser(at);
  const layer = space.layers.find((l) => l.id === space.currentLayer);
  return (
    <div className="heads-up">
      <div className="place">
        <span>x: {coordinate(x, units)}</span>
        <span>{t("dx: {length}", { length: coordinate(at[0] - space.mark[0], units) })}</span>
        <span>y: {coordinate(y, units)}</span>
        <span>{t("dy: {length}", { length: coordinate(at[1] - space.mark[1], units) })}</span>
      </div>
      <div>{layer?.name}</div>
      {mode && <div>{mode}</div>}
      {hover.slice(0, 3).map((o) => (
        <div key={o.object} className="found">
          {t(o.kind)} {o.net && o.kind !== "Pad" ? "" : o.name} {o.net && `(${o.net})`}
        </div>
      ))}
    </div>
  );
}

/** Altium's directional sphere. Its dot turns a board freely, its arrows one way, and its ring around. */
function Sphere({ space }: { space: Space }) {
  const sphere = space.sphere.use();
  if (!sphere) return null;
  const { dot, arrow, ring, edge } = SPHERE;
  const look = (turning: Turning) => (turning === sphere.turning ? "chosen" : "");
  const head = `M${dot + 6} -4 H${arrow - 14} V-10 L${arrow} 0 L${arrow - 14} 10 V4 H${dot + 6} Z`;
  const arrows = (angles: number[]) =>
    angles.map((angle) => <path key={angle} d={head} transform={`rotate(${angle})`} />);
  return (
    <svg
      className="sphere"
      style={{ left: sphere.x - edge, top: sphere.y - edge }}
      width={2 * edge}
      height={2 * edge}
      viewBox={`${-edge} ${-edge} ${2 * edge} ${2 * edge}`}
    >
      <circle r={edge - 1} />
      <circle className={`ring ${look("around")}`} r={(ring + edge) / 2} />
      <g className={look("across")}>{arrows([0, 180])}</g>
      <g className={look("up")}>{arrows([90, 270])}</g>
      <circle className={`dot ${look("free")}`} r={dot - 4} />
    </svg>
  );
}

function Filter({ space }: { space: Space }) {
  const highlight = space.highlight.use();
  if (!highlight) return null;
  return (
    <button className="filter" onClick={() => space.setHighlight(null)} title="Shift+C">
      {highlight.name} &times;
    </button>
  );
}

const css = ([r, g, b]: LayerInfo["color"]) => `rgb(${r} ${g} ${b})`;

/** The sheets of a drawing, like the tabs for the layers of a board. */
function SheetTabs({ document, space }: { document: OpenDocument; space: Space }) {
  const page = document.page.use();
  return (
    <div className="layer-tabs" role="tablist" aria-label={t("Sheets")}>
      {document.info.pages.map((_, i) => (
        <button key={i} role="tab" aria-selected={i === page} onClick={() => (document.page.value = i)}>
          {t("Sheet {number}", { number: i + 1 })}
        </button>
      ))}
      {space.editable && (
        <button title={t("Add New Sheet")} aria-label={t("Add New Sheet")} onClick={() => run("draft.addSheet")}>
          +
        </button>
      )}
    </div>
  );
}

function LayerTabs({ space }: { space: Space }) {
  space.version.use();
  return (
    <div className="layer-tabs" role="tablist">
      {space.tabLayers().map((layer) => (
        <button
          key={layer.id}
          role="tab"
          aria-selected={layer.id === space.currentLayer}
          title={t("Ctrl and a click highlights the layer, and with Shift several")}
          // Not as a click, because on macOS Ctrl makes that a click with the right button.
          onPointerDown={(event) => {
            if (event.button !== 0 || !(event.ctrlKey || event.metaKey)) return;
            space.highlightLayer(layer.id, event.shiftKey);
          }}
          onClick={(event) => {
            if (!event.ctrlKey && !event.metaKey) space.setLayer(layer.id);
          }}
          onDoubleClick={() => showPanel("layers")}
        >
          <i style={{ background: css(layer.color) }} />
          {layer.name}
        </button>
      ))}
    </div>
  );
}
