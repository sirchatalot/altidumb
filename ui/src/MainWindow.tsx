import {
  DockviewDefaultTab,
  DockviewReact,
  themeAbyss,
  type DockviewReadyEvent,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview-react";
import { useCallback, type ComponentType } from "react";
import { attempt, close, closed, dialog, setAskToSave, setAskYesNo, setLayout, showPanel, sideOf } from "./app";
import { askToSave, askYesNo } from "./dialogs";
import { DifferencesPanel } from "./panels/DifferencesPanel";
import { askAboutPrograms } from "./VersionDialogs";
import { setAskAboutPrograms } from "./versions";
import { DocumentView } from "./DocumentView";
import { Guard } from "./Guard";
import { MenuBar, MenuLayer } from "./MenuBar";
import { NyanCat } from "./NyanCat";
import { LayersPanel } from "./panels/LayersPanel";
import { LibraryPanel } from "./panels/LibraryPanel";
import { ListPanel } from "./panels/ListPanel";
import { MessagesPanel } from "./panels/MessagesPanel";
import { NavigatorPanel } from "./panels/NavigatorPanel";
import { ProjectsPanel } from "./panels/ProjectsPanel";
import { PropertiesPanel } from "./panels/PropertiesPanel";
import { StoragePanel } from "./panels/StoragePanel";
import { keepSizes } from "./sizes";
import { StatusBar } from "./StatusBar";

const guarded = (Panel: ComponentType) => () => (
  <Guard>
    <Panel />
  </Guard>
);

const components = {
  document: (props: IDockviewPanelProps<{ path: string }>) => (
    <Guard>
      <DocumentView path={props.params.path} panel={props.api} />
    </Guard>
  ),
  projects: guarded(ProjectsPanel),
  navigator: guarded(NavigatorPanel),
  pcb: guarded(NavigatorPanel),
  library: guarded(LibraryPanel),
  list: guarded(ListPanel),
  properties: guarded(PropertiesPanel),
  layers: guarded(LayersPanel),
  messages: guarded(MessagesPanel),
  storage: guarded(StoragePanel),
  differences: guarded(DifferencesPanel),
};

/** Documents ask about changes before they close. */
function Tab(props: IDockviewPanelHeaderProps) {
  const { id } = props.api;
  const isDocument = props.params.path === id;
  const action = isDocument ? () => attempt(close(id)) : undefined;
  return <DockviewDefaultTab {...props} closeActionOverride={action} />;
}

setAskToSave(askToSave);
setAskYesNo(askYesNo);
setAskAboutPrograms(askAboutPrograms);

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
        keepSizes(api, sideOf, { left: { width: 260 }, right: { width: 300 }, below: { height: 240 } });
      });
      onReady();
    },
    [onReady],
  );
  return (
    <div className="app">
      <MenuBar />
      <DockviewReact
        className="dock"
        theme={theme}
        components={components}
        defaultTabComponent={Tab}
        onReady={ready}
      />
      <StatusBar />
      <MenuLayer />
      <NyanCat />
      {open}
    </div>
  );
}
