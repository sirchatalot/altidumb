import { active } from "./app";
import { openAt } from "./menu";
import { popups } from "./menus";
import type { Space } from "./space";
import { length } from "./units";
import { plural, t } from "./language";

export function StatusBar() {
  const space = active.use();
  return (
    <footer className="status-bar">
      {space ? <Status space={space} /> : <span className="prompt">{t("Idle state - ready for command")}</span>}
      <button
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          openAt(popups(space?.editor ?? "sch").K, { x: box.right, y: box.top });
        }}
      >
        {t("Panels")}
      </button>
    </footer>
  );
}

function Status({ space }: { space: Space }) {
  const units = space.units.use();
  const [x, y] = space.toUser(space.pointer.use());
  const prompt = space.prompt.use();
  const selection = space.selection.use();
  const snap = space.snapPitch.use();
  const snaps = space.snapOn.use();
  space.version.use();
  const names = selection?.objects.slice(0, 1).map((o) => `${t(o.kind)} ${o.name}`) ?? [];
  const selected = space.selectedObjects.length;
  return (
    <>
      <span className="position">
        X:{length(x, units)} Y:{length(y, units)}
      </span>
      {space.editable && <span>{t("Grid:{size}", { size: snaps ? length(snap, units) : t("Off") })}</span>}
      {space.singleLayer !== "off" && <span>{t("Single Layer")}</span>}
      {space.mirrored && <span>{t("Flipped")}</span>}
      <span className="prompt">{prompt ?? t("Idle state - ready for command")}</span>
      <span>{selected > 1 ? plural(selected, "{n} object selected", "{n} objects selected") : names[0]}</span>
    </>
  );
}
