// The menus of each editor. `&` comes before the letter that chooses an item. Items without a
// command aren't built yet and show grayed out, so that everything is where Altium has it.

export interface Item {
  label: string;
  command?: string;
  items?: Entry[];
}

/** `-` is a line between items. */
export type Entry = Item | "-";

const item = (label: string, command?: string): Item => ({ label, command });
const menu = (label: string, ...items: Entry[]): Item => ({ label, items });

const file = menu(
  "&File",
  menu("&New", item("&Project..."), item("&Schematic"), item("P&CB"), item("&Library...")),
  item("&Open...", "file.open"),
  item("Open Pro&ject...", "file.openProject"),
  item("&Close", "file.close"),
  "-",
  item("&Save"),
  item("Save &As..."),
  item("Save A&ll"),
  "-",
  menu("Fabrication Ou&tputs", item("&Gerber Files"), item("&NC Drill Files")),
  menu("Assem&bly Outputs", item("&Generates pick and place files")),
  item("Smart P&DF..."),
  "-",
  item("&Print..."),
);

const panels = (editor: "sch" | "pcb"): Entry[] => [
  item("&Library", "panel.library"),
  item("&Messages", "panel.messages"),
  ...(editor === "sch" ? [item("&Navigator", "panel.navigator")] : [item("P&CB", "panel.pcb")]),
  item("&Projects", "panel.projects"),
  item("P&roperties", "panel.properties"),
  ...(editor === "pcb" ? [item("&View Configuration", "panel.layers")] : []),
];

const jump = (editor: "sch" | "pcb"): Entry[] => [
  item("&Absolute Origin", "jump.absoluteOrigin"),
  item("Current &Origin", "jump.origin"),
  item("New &Location...", "jump.location"),
  "-",
  item("&Component...", "jump.component"),
  item("&Net...", "jump.net"),
  ...(editor === "pcb" ? [item("&Pad..."), item("&String..."), item("&Error Marker")] : []),
];

const select = (editor: "sch" | "pcb"): Entry[] => [
  item("&Inside Area"),
  item("&Outside Area"),
  item("&Touching Rectangle"),
  item("&All", "select.all"),
  ...(editor === "pcb"
    ? [item("&Board"), "-" as const, item("&Net", "select.net"), item("&Connected Copper")]
    : [item("&Connection", "select.net")]),
  ...(editor === "pcb"
    ? [item("Physical Connection"), item("Component Connections"), "-" as const]
    : []),
  ...(editor === "pcb"
    ? [item("All on La&yer", "select.layer"), item("&Free Objects"), item("All &Locked")]
    : []),
  "-",
  item("Select o&verlapped", "select.next"),
];

const deselect: Entry[] = [
  item("&Lasso Deselect"),
  item("&Inside Area"),
  item("&Outside Area"),
  item("&All", "select.none"),
];

const align: Entry[] = [
  item("&Align..."),
  item("Align &Left"),
  item("Align &Right"),
  item("Align &Horizontal Centers"),
  item("&Distribute Horizontally"),
  "-",
  item("Align &Top"),
  item("Align &Bottom"),
  item("Align &Vertical Centers"),
  item("Distribute Vertically"),
  "-",
  item("Align to &Grid"),
];

const move = (editor: "sch" | "pcb"): Entry[] =>
  editor === "sch"
    ? [
        item("&Drag"),
        item("&Move"),
        item("Mo&ve Selection"),
        item("D&rag Selection"),
        "-",
        item("Move Selection by X, &Y..."),
        item("Rotate Selection"),
      ]
    : [
        item("&Move"),
        item("&Drag"),
        item("&Component"),
        item("&Re-Route"),
        item("&Break Track"),
        item("Drag Track &End"),
        "-",
        item("Move &Selection"),
        item("Move Selection by &X, Y..."),
        item("R&otate Selection..."),
        item("Fl&ip Selection"),
      ];

const edit = (editor: "sch" | "pcb"): Item =>
  menu(
    "&Edit",
    item("&Undo"),
    item("&Redo"),
    "-",
    item("Cu&t"),
    item("&Copy"),
    item("&Paste"),
    item("Smart Paste..."),
    item("Clear"),
    "-",
    ...(editor === "sch"
      ? [
          item("&Find Text...", "edit.find"),
          item("Rep&lace Text..."),
          item("Find Next"),
          "-" as const,
        ]
      : []),
    menu("&Select", ...select(editor)),
    menu("D&eSelect", ...deselect),
    item("&Delete"),
    ...(editor === "sch" ? [item("Break &Wire")] : [item("Slice Tracks")]),
    item("Duplicate"),
    item("Rubber Stamp"),
    "-",
    menu("&Move", ...move(editor)),
    menu("Ali&gn", ...align),
    ...(editor === "pcb"
      ? [menu("&Origin", item("&Set"), item("&Reset")), menu("&Jump", ...jump(editor))]
      : [menu("&Jump", ...jump(editor))]),
    "-",
    item("Fi&nd Similar Objects"),
  );

