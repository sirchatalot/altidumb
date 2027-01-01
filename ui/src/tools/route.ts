// Routing: tracks, differential pairs, and bends that make tracks longer.

import {
  api,
  type Conflicts,
  type Edit,
  type ItemKind,
  type PairEnd,
  type PairRequest,
  type Point,
  type RouteRequest,
  type TuneRequest,
  type ViaSize,
} from "../api";
import { attempt, change, showPanel, step } from "../app";
import { askForText } from "../dialogs";
import { corner, type Corner, CORNERS, distance, joined } from "../geometry";
import { isPlane } from "../planes";
import { set as setPreferences, settings } from "../settings";
import { play } from "../sounds";
import { type Space } from "../space";
import { chosenSizes } from "../routing";
import { length, parseLength, parseNumber } from "../units";
import { chooseKeepoutLayer, fieldsOf, nameOf, placing, showPending } from "./items";
import { live } from "./live";
import { t } from "../language";

export const netAt = async (space: Space, at: Point) =>
  (await space.hit(at)).find((o) => o.net)?.net ?? null;

/** Puts the next objects of a kind on the net of what is at a point, as Altium does. */
async function takeNet(space: Space, kind: ItemKind, at: Point) {
  const net = await netAt(space, at);
  const fields = fieldsOf(space, kind);
  if (net) fields.set("Net", { type: "text", value: net });
  else fields.delete("Net");
}

/** Places a track with each click, starting where the last one ended. */
export async function placeTracks(space: Space, keepout = false) {
  const going = space.startTool();
  const what = keepout ? "keepout track" : "track";
  if (keepout) chooseKeepoutLayer(space);
  let mode: Corner = "45";
  let late = false;
  while (going()) {
    let last: Point | null = null;
    for (;;) {
      const from: Point | null = last;
      const path = (at: Point) => (from ? [from, ...corner(from, at, mode, late), at] : []);
      const at = await space.choose(from ? t("Place {what}", { what: nameOf(what) }) : t("Place {what}: Start", { what: nameOf(what) }), {
        snap: true,
        preview: (at) => joined(path(at)),
        keys: {
          Space: () => (late = !late),
          "Shift+Space": () => (mode = CORNERS[(CORNERS.indexOf(mode) + 1) % CORNERS.length]),
          Tab: () => {
            showPanel("properties");
            attempt(showPending(space, what, () => {}));
          },
        },
      });
      if (!at) break;
      // On an internal plane, lines are gaps and belong to no net.
      if (isPlane(space, space.currentLayer)) fieldsOf(space, "track").delete("Net");
      else if (!from && !keepout && space.kind === "board") await takeNet(space, "track", at);
      for (const points of joined(path(at))) {
        if (distance(...points) === 0) continue;
        const placed = placing(space, what, points);
        await change(space, () => placed, false);
      }
      last = at;
    }
    if (last === null) break;
  }
  if (going()) space.stopTool();
}

export const CONFLICTS: Record<Conflicts, string> = {
  ignore: t("Ignore Obstacles"),
  walkAround: t("Walkaround Obstacles"),
  push: t("Push Obstacles"),
  hugAndPush: t("HugNPush Obstacles"),
  stop: t("Stop At First Obstacle"),
};

export const MODES = Object.keys(CONFLICTS) as Conflicts[];

export function signalLayers(space: Space): number[] {
  return space.info.layers
    .filter((l) => l.group === "signal")
    .map((l) => l.id)
    .sort((a, b) => a - b);
}

/** Layer-switching keys during interactive routing: `*`, `+`/`-` (signal layers only, #49), and `Num1`..`Num9` (#50). */
function routingLayerKeys(
  space: Space,
  startLayer: number,
  signals: number[],
  again: (act: () => void) => () => void,
): Record<string, () => void> {
  const keys: Record<string, () => void> = {
    "*": again(() => {
      if (space.currentLayer !== startLayer) space.setLayer(startLayer);
      else if (signals.length > 1) space.stepLayer(1, true);
    }),
    "+": again(() => {
      if (signals.length > 1) space.stepLayer(1, true);
    }),
    "-": again(() => {
      if (signals.length > 1) space.stepLayer(-1, true);
    }),
  };
  for (let i = 1; i <= 9; i++) {
    keys[`Num${i}`] = again(() => {
      const target = signals[i - 1];
      if (target !== undefined) space.setLayer(target);
    });
  }
  return keys;
}

