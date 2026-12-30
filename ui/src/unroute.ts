// Route, Un-Route: takes tracks, arcs and vias of nets away. What is locked stays.

import { api } from "./api";
import { change, report, showPanel } from "./app";
import type { Space } from "./space";
import { t } from "./language.ts";

async function remove(space: Space, objects: number[]) {
  if (objects.length > 0) return change(space, () => ({ type: "delete", objects }), false);
  report({ kind: "Info", text: t("There is nothing to un-route"), source: t("Un-Route") });
  showPanel("messages");
}

const routes = (space: Space, objects: number[] | null) =>
  api.selectGroup(space.place, { type: "routes", objects }, []);

export async function unrouteAll(space: Space) {
  await remove(space, await routes(space, null));
}

/** One after another, until the user cancels. */
async function eachObject(space: Space, prompt: string, find: (object: number) => Promise<number[]>) {
  const going = space.startTool();
  while (going()) {
    const at = await space.choose(prompt);
    if (!at) break;
    const object = await space.objectAt(at);
    if (object !== null) await remove(space, await find(object));
  }
  if (going()) space.stopTool();
}

export const unrouteNet = (space: Space) =>
  eachObject(space, t("Select Net to Un-Route"), (object) => routes(space, [object]));

/** From pad to pad. */
export const unrouteConnection = (space: Space) =>
  eachObject(space, t("Select Connection to Un-Route"), async (object) => {
    const own = new Set(await routes(space, [object]));
    const group = { type: "connected" as const, objects: [object], reach: "physical" as const };
    return (await api.selectGroup(space.place, group, [])).filter((o) => own.has(o));
  });

/** What leads to the pads of a component, as far as the next pads. */
export const unrouteComponent = (space: Space) =>
  eachObject(space, t("Select Component to Un-Route"), async (object) => {
    const own = new Set(await routes(space, null));
    const group = { type: "connected" as const, objects: [object], reach: "component" as const };
    return (await api.selectGroup(space.place, group, [])).filter((o) => own.has(o));
  });
