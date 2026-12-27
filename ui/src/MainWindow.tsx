import {
  DockviewReact,
  themeAbyss,
  type DockviewReadyEvent,
  type IDockviewPanelProps,
} from "dockview-react";
import { useCallback } from "react";
import { closed, dialog, setLayout, showPanel } from "./app";
import { DocumentView } from "./DocumentView";
import { MenuBar, MenuLayer } from "./MenuBar";
import { LayersPanel } from "./panels/LayersPanel";
import { LibraryPanel } from "./panels/LibraryPanel";
import { MessagesPanel } from "./panels/MessagesPanel";
import { NavigatorPanel } from "./panels/NavigatorPanel";
import { ProjectsPanel } from "./panels/ProjectsPanel";
import { PropertiesPanel } from "./panels/PropertiesPanel";
import { StatusBar } from "./StatusBar";

const components = {
  document: (props: IDockviewPanelProps<{ path: string }>) => (
    <DocumentView path={props.params.path} panel={props.api} />
  ),
  projects: ProjectsPanel,
  navigator: NavigatorPanel,
  pcb: NavigatorPanel,
  library: LibraryPanel,
  properties: PropertiesPanel,
  layers: LayersPanel,
  messages: MessagesPanel,
};

const theme = { ...themeAbyss, name: "altidumb", className: "dockview-theme-altidumb" };

export function MainWindow({ onReady }: { onReady: () => void }) {
  const open = dialog.use();
  const ready = useCallback(
    ({ api }: DockviewReadyEvent) => {
      setLayout(api);
      // The middle stays when its last document closes.
      api.addGroup({ id: "documents", direction: "right" });
      showPanel("projects");
      showPanel("properties");
      api.onDidRemovePanel((panel) => {
        if (panel.view.contentComponent === "document") closed(panel.id);
      });
      // Sizes only stick once the window has been laid out.
      requestAnimationFrame(() => {
        api.getPanel("projects")?.group.api.setSize({ width: 260 });
        api.getPanel("properties")?.group.api.setSize({ width: 300 });
      });
      onReady();
    },
    [onReady],
  );
  return (
    <div className="app">
      <MenuBar />
      <DockviewReact className="dock" theme={theme} components={components} onReady={ready} />
      <StatusBar />
      <MenuLayer />
      {open}
    </div>
  );
}
