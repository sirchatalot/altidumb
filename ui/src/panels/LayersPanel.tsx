import type { LayerInfo } from "../api";
import { active } from "../app";
import type { SingleLayer, Space } from "../space";
import { t } from "../language";

const GROUPS: [string, (layer: LayerInfo) => boolean][] = [
  [t("Signal And Plane Layers"), (l) => l.group === "signal" || l.group === "plane"],
  [t("Component Layer Pairs"), (l) => l.group === "componentPair"],
  [t("Mechanical Layers"), (l) => l.group === "mechanical"],
  [t("Other Layers"), (l) => l.group === "other" || l.group === "labels"],
];

const MODES: Record<SingleLayer, string> = {
  off: t("Not In Single Layer Mode"),
  gray: t("Gray Scale Other Layers"),
  mono: t("Monochrome Other Layers"),
  hide: t("Hide Other Layers"),
};

/** Altium's View Configuration panel: which layers show, and which one is current. */
export function LayersPanel() {
  const space = active.use();
  if (space?.editor !== "pcb") {
    return <p className="panel empty">{t("Open a board or footprint to see its layers")}</p>;
  }
  return <Layers space={space} />;
}

function Layers({ space }: { space: Space }) {
  space.version.use();
  const next = () => {
    space.nextSingleLayer();
  };
  return (
    <div className="panel layers">
      <button className="wide" onClick={next} title="Shift+S">
        {MODES[space.singleLayer]}
      </button>
      {GROUPS.map(([title, belongs]) => {
        // The label layers of the two sides count as one.
        const layers = space.layers.filter((l) => belongs(l) && l.id !== 84).reverse();
        if (layers.length === 0) return null;
        const all = layers.every((l) => l.shown);
        return (
          <section key={title}>
            <h4>
              <input
                type="checkbox"
                aria-label={title}
                checked={all}
                ref={(box) => {
                  if (box) box.indeterminate = !all && layers.some((l) => l.shown);
                }}
                onChange={() => space.showLayers(ids(layers), !all)}
              />
              {title}
            </h4>
            {layers.map((layer) => (
              <LayerRow key={layer.id} layer={layer} space={space} />
            ))}
          </section>
        );
      })}
    </div>
  );
}

const ids = (layers: LayerInfo[]) => layers.flatMap((l) => (l.id === 83 ? [83, 84] : [l.id]));

function LayerRow({ layer, space }: { layer: LayerInfo; space: Space }) {
  // Holes, labels and the board area can't be worked on.
  const real = layer.id > 0 && ![81, 82, 83].includes(layer.id);
  const current = layer.id === space.currentLayer;
  return (
    <div className={`row${current ? " current" : ""}${layer.used ? "" : " unused"}`}>
      <input
        type="checkbox"
        aria-label={layer.name}
        checked={layer.shown}
        onChange={() => space.showLayers(ids([layer]), !layer.shown)}
      />
      <i className="swatch" style={{ background: `rgb(${layer.color.join(" ")})` }} />
      <span onClick={() => real && space.setLayer(layer.id)}>{layer.name}</span>
    </div>
  );
}
