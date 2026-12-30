// Internal planes: choosing the net of a plane, or of a part that lines split off.

import { useState } from "react";
import { api, type PlanePart, type Point } from "./api";
import { change, dialog } from "./app";
import { Dialog } from "./dialogs";
import type { Space } from "./space";
import { t } from "./language";

/** Whether a layer is an internal plane. */
export function isPlane(space: Space, layer: number): boolean {
  return space.info.layers.some((l) => l.id === layer && l.group === "plane");
}

/** Asks for the net of the part of a plane at a point. */
export async function choosePlaneNet(space: Space, layer: number, at: Point) {
  const part = await api.planeAt(space.place, layer, at);
  if (part) dialog.value = <PlaneDialog space={space} part={part} at={at} />;
}

function PlaneDialog({ space, part, at }: { space: Space; part: PlanePart; at: Point }) {
  const [net, setNet] = useState(part.net ?? "");
  const nets = space.info.nets.map((n) => n.name).sort();
  const name = space.info.layers.find((l) => l.id === part.layer)?.name ?? "";
  const accept = async () => {
    dialog.value = null;
    if (net === (part.net ?? "")) return;
    const edit = { type: "planeNet", layer: part.layer, at, net: net || null } as const;
    await change(space, () => edit, false);
  };
  return (
    <Dialog title={t("Split Plane")} accept={() => void accept()}>
      <label>
        {t("Connect to Net")}
        <select autoFocus value={net} onChange={(event) => setNet(event.target.value)}>
          <option value="">{t("No Net")}</option>
          {nets.map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </label>
      <p>
        {part.isSplit
          ? t("A part of {name}, with {count} pads and vias connected to it.", { name, count: part.objects.length })
          : t("All of {name}, with {count} pads and vias connected to it.", { name, count: part.objects.length })}
      </p>
    </Dialog>
  );
}
