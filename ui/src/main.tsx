import { createRoot } from "react-dom/client";
import { api } from "./api";
import { attempt, openPath } from "./app";
import { benchmark } from "./bench";
import { MainWindow } from "./MainWindow";
import { handleKey } from "./menu";
import "dockview-react/dist/styles/dockview.css";
import "./style.css";

window.addEventListener("keydown", handleKey);
// The webview's own menu offers things like reloading the page.
window.addEventListener("contextmenu", (event) => event.preventDefault());

async function start() {
  const { paths, benchmark: measure } = await api.startup();
  // In a browser during development, files can be given in the address instead.
  const given = import.meta.env.DEV
    ? new URLSearchParams(location.search).getAll("open")
    : [];
  for (const path of [...paths, ...given]) await openPath(path);
  if (measure) await benchmark();
}

createRoot(document.getElementById("root")!).render(<MainWindow onReady={() => attempt(start())} />);
