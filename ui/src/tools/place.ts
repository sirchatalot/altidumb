// Placing things that need one click: pins, texts, pads, vias, parts, models.

import {
  api,
  type Edit,
  type ItemKind,
  type Motion,
  type Place,
  type Point,
  type SheetPort,
  type Stance,
  type Value,
} from "../api";
import { attempt, change, showPanel } from "../app";
import { increment } from "../geometry";
import { settings } from "../settings";
import { type Space } from "../space";
import { placePath } from "./draw";
import {
  ELECTRICAL,
  fieldsOf,
  float,
  NAMES,
  placing,
  showPending,
  showPendingPart,
  textOf,
  type Turn,
} from "./items";
import { netAt } from "./route";
import { t } from "../language";

export async function placePin(space: Space) {
  const going = space.startTool();
  const fields = fieldsOf(space, "pin");
  const numbers = space.info.pins.map(Number).filter(Number.isFinite);
  const next = String(Math.max(0, ...numbers) + 1);
  fields.set("Designator", { type: "text", value: next });
  fields.set("Name", { type: "text", value: next });
  // Held by the end that wires connect to.
  const from = (): Point => {
    const length = fields.get("PinLength");
    return [length?.type === "length" ? length.value : 300, 0];
  };
  // The next pin is turned like the last.
  const turns: Turn[] = [];
  while (going()) {
    const edit = (motions: Motion[]) => placing(space, "pin", [[0, 0]], motions);
    const placed = await float(space, { prompt: t("Place Pin"), from, edit, kind: "pin", turns });
    if (!placed) break;
    const { autoIncrement, secondaryIncrement } = settings.value;
    for (const [key, step] of [["Designator", autoIncrement], ["Name", secondaryIncrement]] as const) {
      fields.set(key, { type: "text", value: increment(textOf(fields.get(key)), step) });
    }
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Places objects that have just a position, until the user cancels. */
async function placeSingle(space: Space, kind: ItemKind, next: () => void = () => {}) {
  const going = space.startTool();
  const turns: Turn[] = [];
  while (going()) {
    const edit = (motions: Motion[]) => placing(space, kind, [[0, 0]], motions);
    const from = (): Point => [0, 0];
    const prompt = t("Place {what}", { what: NAMES[kind] });
    const electrical = ELECTRICAL.has(kind);
    const placed = await float(space, { prompt, from, edit, kind, turns, electrical });
    if (!placed) break;
    if (space.kind === "board" && (kind === "via" || kind === "pad")) await joinNet(space, placed);
    // What can't be placed here can be placed elsewhere, so the command goes on.
    await attempt(change(space, () => placed, false).then(next));
  }
  if (going()) space.stopTool();
}

/** Puts a via or pad on the net of what it was placed on, unless the user chose one. */
async function joinNet(space: Space, placed: Edit) {
  if (placed.type !== "place" || placed.item.fields?.some(([key]) => key === "Net")) return;
  const move = placed.item.motions?.at(-1);
  const net = await netAt(space, move?.type === "move" ? move.by : [0, 0]);
  const fields = (placed.item.fields ??= []);
  if (net) fields.push(["Net", { type: "text", value: net }]);
}

export const placeText = (space: Space) => placeSingle(space, "text");

export const placeVia = (space: Space) => placeSingle(space, "via");

export const placeString = (space: Space) => placeSingle(space, "pcbText");

export function placePad(space: Space) {
  const fields = fieldsOf(space, "pad");
  const numbers = space.info.pins.map(Number).filter(Number.isFinite);
  fields.set("Designator", { type: "text", value: String(Math.max(0, ...numbers) + 1) });
  return placeSingle(space, "pad", () => {
    const value = increment(textOf(fields.get("Designator")), settings.value.autoIncrement);
    fields.set("Designator", { type: "text", value });
  });
}

export const placeSimple = (kind: ItemKind) => (space: Space) => placeSingle(space, kind);

/** Net labels that end in a number count up, as in Altium. */
export function placeNetLabel(space: Space) {
  const fields = fieldsOf(space, "netLabel");
  if (!fields.has("Text")) fields.set("Text", { type: "text", value: "NetLabel1" });
  return placeSingle(space, "netLabel", () => {
    fields.set("Text", { type: "text", value: increment(textOf(fields.get("Text")), settings.value.autoIncrement) });
  });
}

/** Places entries of what is clicked on: a sheet symbol, or a harness connector. */
export const placeEntry = (kind: "sheetEntry" | "harnessEntry") => async (space: Space) => {
  const going = space.startTool();
  const on = kind === "sheetEntry" ? t("a sheet symbol") : t("a harness connector");
  const own = fieldsOf(space, kind);
  if (!own.has("Name")) own.set("Name", { type: "text", value: "Entry1" });
  while (going()) {
    const at = await space.choose(t("Place {what}: click on {on}", { what: NAMES[kind], on }), {
      snap: true,
      keys: {
        Tab: () => {
          showPanel("properties");
          attempt(showPending(space, kind, () => {}));
        },
      },
    });
    if (!at) break;
    const placed = placing(space, kind, [at]);
    let isPlaced = true;
    await change(space, () => placed, false).catch((error) => {
      isPlaced = false;
      return attempt(Promise.reject(error));
    });
    // Names that end in a number count up.
    const fields = fieldsOf(space, kind);
    const name = textOf(fields.get("Name"));
    if (isPlaced && name) fields.set("Name", { type: "text", value: increment(name, settings.value.autoIncrement) });
  }
  if (going()) space.stopTool();
};

/** Places the parts of a component that was chosen from a library, one after another. */
export async function placePart(space: Space, place: Place, parts: number) {
  await api.choosePart(place);
  const going = space.startTool();
  const turns: Turn[] = [];
  const fields = new Map<string, Value>();
  let part = 1;
  while (going()) {
    const now = part;
    const edit = (motions: Motion[]): Edit => ({
      type: "placePart",
      part: now,
      motions,
      fields: [...fields],
    });
    const prompt =
      parts > 1
        ? t("Place Part {now} of {parts}: Tab edits properties, Space rotates", { now, parts })
        : t("Place Part: Tab edits properties, Space rotates");
    const placed = await float(space, {
      prompt,
      from: () => [0, 0],
      edit,
      turns,
      onTab: (changed) => attempt(showPendingPart(space, edit, fields, changed)),
    });
    if (!placed) break;
    await change(space, () => placed, false);
    const chosenPart = fields.get("CurrentPartId");
    const placedPart = chosenPart?.type === "choice" ? chosenPart.value : now;
    fields.delete("CurrentPartId");
    const designator = textOf(fields.get("Designator"));
    if (designator && (parts <= 1 || placedPart >= parts)) {
      fields.set("Designator", {
        type: "text",
        value: increment(designator, settings.value.autoIncrement),
      });
    }
    part = (placedPart % parts) + 1;
  }
  if (going()) space.stopTool();
}

/** Places a footprint from a library as components, one after another. */
export async function placeComponent(
  space: Space,
  { library, name }: { library: string; name: string },
  designator: string,
  comment: string,
) {
  await api.chooseFootprint(library, name);
  const going = space.startTool();
  const turns: Turn[] = [];
  let next = designator;
  while (going()) {
    const now = next;
    const edit = (motions: Motion[], side: boolean): Edit => {
      return { type: "placeComponent", designator: now, comment, motions, side };
    };
    const prompt = t("Place Component {now}: Space rotates, L flips to the other side", { now });
    const from = (): Point => [0, 0];
    const placed = await float(space, { prompt, from, edit, turns, sides: true, solid: true });
    if (!placed) break;
    await change(space, () => placed, false);
    next = increment(now, settings.value.autoIncrement);
    // What was turned over once isn't turned over again.
    turns.length = 0;
  }
  if (going()) space.stopTool();
}

/** Places the symbol of another sheet, once. */
export async function placeSheetSymbol(space: Space, file: string, name: string, ports: SheetPort[]) {
  const going = space.startTool();
  const from = (): Point => [0, 0];
  const edit = (motions: Motion[]): Edit => ({ type: "placeSheetSymbol", file, name, ports, motions });
  const placed = await float(space, { prompt: t("Place Sheet Symbol"), from, edit, solid: true });
  if (placed) await change(space, () => placed);
  if (going()) space.stopTool();
}

/** Places the STEP model that was chosen, as 3D bodies, one after another. */
export async function placeModel(space: Space, stance: Stance) {
  const going = space.startTool();
  const turns: Turn[] = [];
  const from = (): Point => [0, 0];
  const edit = (motions: Motion[]): Edit => ({ type: "placeModel", stance, motions });
  while (going()) {
    const placed = await float(space, { prompt: t("Place 3D Body"), from, edit, turns, solid: true });
    if (!placed) break;
    await change(space, () => placed, false);
  }
  if (going()) space.stopTool();
}

/** Draws the outline of 3D bodies with a height. */
export function placeBody(space: Space, standoff: number, overall: number) {
  const fields = fieldsOf(space, "body");
  fields.set("STANDOFFHEIGHT", { type: "length", value: standoff });
  fields.set("OVERALLHEIGHT", { type: "length", value: overall });
  return placePath(space, "body");
}