const zoom = (editor: "sch" | "pcb"): Entry[] =>
  editor === "sch"
    ? [
        item("Fit &Document", "view.fit"),
        item("&Fit All Objects", "view.fitObjects"),
        item("&Area", "view.area"),
        item("Around &Point", "view.aroundPoint"),
        item("S&elected Objects", "view.selected"),
        "-",
        item("&50%", "view.50"),
        item("&100%", "view.100"),
        item("&200%", "view.200"),
        item("&400%", "view.400"),
        "-",
        item("Zoom &In", "view.zoomIn"),
        item("Zoom &Out", "view.zoomOut"),
      ]
    : [
        item("Fit &Document", "view.fit"),
        item("Fit S&heet"),
        item("&Fit Board", "view.fit"),
        item("&Area", "view.area"),
        item("Around &Point", "view.aroundPoint"),
        item("S&elected Objects", "view.selected"),
        "-",
        item("Zoom &In", "view.zoomIn"),
        item("Zoom &Out", "view.zoomOut"),
      ];

const view = (editor: "sch" | "pcb"): Item =>
  menu(
    "&View",
    ...(editor === "pcb"
      ? [item("Board Planning Mode"), item("&2D Layout Mode"), item("&3D Layout Mode"), "-" as const]
      : []),
    ...zoom(editor),
    "-",
    ...(editor === "pcb" ? [item("Flip &Board", "view.flip"), "-" as const] : []),
    menu("Pane&ls", ...panels(editor)),
    menu(
      "&Grids",
      item("Toggle &Visible Grid", "view.grid"),
      item("Toggle Snap Grid"),
      item("&Set Snap Grid..."),
    ),
    item("Toggle &Units", "view.units"),
  );

const project = menu(
  "Proje&ct",
  item("Valida&te PCB Project"),
  "-",
  item("&Add New to Project"),
  item("Add E&xisting to Project..."),
  item("&Remove from Project..."),
  "-",
  item("Show &Differences..."),
  "-",
  item("&Variants..."),
  item("Project &Options..."),
);

const placeSheet = menu(
  "&Place",
  item("&Bus"),
  item("B&us Entry"),
  item("&Part..."),
  item("&Junction"),
  item("P&ower Port"),
  item("&Wire"),
  item("&Net Label"),
  item("Po&rt"),
  item("Off Sheet &Connector"),
  item("&Sheet Symbol"),
  item("&Add Sheet Entry"),
  menu("&Harness", item("Signal &Harness"), item("Harness &Connector"), item("Harness &Entry")),
  menu("Directi&ves", item("Generic &No ERC"), item("&Parameter Set"), item("&Blanket")),
  "-",
  item("&Text String"),
  item("Text &Frame"),
  menu("&Drawing Tools", item("&Arc"), item("&Line"), item("&Rectangle"), item("&Polygon")),
);

const placeBoard = menu(
  "&Place",
  menu("&Arc", item("Arc (&Center)"), item("Arc (&Edge)"), item("F&ull Circle")),
  item("&Fill"),
  item("Solid &Region"),
  item("3D &Body"),
  "-",
  item("&String"),
  item("&Pad"),
  item("&Via"),
  item("&Track"),
  item("&Line"),
  "-",
  item("&Component..."),
  item("Polygon Pour Cuto&ut"),
  item("Polyg&on Pour..."),
  menu("&Dimension", item("&Linear"), item("&Angular"), item("&Radial"), item("&Standard")),
  menu("&Keepout", item("&Track"), item("&Fill"), item("Solid &Region")),
);

const placeSymbol = menu(
  "&Place",
  menu("IEEE &Symbols"),
  item("&Pin"),
  "-",
  item("&Arc"),
  item("&Line"),
  item("&Rectangle"),
  item("P&olygon"),
  item("&Ellipse"),
  item("&Bezier"),
  "-",
  item("&Text String"),
  item("Text &Frame"),
  item("&Graphic..."),
);

const designSheet = menu(
  "&Design",
  item("&Update PCB Document"),
  item("&Make Schematic Library"),
  "-",
  menu("&Rename/Move Files"),
  menu("&Netlist for Project", item("&Protel")),
  "-",
  item("Create Sheet from &Symbol"),
  item("&Create Sheet Symbol from Sheet"),
);

const designBoard = menu(
  "&Design",
  item("&Update Schematics"),
  item("&Import Changes..."),
  "-",
  item("&Rules..."),
  item("Rule &Wizard..."),
  menu("Board &Shape", item("&Redefine Board Shape"), item("Define from &selected objects")),
  menu("&Netlist", item("Edit &Nets..."), item("&Clean All Nets...")),
  "-",
  item("Layer Stac&k Manager..."),
  item("&Classes..."),
  item("Roo&ms"),
  item("Make &PCB Library"),
);