/** Routes connections: each click fixes the track up to there, and goes on from its end. */
export async function routeTracks(space: Space) {
  const going = space.startTool();
  const signals = signalLayers(space);
  while (going()) {
    const begin = t("Interactive Routing: choose where to start");
    const start = await space.choose(begin, { snap: true, electrical: true });
    if (!start) break;
    play("start");
    const { net, layers, width } = await api.routeStart(space.place, start);
    if (!signals.includes(space.currentLayer)) space.setLayer(signals[0]);
    // A pad on one side can only be left on that side.
    if (layers.length > 0 && !layers.includes(space.currentLayer)) space.setLayer(layers[0]);
    const show = async () => {
      if (net) await space.highlightNet(net);
    };
    await show();
    const picked = settings.value.pickUpWidth ? width : null;
    await routeFrom(space, going, start, net, picked, signals.length > 1, show);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

/** The corners of the last route, which the next one starts with. */
let routeCorners: Corner = "45";
/** Whether clearance boundaries are shown while routing (toggled with Ctrl+W). */
let showBoundaries = false;

/** Altium's words for them. */
const CORNER_NAMES: Record<Corner, string> = {
  "45": t("Track 45"),
  "90": t("Track 90"),
  any: t("Any Angle"),
};

/** Routes one connection from its start until it meets its net, or the user ends it. */
async function routeFrom(
  space: Space,
  going: () => boolean,
  start: Point,
  net: string | null,
  /** The width of the track it starts from, if it goes on with that. */
  picked: number | null,
  hasLayers: boolean,
  show: () => Promise<void>,
) {
  let from = start;
  /** The pieces that are there already. */
  const earlier: { from: Point; layer: number; corners: Point[] }[] = [];
  let note = "";
  let customVia: ViaSize | null = null;
  while (going()) {
    // Going to another layer, with * or in any other way, ends this piece with a via.
    const { currentLayer: layer } = space;
    const sizes = await api.routeSizes(space.place, net, layer);
    if (!sizes) return;
    const [least, most] = sizes.limits;
    let width =
      picked === null ? sizes.width : Math.max(least ?? 0, Math.min(most ?? Infinity, picked));
    const signals = signalLayers(space);
    const goesOn = () => space.currentLayer !== layer && signals.includes(space.currentLayer);
    let slantedFirst = false;
    let back = false;
    let changed = false;
    const request = (to: Point): RouteRequest => ({
      from,
      to,
      layer,
      net,
      width,
      conflicts: settings.value.conflicts,
      slantedFirst,
      corners: routeCorners,
      via: goesOn() ? customVia ?? sizes.via : null,
      replaces: settings.value.removeLoops ? earlier.flatMap((piece) => piece.corners) : null,
      boundaries: showBoundaries,
    });
    const prompt = () => {
      const ending = goesOn() ? t(", ending with a via") : "";
      const keys = t("Shift+R changes the mode, * the layer");
      const clearance = showBoundaries ? `, ${t("Clearance Boundaries")}` : "";
      space.mode.value = `${CORNER_NAMES[routeCorners]}, ${CONFLICTS[settings.value.conflicts]}${clearance}`;
      return t("Interactive Routing {net}: {mode}{ending}{note} ({keys})", { net: net ?? t("No Net"), mode: CONFLICTS[settings.value.conflicts], ending, note, keys });
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
      space.prompt.value = prompt();
    };
    const edit = (to: Point): Edit => ({ type: "route", request: request(to) });
    const to = await live(space, prompt(), from, edit, {
      hide: [],
      electrical: true,
      keys: {
        Tab: () => {
          if (!space.routing.value) {
            space.routing.value = {
              width, via: customVia ?? sizes.via, sizes, conflicts: settings.value.conflicts,
              resume: (options) => {
                space.routing.value = null;
                if (!options) return;
                const chosen = chosenSizes({ width, via: customVia ?? sizes.via }, options);
                width = options.width;
                picked = chosen.width ?? picked;
                customVia = chosen.via ?? customVia;
                setPreferences({ conflicts: options.conflicts });
                changed = true;
                space.prompt.value = prompt();
                space.redraw();
              },
            };
          }
          showPanel("properties");
        },
        Space: again(() => (slantedFirst = !slantedFirst)),
        "Shift+R": again(() => {
          const { conflicts } = settings.value;
          setPreferences({ conflicts: MODES[(MODES.indexOf(conflicts) + 1) % MODES.length] });
        }),
        "Ctrl+W": again(() => (showBoundaries = !showBoundaries)),
        ...routingLayerKeys(space, layer, hasLayers ? signals : [layer], again),
        // Altium also has rounded ones.
        "Shift+Space": again(() => {
          routeCorners = CORNERS[(CORNERS.indexOf(routeCorners) + 1) % CORNERS.length];
        }),
        Backspace: () => {
          back = true;
          space.cancelPick();
        },
      },
      layerChanged: () => {
        changed = true;
        space.prompt.value = prompt();
      },
      changed: () => {
        const now = changed;
        changed = false;
        return now;
      },
    });
    if (back) {
      const last = earlier.pop();
      if (!last) return;
      play("back");
      await step(true);
      from = last.from;
      space.setLayer(last.layer);
      await show();
      continue;
    }
    if (!to) return;
    const wanted = request(to);
    const target = await api.routeStart(space.place, to);
    const route = await api.route(space.place, wanted);
    const end = route.points.at(-1);
    if (!end || route.points.length < 2) {
      play("refused");
      continue;
    }
    await change(space, () => ({ type: "route", request: wanted }), false);
    const isDone = !route.via && route.reached && net !== null && target.net === net;
    play(route.via ? "via" : isDone ? "done" : "corner");
    await show();
    earlier.push({ from, layer, corners: route.points.slice(1) });
    from = end;
    // Without room for the via, it goes on where it was.
    note = wanted.via && !route.via ? t(", no room for the via there") : "";
    if (!route.via) space.setLayer(layer);
    if (route.via) continue;
    // Done where it meets something of its own net.
    if (isDone) return;
  }
}

/** Routes both nets of a differential pair, as `routeTracks` does with one. */
export async function routePairs(space: Space) {
  const going = space.startTool();
  const signals = signalLayers(space);
  let note = "";
  while (going()) {
    const begin = t("Interactive Differential Pair Routing: choose either net of a pair{note}", { note });
    note = "";
    const start = await space.choose(begin, { snap: true, electrical: true });
    if (!start) break;
    const [{ net, layers }, pairs] = await Promise.all([
      api.routeStart(space.place, start),
      api.pairs(space.place),
    ]);
    const same = (name: string) => name.toLowerCase() === net?.toLowerCase();
    const pair = pairs.find((p) => same(p.positive) || same(p.negative));
    if (!net || !pair) {
      note = net ? t(" ({net} isn't in a pair)", { net }) : t(" (there is no net there)");
      continue;
    }
    if (!signals.includes(space.currentLayer)) space.setLayer(signals[0]);
    if (layers.length > 0 && !layers.includes(space.currentLayer)) space.setLayer(layers[0]);
    const show = async () => {
      const nets = await Promise.all(
        [pair.positive, pair.negative].map((name) => api.netObjects(space.place, name)),
      );
      space.setHighlight({ name: pair.name, objects: nets.flat() });
    };
    await show();
    await routePairFrom(space, going, start, net, pair.name, show);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

/** How bends look, which the next ones start with. */
const bends = { amplitude: 50, space: 20, miter: 0.5, singleSide: false, flipped: false };

/** Route, Interactive Length Tuning: puts bends into a track, along the way the pointer goes. */
export async function tuneLength(space: Space) {
  const going = space.startTool();
  const title = t("Interactive Length Tuning");
  let note = "";
  while (going()) {
    const from = await space.choose(t("Interactive Length Tuning: choose a track{note}", { note }));
    if (!from) break;
    note = t(" (there is none that can have bends)");
    const object = await space.objectAt(from);
    if (object === null) continue;
    let target: number | null = null;
    const request = (to: Point): TuneRequest => ({ object, from, to, ...bends, target });
    const start = await api.tune(space.place, request(from));
    if (!start) continue;
    note = "";
    const { net, before } = start;
    const rule = (await api.netLengths(space.place)).find((l) => l.net === net);
    if (rule?.most && rule.most > before) target = rule.most;
    await space.highlightNet(net);

    let now = before;
    let latest = 0;
    let changed = false;
    let problem = "";
    const prompt = () => {
      const units = space.units.value;
      const wanted = target === null ? "" : t(" of {target}", { target: length(target, units) });
      const grown = `, ${length(now - before, units)} longer`;
      const why = problem && now === before ? `: ${problem}` : "";
      return `${title} ${net}: ${length(now, units)}${wanted}${grown}${why}`;
    };
    const show = () => {
      space.prompt.value = prompt();
    };
    const measure = async (at: Point) => {
      const own = ++latest;
      const tuned = await api.tune(space.place, request(at));
      if (own !== latest || !going()) return;
      now = tuned?.length ?? before;
      show();
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
    };
    const ask = async () => {
      const units = space.units.value;
      const texts = await askForText(title, [
        {
          label: t("Target Length"),
          text: target === null ? "" : length(target, units),
          optional: true,
        },
        { label: t("Max Amplitude"), text: length(bends.amplitude, units) },
        { label: t("Space"), text: length(bends.space, units) },
        { label: t("Miter (%)"), text: String(Math.round(bends.miter * 100)) },
      ]);
      if (!texts) return;
      const [wanted, amplitude, gap] = texts.map((text) => parseLength(text, units));
      const miter = parseNumber(texts[3]);
      target = wanted;
      if (amplitude && amplitude > 0) bends.amplitude = amplitude;
      if (gap && gap > 0) bends.space = gap;
      if (miter >= 0 && miter <= 100) bends.miter = miter / 100;
      changed = true;
      space.redraw();
    };
    const grow = (key: "amplitude" | "space", by: number) =>
      again(() => (bends[key] = Math.max(5, bends[key] + by)));
    const cut = (by: number) =>
      again(() => (bends.miter = Math.min(1, Math.max(0, bends.miter + by))));
    const edit = (to: Point): Edit => {
      void attempt(measure(to));
      return { type: "tune", request: request(to) };
    };
    const to = await live(space, prompt(), from, edit, {
      hide: [],
      failed: (why) => {
        problem = why ?? "";
        show();
      },
      keys: {
        ",": grow("amplitude", -5),
        ".": grow("amplitude", 5),
        "1": cut(-0.1),
        "2": cut(0.1),
        "3": grow("space", -1),
        "4": grow("space", 1),
        // Altium's documentation names no keys for these two.
        S: again(() => (bends.singleSide = !bends.singleSide)),
        Y: again(() => (bends.flipped = !bends.flipped)),
        Tab: () => void attempt(ask()),
      },
      changed: () => {
        const was = changed;
        changed = false;
        return was;
      },
    });
    latest++;
    if (to && going()) await change(space, () => ({ type: "tune", request: request(to) }), false);
    space.setHighlight(null);
  }
  if (going()) space.stopTool();
}

async function routePairFrom(
  space: Space,
  going: () => boolean,
  start: Point,
  net: string,
  name: string,
  show: () => Promise<void>,
) {
  type Piece = { goesOn: PairEnd | null; from: Point; layer: number; corners: [Point[], Point[]] };
  const earlier: Piece[] = [];
  let from = start;
  let goesOn: PairEnd | null = null;
  // Pushing others away with two tracks isn't possible yet.
  const usual: Conflicts[] = ["walkAround", "stop", "ignore"];
  let mode: Conflicts = "walkAround";
  let customWidth: number | null = null;
  let customGap: number | null = null;
  let customVia: ViaSize | null = null;
  while (going()) {
    const { currentLayer: layer } = space;
    const signals = signalLayers(space);
    const sizes = await api.routeSizes(space.place, net, layer);
    const changesLayer = () => space.currentLayer !== layer && signals.includes(space.currentLayer);
    let slantedFirst = false;
    let changed = false;
    let back = false;
    let problem = "";
    const request = (to: Point): PairRequest => ({
      net,
      from,
      to,
      layer,
      conflicts: mode,
      slantedFirst,
      via: changesLayer(),
      goesOn,
      replaces: settings.value.removeLoops
        ? [
            earlier.flatMap((piece) => piece.corners[0]),
            earlier.flatMap((piece) => piece.corners[1]),
          ]
        : null,
      boundaries: showBoundaries,
      ...(customWidth !== null ? { width: customWidth } : {}),
      ...(customGap !== null ? { gap: customGap } : {}),
      ...(customVia !== null ? { viaSize: customVia } : {}),
    });
    const prompt = () => {
      const ending = changesLayer() ? t(", ending with vias") : "";
      const why = problem ? `: ${problem}` : "";
      const clearance = showBoundaries ? `, ${t("Clearance Boundaries")}` : "";
      space.mode.value = `${CONFLICTS[mode]}${clearance}`;
      return t("Interactive Differential Pair Routing {name}: {mode}{ending}{why}", { name, mode: CONFLICTS[mode], ending, why });
    };
    const again = (act: () => void) => () => {
      act();
      changed = true;
      space.prompt.value = prompt();
    };
    const to = await live(space, prompt(), from, (at) => ({ type: "routePair", request: request(at) }), {
      hide: [],
      electrical: true,
      failed: (why) => {
        problem = why ?? "";
        space.prompt.value = prompt();
      },
      keys: {
        Tab: () => {
          if (!space.routing.value && sizes) {
            const currentWidth = customWidth ?? sizes.width;
            const currentGap = customGap ?? sizes.width;
            const currentVia = customVia ?? sizes.via;
            space.routing.value = {
              isPair: true,
              width: currentWidth,
              gap: currentGap,
              via: currentVia,
              sizes,
              conflicts: mode,
              resume: (options) => {
                space.routing.value = null;
                if (!options) return;
                if (options.width !== currentWidth) customWidth = options.width;
                if (options.gap !== undefined && options.gap !== currentGap) customGap = options.gap;
                if (
                  options.via.diameter !== currentVia.diameter ||
                  options.via.hole !== currentVia.hole
                ) {
                  customVia = options.via;
                }
                mode = options.conflicts;
                changed = true;
                space.prompt.value = prompt();
                space.redraw();
              },
            };
          }
          showPanel("properties");
        },
        Space: again(() => (slantedFirst = !slantedFirst)),
        "Shift+R": again(() => (mode = usual[(usual.indexOf(mode) + 1) % usual.length])),
        "Ctrl+W": again(() => (showBoundaries = !showBoundaries)),
        ...routingLayerKeys(space, layer, signals, again),
        "Shift+Space": () => {},
        Backspace: () => {
          back = true;
          space.cancelPick();
        },
      },
      layerChanged: () => {
        changed = true;
        space.prompt.value = prompt();
      },
      changed: () => {
        const now = changed;
        changed = false;
        return now;
      },
    });
    if (back) {
      const last = earlier.pop();
      if (!last) return;
      await step(true);
      ({ goesOn, from } = last);
      space.setLayer(last.layer);
      await show();
      continue;
    }
    if (!to) return;
    const wanted = request(to);
    const route = await api.routePair(space.place, wanted);
    // There is no way to there, which the status bar has said already.
    if (route.problem || !route.end) continue;
    await change(space, () => ({ type: "routePair", request: wanted }), false);
    await show();
    const [positive, negative] = route.lines;
    earlier.push({ goesOn, from, layer, corners: [positive.slice(1), negative.slice(1)] });
    goesOn = route.end;
    from = to;
    if (!route.via) space.setLayer(layer);
    if (route.reached) return;
  }
}
