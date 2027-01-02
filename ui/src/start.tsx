import { watchVersions } from "./versions";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createRoot } from "react-dom/client";
import { language, t } from "./language";
import { api } from "./api";
import { attempt, closeAll, openPath } from "./app";
import { benchmark } from "./bench";
import { isEnabled, run } from "./commands";
import { MainWindow } from "./MainWindow";
import { handleKey, isTyping } from "./menu";
import { settings, sheetDisplay } from "./settings";
import "dockview-react/dist/styles/dockview.css";
import "./style.css";

const DESIGN = /\.(prjpcb|schdoc|pcbdoc|schlib|pcblib|intlib|pcbdwf)$/i;

window.addEventListener("keydown", handleKey);
// Windows only passes on a pinch if it may zoom the whole window: see src-tauri/tauri.windows.conf.json. So that is
// allowed there, and prevented here.
window.addEventListener("wheel", (event) => event.ctrlKey && event.preventDefault(), { passive: false });
window.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && ["+", "=", "-", "0"].includes(event.key)) event.preventDefault();
});
// A box that was ticked or a list that was used with the mouse gives the keys back, so that Space
// turns the selection again.
let byMouse = false;
window.addEventListener("pointerdown", () => (byMouse = true), true);
window.addEventListener("keydown", () => (byMouse = false), true);
window.addEventListener("change", ({ target }) => {
  const isField =
    target instanceof HTMLSelectElement ||
    (target instanceof HTMLInputElement && target.type === "checkbox");
  if (!byMouse || !isField || target.closest("dialog")) return;
  target.blur();
  // Ctrl+A still means the rows of the list whose filter was just chosen.
  target.closest<HTMLElement>(".panel.objects")?.focus({ preventScroll: true });
});
// On macOS the Edit menu can take these keys. The page then gets events instead.
for (const name of ["cut", "copy", "paste"] as const) {
  window.addEventListener(name, (event) => {
    if (isTyping(event)) return;
    // Let users copy text they highlighted in read-only panels or tables.
    if (name === "copy" && window.getSelection()?.toString()) return;
    event.preventDefault();
    if (isEnabled(`edit.${name}`)) run(`edit.${name}`);
  });
}
// The webview's own menu offers things like reloading the page.
window.addEventListener("contextmenu", (event) => event.preventDefault());

// Quitting closes the window too, so this asks about changes either way.
if (isTauri()) {
  const window = getCurrentWindow();
  let asking = false;
  void window.onCloseRequested(async (event) => {
    // Quitting twice must not take away the first question.
    if (asking) return event.preventDefault();
    asking = true;
    let mayClose = false;
    // If something can't be saved, the window stays and says why.
    await attempt(closeAll().then((all) => (mayClose = all)));
    asking = false;
    if (!mayClose) event.preventDefault();
  });
}

// Files that are dropped on the window are opened.
if (isTauri()) {
  void getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type !== "drop") return;
    const designs = payload.paths.filter((path) => DESIGN.test(path));
    void attempt(designs.reduce((before, path) => before.then(() => openPath(path)), Promise.resolve()));
  });
}

async function start() {
  await api.setSchematicDisplay(sheetDisplay(settings.value));
  const menu = isTauri()
    ? {
        app: t("Altidumb"),
        about: t("About Altidumb"),
        comments: t("An independent project. It is not affiliated with or endorsed by Altium. Altium Designer is a trademark of its owner."),
        hide: t("Hide Altidumb"),
        hideOthers: t("Hide Others"),
        quit: t("Quit Altidumb"),
        edit: t("Edit"),
        cut: t("Cut"),
        copy: t("Copy"),
        paste: t("Paste"),
      }
    : undefined;
  const { paths, benchmark: measure } = await api.startup(language(), menu);
  // In a browser during development, files can be given in the address instead.
  const given = import.meta.env.DEV
    ? new URLSearchParams(location.search).getAll("open")
    : [];
  for (const path of [...paths, ...given]) await openPath(path);
  watchVersions();
  if (measure) await benchmark();
}

createRoot(document.getElementById("root")!).render(<MainWindow onReady={() => attempt(start())} />);