const toolsSheet = menu(
  "&Tools",
  item("&Find Component..."),
  item("&Cross Probe", "tools.crossProbe"),
  item("Cross Select &Mode"),
  "-",
  menu("&Annotation", item("&Annotate Schematics..."), item("&Reset Schematic Designators...")),
  item("Parameter Mana&ger..."),
  item("Footprint Manager..."),
  "-",
  item("&Preferences..."),
);

const toolsBoard = menu(
  "&Tools",
  item("&Design Rule Check..."),
  item("Reset Error &Markers"),
  item("&Browse Violations"),
  "-",
  menu("Pol&ygon Pours", item("Polygon &Manager..."), item("Repour &All")),
  menu("C&omponent Placement"),
  "-",
  item("Un-&Route"),
  item("&Teardrops..."),
  item("&Cross Probe", "tools.crossProbe"),
  item("Cross Select Mode"),
  "-",
  item("&Preferences..."),
);

const toolsLibrary = menu(
  "&Tools",
  item("&New Component"),
  item("&Remove Component"),
  item("Component &Properties..."),
  "-",
  item("Component Rule &Check..."),
  item("&Update All"),
);

const route = menu(
  "Ro&ute",
  menu("&Auto Route", item("&All...")),
  "-",
  item("Interac&tive Routing"),
  item("&Interactive Differential Pair Routing"),
  item("Interactive &Multi-Routing"),
  item("Interactive &Length Tuning"),
  "-",
  item("&Fanout"),
  menu("&Un-Route", item("&All"), item("&Net"), item("&Connection"), item("Co&mponent")),
  item("Gloss Selected"),
);

const reports = (editor: "sch" | "pcb"): Item =>
  menu(
    "&Reports",
    item("&Bill of Materials"),
    ...(editor === "pcb" ? [item("Board &Information")] : []),
    "-",
    item("&Measure Distance", "reports.measure"),
    ...(editor === "pcb" ? [item("Measure &Primitives"), item("Measure &Selected Objects")] : []),
  );

const windowMenu = menu(
  "&Window",
  item("&Next Document", "window.next"),
  item("&Previous Document", "window.previous"),
  item("&Close Document", "file.close"),
);

const help = menu("&Help", item("&Shortcut Keys"), item("&About Altidumb"));

/** The menu bar when no document is open. */
const empty = [
  file,
  menu("&View", menu("Pane&ls", ...panels("sch"))),
  project,
  windowMenu,
  help,
];

export type MenuSet = "none" | "sch" | "pcb" | "schlib" | "pcblib";

export const bars: Record<MenuSet, Item[]> = {
  none: empty,
  sch: [
    file,
    edit("sch"),
    view("sch"),
    project,
    placeSheet,
    designSheet,
    toolsSheet,
    reports("sch"),
    windowMenu,
    help,
  ],
  pcb: [
    file,
    edit("pcb"),
    view("pcb"),
    project,
    placeBoard,
    designBoard,
    toolsBoard,
    route,
    reports("pcb"),
    windowMenu,
    help,
  ],
  schlib: [
    file,
    edit("sch"),
    view("sch"),
    project,
    placeSymbol,
    toolsLibrary,
    reports("sch"),
    windowMenu,
    help,
  ],
  pcblib: [
    file,
    edit("pcb"),
    view("pcb"),
    project,
    placeBoard,
    toolsLibrary,
    reports("pcb"),
    windowMenu,
    help,
  ],
};

/** Menus that only appear at the pointer, when their letter is typed. */
export const popups = (editor: "sch" | "pcb"): Record<string, Entry[]> => ({
  A: align,
  J: jump(editor),
  K: panels(editor),
  M: move(editor),
  O: [item("&Document Options..."), item("&Preferences..."), item("&Grids..."), item("&Units", "view.units")],
  S: select(editor),
  X: deselect,
  Z: zoom(editor),
  ...(editor === "pcb"
    ? {
        G: [item("&Set Global Snap Grid..."), item("&5 Mil"), item("&10 Mil"), item("0.1&00 mm")],
        N: [item("&Show Connections"), item("&Hide Connections")],
      }
    : {}),
});

/** The menu for a click with the right button. */
export const contextMenu = (editor: "sch" | "pcb"): Entry[] => [
  item("Find Similar Objects..."),
  "-",
  item("&Cross Probe", "tools.crossProbe"),
  item("Select &Net", "select.net"),
  item("C&lear Filter", "filter.clear"),
  "-",
  menu("&View", ...zoom(editor)),
  menu("&Jump", ...jump(editor)),
  ...(editor === "pcb" ? [item("&Flip Board", "view.flip")] : []),
  item("&Measure Distance", "reports.measure"),
  "-",
  item("P&roperties...", "panel.properties"),
];

/** Splits a label into the parts around its letter. */
export function splitLabel(label: string): [before: string, letter: string, after: string] {
  const at = label.indexOf("&");
  return at < 0 ? [label, "", ""] : [label.slice(0, at), label[at + 1], label.slice(at + 2)];
}

export const letterOf = (item: Item) => splitLabel(item.label)[1].toUpperCase();
