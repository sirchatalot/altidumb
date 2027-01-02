import { active } from "./app";
import { openAt } from "./menu";
import { popups } from "./menus";
import type { ObjectSnap, Space } from "./space";
import { coordinate, length } from "./units";
import { plural, t } from "./language";
import { attempt } from "./app";
import { openBranchMenu } from "./VersionDialogs";
import { versions } from "./versions";

const OBJECT_SNAP_LABELS: Record<ObjectSnap, string> = {
  all: t("Snap: All Layers"),
  current: t("Snap: Current Layer"),
  off: t("Snap: Off"),
};

export function StatusBar() {
  const space = active.use();
  return (
    <footer className="status-bar">
      {space ? <Status space={space} /> : <span className="prompt">{t("Idle state - ready for command")}</span>}
      <Branch />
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

/** The branch of the project's repository, and how many revisions it is ahead of the server and behind it. */
function Branch() {
  const known = versions.use();
  if (!known) return null;
  const { branch, ahead, behind } = known;
  const counts = `${ahead > 0 ? ` \u2191${ahead}` : ""}${behind > 0 ? ` \u2193${behind}` : ""}`;
  const title = t("Branch {branch}. Revisions to push: {ahead}. Revisions to pull: {behind}.", { branch, ahead, behind });
  return (
    <button
      className="branch"
      title={title}
      onClick={(event) => {
        const box = event.currentTarget.getBoundingClientRect();
        attempt(openBranchMenu({ x: box.right, y: box.top }), t("Version Control"));
      }}
    >
      {branch}
      {counts}
    </button>
  );
}

function Status({ space }: { space: Space }) {
  const units = space.units.use();
  space.pointer.use();
  const prompt = space.prompt.use();
  const selection = space.selection.use();
  const snap = space.snapPitch.use();
  const snapY = space.snapPitchY.use();
  const snaps = space.snapOn.use();
  const objectSnap = space.objectSnap.use();
  space.ctrlHeld.use();
  space.version.use();
  const [x, y] = space.toUser(space.displayedPointer());
  const names = selection?.objects.slice(0, 1).map((o) => `${t(o.kind)} ${o.name}`) ?? [];
  const selected = space.selectedObjects.length;
  const gridLabel = !snaps
    ? t("Off")
    : snap === snapY
      ? length(snap, units)
      : `${length(snap, units)} × ${length(snapY, units)}`;
  return (
    <>
      <span className="position">
        X:{coordinate(x, units)} Y:{coordinate(y, units)}
      </span>
      {space.editable && <span>{t("Grid:{size}", { size: gridLabel })}</span>}
      {space.editable && space.editor === "pcb" && <span>{OBJECT_SNAP_LABELS[objectSnap]}</span>}
      {space.singleLayer !== "off" && <span>{t("Single Layer")}</span>}
      {space.mirrored && <span>{t("Flipped")}</span>}
      <span className="prompt">{prompt ?? t("Idle state - ready for command")}</span>
      <span>{selected > 1 ? plural(selected, "{n} object selected", "{n} objects selected") : names[0]}</span>
    </>
  );
}
