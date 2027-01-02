// The menus of each editor. `&` comes before the letter that chooses an item. Items without a
// command aren't built yet and show grayed out, so that everything is where Altium has it.

import { NET_COLORS } from "./colors.ts";
import { menuLabel } from "./language.ts";
import { recent, recentDocuments, recentProjects } from "./recent.ts";

export interface Item {
  label: string;
  command?: string;
  /** What it does, if there is no command for that, or if there is more to do than the command. */
  act?: () => unknown;
  items?: Entry[];
}

/** `-` is a line between items. */
export type Entry = Item | "-";

const item = (label: string, command?: string): Item => ({ label: menuLabel(label), command });
const menu = (label: string, ...items: Entry[]): Item => ({ label: menuLabel(label), items });

/** A menu of files that were open lately. It stays the same list until that changes. */
function recentMenu(label: string, command: string, list: () => string[]): Item {
  let from: string[] | null = null;
  let items: Entry[] = [];
  return {
    label: menuLabel(label),
    get items() {
      if (from !== recent.value) {
        from = recent.value;
        // An "and" in a name isn't a mark for a letter.
        const names = list().map((path, i): Item => ({
          label: `&${i + 1} ${path.replaceAll("&", "\uFF06")}`,
          command: `${command}.${i}`,
        }));
        items = names.length > 0 ? [...names, "-", item("&Clear Recent", "recent.clear")] : [];
      }
      return items;
    },
  };
}

const file = menu(
  "&File",
  menu(
    "&New",
    item("&Project...", "file.newProject"),
    item("&Schematic", "file.newSheet"),
    item("P&CB", "file.newBoard"),
    item("&Draftsman Document...", "file.newDrawing"),
    menu(
      "&Library",
      item("Schematic &Library", "file.newSymbols"),
      item("PCB Librar&y", "file.newFootprints"),
    ),
  ),
  item("&Open...", "file.open"),
  item("Open Pro&ject...", "file.openProject"),
  item("&Close", "file.close"),
  item("Close Project", "file.closeProject"),
  "-",
  item("&Save", "file.save"),
  item("Save &As...", "file.saveAs"),
  item("Save A&ll", "file.saveAll"),
  "-",
  menu(
    "Fabrication Ou&tputs",
    item("Gerber &X2 Files", "output.gerbers"),
    item("&NC Drill Files", "output.drills"),
  ),
  menu(
    "Assem&bly Outputs",
    item("&Generates pick and place files", "output.positions"),
    // Not in Altium.
    item("Page for &Soldering by Hand", "output.soldering"),
  ),
  item("Import Wizard...", "file.import"),
  menu("&Export", item("&STEP 3D...", "file.exportStep")),
  item("Smart P&DF...", "file.smartPdf"),
  // Not in Altium.
  item("Personal &Information...", "file.privacy"),
  "-",
  recentMenu("&Recent Documents", "recent.document", recentDocuments),
  recentMenu("Recent Projects", "recent.project", recentProjects),
  "-",
  item("&Print...", "file.print"),
  "-",
  item("E&xit", "file.exit"),
);

const panels = (editor: "sch" | "pcb"): Entry[] => [
  item(editor === "sch" ? "SCH &Library" : "PCB &Library", "panel.library"),
  item(editor === "sch" ? "SCH L&ist" : "PCB L&ist", "panel.list"),
  item("&Messages", "panel.messages"),
  ...(editor === "sch" ? [item("&Navigator", "panel.navigator")] : [item("P&CB", "panel.pcb")]),
  item("&Projects", "panel.projects"),
  item("P&roperties", "panel.properties"),
  item("&Storage Manager", "panel.storage"),
  item("&Differences", "panel.differences"),
  ...(editor === "pcb" ? [item("&View Configuration", "panel.layers")] : []),
];

const jump = (editor: "sch" | "pcb"): Entry[] => [
  item("&Absolute Origin", "jump.absoluteOrigin"),
  item("Current &Origin", "jump.origin"),
  ...(editor === "pcb" ? [item("&Reference", "jump.origin")] : []),
  item("New &Location...", "jump.location"),
  "-",
  item("&Component...", "jump.component"),
  item("&Net...", "jump.net"),
  ...(editor === "pcb" ? [
        item("&Pad...", "jump.pad"),
        item("&String...", "jump.string"),
        item("&Error Marker", "jump.marker"),
      ] : []),
];

const select = (editor: "sch" | "pcb"): Entry[] => [
  item("&Inside Area", "select.inside"),
  item("&Outside Area", "select.outside"),
  item("Lasso S&elect", "select.lasso"),
  item("&Touching Rectangle", "select.touching"),
  item("Touc&hing Line", "select.line"),
  item("&All", "select.all"),
  ...(editor === "pcb"
    ? [
        item("&Board", "select.board"),
        "-" as const,
        item("&Net", "select.net"),
        item("Connected Co&pper", "select.copper"),
        item("Physical &Connection", "select.physical"),
        item("Physical Connection &Single Layer", "select.physicalOnLayer"),
        item("E&xtend to Whole Track", "select.more"),
        item("Co&mponent Connections", "select.component"),
        item("Component Nets", "select.componentNets"),
        "-" as const,
        item("All on La&yer", "select.layer"),
        item("&Free Objects", "select.free"),
        item("All &Locked", "select.locked"),
      ]
    : [item("&Connection", "select.net")]),
  "-",
  item("Select o&verlapped", "select.next"),
  item("To&ggle Selection", "select.toggle"),
];

const deselect = (editor: "sch" | "pcb"): Entry[] => [
  item("Lasso D&eselect", "deselect.lasso"),
  item("&Inside Area", "deselect.inside"),
  item("&Outside Area", "deselect.outside"),
  item("&Touching Rectangle", "deselect.touching"),
  item("Touc&hing Line", "deselect.line"),
  item("&All", "select.none"),
  ...(editor === "pcb"
    ? [item("All on La&yer", "deselect.layer"), item("&Free Objects", "deselect.free")]
    : []),
  item("To&ggle Selection", "select.toggle"),
];

const align: Entry[] = [
  item("&Align...", "align.dialog"),
  item("Align &Left", "align.left"),
  item("Align &Right", "align.right"),
  item("Align &Horizontal Centers", "align.horizontalCenters"),
  item("&Distribute Horizontally", "align.distributeHorizontally"),
  "-",
  item("Align &Top", "align.top"),
  item("Align &Bottom", "align.bottom"),
  item("Align &Vertical Centers", "align.verticalCenters"),
  item("Distribute Vertically", "align.distributeVertically"),
  "-",
  item("Align to &Grid", "align.grid"),
];

const move = (editor: "sch" | "pcb"): Entry[] =>
  editor === "sch"
    ? [
        item("&Drag", "edit.drag"),
        item("&Move", "edit.move"),
        item("Mo&ve Selection", "edit.moveSelection"),
        item("D&rag Selection", "edit.dragSelection"),
        "-",
        item("Move Selection by X, &Y...", "edit.moveBy"),
        item("Rotate Selection", "edit.rotate"),
        "-",
        item("&Bring To Front", "edit.bringToFront"),
        item("Send To Bac&k", "edit.sendToBack"),
        item("Bring To Front &Of", "edit.bringToFrontOf"),
        item("Send To Back O&f", "edit.sendToBackOf"),
      ]
    : [
        item("&Move", "edit.move"),
        item("&Drag", "edit.drag"),
        item("&Component", "edit.moveComponent"),
        item("&Re-Route"),
        item("&Break Track", "edit.breakTrack"),
        item("Drag Track &End", "edit.dragTrackEnd"),
        "-",
        item("Move &Selection", "edit.moveSelection"),
        item("Move Selection by &X, Y...", "edit.moveBy"),
        item("R&otate Selection...", "edit.rotateBy"),
        item("Fl&ip Selection", "edit.flipSelection"),
      ];

const reference = menu(
  "Set Re&ference",
  item("Pin &1", "edit.referencePin"),
  item("&Center", "edit.referenceCenter"),
  item("&Location", "edit.referenceLocation"),
);

const edit = (editor: "sch" | "pcb", library = false): Item =>
  menu(
    "&Edit",
    item("&Undo", "edit.undo"),
    item("&Redo", "edit.redo"),
    "-",
    item("Cu&t", "edit.cut"),
    item("&Copy", "edit.copy"),
    item("&Paste", "edit.paste"),
    ...(editor === "sch"
      ? [item("Smart Paste...", "edit.smartPaste")]
      : [item("P&aste Special...", "edit.pasteSpecial"), item("Paste Array...", "edit.pasteArray")]),
    item("Clear", "edit.clear"),
    "-",
    ...(editor === "sch"
      ? [
          item("&Find Text...", "edit.find"),
          item("Rep&lace Text...", "edit.replace"),
          item("Find Next", "edit.findNext"),
          "-" as const,
        ]
      : []),
    menu("&Select", ...select(editor)),
    menu("D&eSelect", ...deselect(editor)),
    item("&Delete", "edit.delete"),
    ...(editor === "sch" ? [item("Break &Wire", "edit.breakWire")] : [item("Slice Tracks", "edit.sliceTracks")]),
    item("Duplicate", "edit.duplicate"),
    item("Rubber Stamp", "edit.stamp"),
    "-",
    menu("&Move", ...move(editor)),
    menu("Ali&gn", ...align),
    ...(editor === "pcb"
      ? [
          library ? reference : menu("&Origin", item("&Set", "edit.setOrigin"), item("&Reset", "edit.resetOrigin")),
          menu("&Jump", ...jump(editor)),
        ]
      : [menu("&Jump", ...jump(editor))]),
    "-",
    item("Fi&nd Similar Objects", "edit.similar"),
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

const view3d = menu(
  "3D View &Control",
  item("&Zero Rotation", "view.zeroRotation"),
  item("&90 Degree Rotation", "view.90Rotation"),
  item("&Orthogonal Rotation", "view.orthogonal"),
  "-",
  item("Rotate &Left", "view.rotateLeft"),
  item("Rotate &Right", "view.rotateRight"),
  item("Rotate &Up", "view.rotateUp"),
  item("Rotate &Down", "view.rotateDown"),
  "-",
  item("&Show 3D Bodies", "view.bodies"),
  item("&Perspective", "view.perspective"),
);

const netColors = menu(
  "Set Net &Colors",
  ...NET_COLORS.map(([name], at) => item(name, `netColor.${at}`)),
  item("C&ustom...", "netColor.custom"),
  "-",
  item("&Clear Net Color", "netColor.clear"),
  item("Clear &All Net Colors", "netColor.clearAll"),
);

const view = (editor: "sch" | "pcb", library = false): Item =>
  menu(
    "&View",
    ...(editor === "pcb"
      ? [item("Board Planning Mode", "view.planning"), item("&2D Layout Mode", "view.2d"), item("&3D Layout Mode", "view.3d"), "-" as const]
      : []),
    ...zoom(editor),
    "-",
    ...(editor === "pcb" ? [item("Flip &Board", "view.flip"), view3d, item("Increase Mask Level", "view.dimLess"), item("Decrease Mask Level", "view.dimMore"), "-" as const] : []),
    menu("Pane&ls", ...panels(editor)),
    menu(
      "&Grids",
      item("Toggle &Visible Grid", "view.grid"),
      item("Toggle S&nap Grid", "view.snap"),
      item("&Set Snap Grid...", "grid.set"),
      ...(editor === "pcb" ? [item("&Cartesian Grid Editor...", "grid.cartesian")] : []),
    ),
    ...(editor === "sch" && library ? [item("Show &Hidden Pins", "view.hiddenPins")] : []),
    ...(library ? [] : [item("&Net Color Override Active", "view.netColors")]),
    ...(editor === "sch" && !library ? [netColors] : []),
    item("Toggle &Units", "view.units"),
  );

const versions = menu(
  "&History & Version Control",
  item("&Commit...", "versions.commit"),
  item("&Fetch", "versions.fetch"),
  item("P&ull", "versions.pull"),
  item("&Push", "versions.push"),
  "-",
  item("New &Branch...", "versions.branch"),
  item("Compare with &Last Revision", "versions.compare"),
  item("Re&vert to Last Revision...", "versions.revert"),
  "-",
  item("&Refresh", "versions.refresh"),
  item("&Storage Manager", "versions.show"),
);

const project = menu(
  "Proje&ct",
  item("Valida&te PCB Project", "project.validate"),
  "-",
  menu(
    "&Add New to Project",
    item("&Schematic", "project.addSheet"),
    item("&PCB", "project.addBoard"),
    item("&Draftsman Document...", "project.addDrawing"),
    item("Schematic &Library", "project.addSymbols"),
    item("PCB Librar&y", "project.addFootprints"),
  ),
  item("Add E&xisting to Project...", "project.addExisting"),
  item("&Remove from Project...", "project.remove"),
  "-",
  item("Show &Differences...", "project.differences"),
  "-",
  item("&Variants...", "project.variants"),
  versions,
  item("Project &Options...", "project.options"),
);

const placeSheet = menu(
  "&Place",
  item("&Bus", "place.bus"),
  item("B&us Entry", "place.busEntry"),
  item("&Part...", "place.part"),
  item("Manual &Junction", "place.junction"),
  item("P&ower Port", "place.powerPort"),
  item("&Wire", "place.wire"),
  item("&Net Label", "place.netLabel"),
  item("Po&rt", "place.port"),
  item("Off Sheet &Connector", "place.offSheetConnector"),
  item("&Sheet Symbol", "place.sheetSymbol"),
  item("&Add Sheet Entry", "place.sheetEntry"),
  menu(
    "&Harness",
    item("Signal &Harness", "place.signalHarness"),
    item("Harness &Connector", "place.harnessConnector"),
    item("Harness &Entry", "place.harnessEntry"),
  ),
  menu(
    "Directi&ves",
    item("Generic &No ERC", "place.noErc"),
    item("&Differential Pair", "place.differentialPair"),
    item("&Parameter Set", "place.parameterSet"),
    item("&Blanket", "place.blanket"),
  ),
  menu("Not&es", item("&Note", "place.note")),
  "-",
  item("&Text String", "place.text"),
  item("Text &Frame", "place.textFrame"),
  menu(
    "&Drawing Tools",
    item("&Arc", "place.arc"),
    item("Full &Circle", "place.fullCircle"),
    item("&Line", "place.line"),
    item("&Rectangle", "place.rectangle"),
    item("&Polygon", "place.polygon"),
    item("&Ellipse", "place.ellipse"),
    item("&Bezier", "place.bezier"),
    item("&Graphic...", "place.graphic"),
  ),
);

const placeBoard = menu(
  "&Place",
  menu(
    "&Arc",
    item("Arc (&Center)", "place.arc"),
    item("Arc (&Edge)", "place.arcEdge"),
    item("F&ull Circle", "place.fullCircle"),
  ),
  item("&Fill", "place.fill"),
  item("Solid &Region", "place.region"),
  item("3D &Body", "place.body"),
  "-",
  item("&String", "place.string"),
  item("&Pad", "place.pad"),
  item("&Via", "place.via"),
  item("&Track", "place.track"),
  item("&Interactive Differential Pair Routing", "route.pairs"),
  item("&Line", "place.lines"),
  "-",
  item("&Component...", "place.component"),
  item("Polygon Pour Cuto&ut", "place.polygonCutout"),
  item("Poly&gon Pour...", "place.polygonPour"),
  menu("&Dimension", item("&Linear", "place.dimension"), item("&Angular"), item("&Radial"), item("&Standard")),
  menu(
    "&Keepout",
    item("&Track", "place.keepoutTrack"),
    item("&Fill", "place.keepoutFill"),
    item("Solid &Region", "place.keepoutRegion"),
  ),
  "-",
  item("Embedded Board Arra&y/Panelize...", "place.boardArray"),
);

const placeSymbol = menu(
  "&Place",
  menu("IEEE &Symbols"),
  item("&Pin", "place.pin"),
  "-",
  item("&Arc", "place.arc"),
  item("Full &Circle", "place.fullCircle"),
  item("&Line", "place.line"),
  item("&Rectangle", "place.rectangle"),
  item("R&ound Rectangle", "place.roundRectangle"),
  item("Pol&ygon", "place.polygon"),
  item("&Ellipse", "place.ellipse"),
  item("P&ie Chart", "place.pie"),
  item("&Bezier", "place.bezier"),
  "-",
  item("&Text String", "place.text"),
  item("Text &Frame", "place.textFrame"),
  item("&Graphic..."),
);

const designSheet = menu(
  "&Design",
  item("&Update PCB Document", "design.updateBoard"),
  item("&Make Schematic Library", "design.makeSymbols"),
  "-",
  menu("&Rename/Move Files"),
  menu("&Netlist for Project", item("&Protel")),
  "-",
  item("Create Sheet from &Symbol", "design.sheetFromSymbol"),
  item("&Create Sheet Symbol from Sheet...", "design.symbolFromSheet"),
);

const designBoard = menu(
  "&Design",
  item("&Update Schematics", "design.updateSchematics"),
  item("&Import Changes...", "design.updateBoard"),
  "-",
  item("&Rules...", "design.rules"),
  item("Rule &Wizard..."),
  menu(
    "Board &Shape",
    item("&Redefine Board Shape", "board.redefineShape"),
    item("&Edit Board Shape", "board.editShape"),
    item("M&odify Board Shape", "board.modifyShape"),
    item("&Move Board Shape", "board.moveShape"),
    item("Move &Board", "board.move"),
    "-",
    item("&Define Board Shape from Selected Objects", "board.shapeFromSelection"),
    item("Define Board Shape from &3D Body", "board.shapeFromBody"),
    item("Create &Primitives from Board Shape...", "board.trace"),
    item("Define Board &Cutout", "board.cutout"),
  ),
  menu("&Netlist", item("Edit &Nets..."), item("&Clean All Nets...")),
  "-",
  item("Layer Stac&k Manager...", "design.layerStack"),
  item("&Classes...", "design.classes"),
  menu(
    "Roo&ms",
    item("Place &Rectangular Room", "room.rectangle"),
    item("Place &Polygonal Room", "room.polygon"),
    "-",
    item("Create Rec&tangle Room from selected components", "room.fromSelection"),
    item("Create &Orthogonal Room from selected components"),
    "-",
    item("&Slice Room"),
    item("&Arrange Rooms"),
    item("&Copy Room Formats..."),
  ),
  item("Make &PCB Library", "design.makeFootprints"),
);

const toolsSheet = menu(
  "&Tools",
  item("&Find Component..."),
  item("&Cross Probe", "tools.crossProbe"),
  item("Cross Select &Mode", "tools.crossSelect"),
  "-",
  menu(
    "&Annotation",
    item("&Annotate Schematics..."),
    item("&Reset Schematic Designators...", "annotate.reset"),
    item("Annotate Schematics &Quietly...", "annotate.new"),
    item("&Force Annotate All Schematics...", "annotate.all"),
  ),
  item("Parameter Mana&ger...", "tools.parameterManager"),
  item("Foo&tprint Manager...", "tools.footprintManager"),
  "-",
  item("&Preferences...", "tools.preferences"),
);

const polygonActions: Entry[] = [
  // Altium calls it Shelve, with the number of polygons that it is about. The letter is the same.
  item("S&helve All Polygons", "polygons.shelveAll"),
  item("R&estore All Shelved Polygons", "polygons.restoreAll"),
  "-",
  item("&Repour Selected", "polygons.repour"),
  item("Repour &All", "polygons.repourAll"),
  item("Repour &Violating Polygons", "polygons.repourViolating"),
  item("Repour M&odified", "polygons.repourModified"),
  "-",
  item("Polygon &Manager...", "polygons.manager"),
];

const toolsBoard = menu(
  "&Tools",
  item("&Design Rule Check...", "tools.ruleCheck"),
  item("Reset Error &Markers", "tools.resetMarkers"),
  item("&Browse Violations", "tools.browseViolations"),
  "-",
  menu(
    "Poly&gon Pours",
    ...polygonActions,
  ),
  menu("C&omponent Placement"),
  "-",
  menu(
    "Con&vert",
    item("Create &Board Cutout from Selected Primitives", "board.cutoutFromSelection"),
  ),
  item("Un-&Route"),
  item("T&eardrops...", "tools.teardrops"),
  item("&Cross Probe", "tools.crossProbe"),
  item("Cross Select Mode", "tools.crossSelect"),
  "-",
  item("&Preferences...", "tools.preferences"),
);

/** What can be done with a library's components, in the menu and in the library's panel. */
export const component: Entry[] = [
  item("&New Component", "tools.newComponent"),
  item("&Remove Component", "tools.removeComponent"),
  item("R&ename Component...", "tools.rename"),
  item("Dupl&icate Component...", "tools.duplicateComponent"),
  "-",
  item("Cop&y Component", "tools.copyComponent"),
  item("Pa&ste Component", "tools.pasteComponent"),
];

const toolsSymbol = menu(
  "&Tools",
  ...component,
  "-",
  item("Symbol Wi&zard...", "tools.symbolWizard"),
  item("C&omponent Pin Editor...", "tools.pins"),
  "-",
  item("Ne&w Part", "tools.newPart"),
  item("Remove Par&t", "tools.removePart"),
  item("Ne&xt Part", "tools.nextPart"),
  item("Pre&vious Part", "tools.previousPart"),
  "-",
  item("Add &Parameter...", "tools.addParameter"),
  item("Add &Footprint...", "tools.addFootprint"),
  "-",
  item("Component Rule &Check...", "reports.components"),
  item("&Update Schematic Sheets"),
  "-",
  item("&Document Options...", "tools.documentOptions"),
  "-",
  item("Preferences...", "tools.preferences"),
);

const toolsFootprint = menu(
  "&Tools",
  ...component,
  "-",
  item("IPC Compliant Footprint &Wizard...", "tools.footprintWizard"),
  item("Component Rule Chec&k...", "reports.components"),
  item("Update PCB With Current &Footprint"),
  "-",
  item("&Preferences...", "tools.preferences"),
);

const route = menu(
  "Ro&ute",
  menu("&Auto Route", item("&All...")),
  "-",
  item("Interac&tive Routing", "route.interactive"),
  item("&Interactive Differential Pair Routing", "route.pairs"),
  item("Interactive &Multi-Routing"),
  item("Interactive &Length Tuning", "route.tune"),
  "-",
  item("&Fanout"),
  menu(
    "&Un-Route",
    item("&All", "route.unrouteAll"),
    item("&Net", "route.unrouteNet"),
    item("&Connection", "route.unrouteConnection"),
    item("Co&mponent", "route.unrouteComponent"),
  ),
  item("Gloss Selected"),
);

const reports = (editor: "sch" | "pcb"): Item =>
  menu(
    "&Reports",
    item("B&ill of Materials", "reports.bill"),
    ...(editor === "pcb" ? [item("&Board Information...", "reports.board"), item("Before You &Order...", "reports.order")] : []),
    "-",
    item("&Measure Distance", "reports.measure"),
    ...(editor === "pcb" ? [item("Measure &Primitives", "reports.measureObjects"), item("Measure &Selected Objects", "reports.measureSelected")] : []),
  );

const windowMenu = menu(
  "&Window",
  item("&Next Document", "window.next"),
  item("&Previous Document", "window.previous"),
  item("&Close Document", "file.close"),
);

const help = menu("&Help", item("&Shortcut Keys...", "help.shortcuts"), item("&About Altidumb", "help.about"));

/** The menu bar when no document is open. */
const empty = [
  file,
  menu("&View", menu("Pane&ls", ...panels("sch"))),
  project,
  menu("&Tools", item("&Preferences...", "tools.preferences")),
  windowMenu,
  help,
];

const viewDrawing = menu(
  "&View",
  ...zoom("sch"),
  "-",
  menu("Pane&ls", ...panels("sch")),
  menu(
    "&Grids",
    item("Toggle &Visible Grid", "view.grid"),
    item("Toggle S&nap Grid", "view.snap"),
    item("&Set Snap Grid...", "grid.set"),
  ),
  item("Toggle &Units", "view.units"),
);

const placeDrawing = menu(
  "&Place",
  item("Board &Assembly View", "draft.assemblyView"),
  item("Board &Fabrication View", "draft.fabricationView"),
  menu(
    "Additional &Views",
    item("Board &Section View"),
    item("Board &Detail View", "draft.detailView"),
    item("Board &Realistic View", "draft.realisticView"),
    item("Board &Isometric View", "draft.isometricView"),
    item("Board Re&gion View", "draft.regionView"),
    item("&Component View", "draft.componentView"),
    item("Drill Drawing &View", "draft.drillView"),
    item("Via T&ype View", "draft.viaTypeView"),
  ),
  "-",
  item("&Drill Table", "draft.drillTable"),
  item("&Layer Stack Legend", "draft.layerStackLegend"),
  item("&Bill Of Materials", "draft.billOfMaterials"),
  item("Transmission Line &Structure Table", "draft.transmissionLineTable"),
  item("Tabl&e", "draft.table"),
  "-",
  item("Linear Di&mension", "draft.linearDimension"),
  menu(
    "Additional Dime&nsions",
    item("&Radial Dimension", "draft.radialDimension"),
    item("&Diametral Dimension", "draft.diametralDimension"),
    item("&Angular Dimension", "draft.angularDimension"),
    item("&Ordinate Dimension", "draft.ordinateDimension"),
  ),
  menu(
    "Ann&otations",
    item("&Callout", "draft.callout"),
    item("&Note", "draft.note"),
    item("Center &Mark", "draft.centerMark"),
    item("&Surface Finish", "draft.surfaceFinish"),
  ),
  "-",
  item("&Text", "place.text"),
  item("L&ine", "place.line"),
  menu(
    "Dra&wing Tools",
    item("&Rectangle", "place.rectangle"),
    item("&Arc", "place.arc"),
    item("&Circle", "place.fullCircle"),
    item("R&egion", "place.polygon"),
  ),
  item("&Graphic...", "place.graphic"),
);

const toolsDrawing = menu(
  "&Tools",
  item("&Import Changes...", "draft.import"),
  "-",
  item("&Add New Sheet", "draft.addSheet"),
  item("&Remove Sheet", "draft.removeSheet"),
  "-",
  item("&Preferences...", "tools.preferences"),
);

export type MenuSet = "none" | "sch" | "pcb" | "schlib" | "pcblib" | "draft";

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
    view("sch", true),
    project,
    placeSymbol,
    toolsSymbol,
    reports("sch"),
    windowMenu,
    help,
  ],
  pcblib: [
    file,
    edit("pcb", true),
    view("pcb"),
    project,
    placeBoard,
    toolsFootprint,
    reports("pcb"),
    windowMenu,
    help,
  ],
  draft: [
    file,
    edit("sch"),
    viewDrawing,
    project,
    placeDrawing,
    toolsDrawing,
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
  O: [
    item("&Document Options...", "tools.documentOptions"),
    item("&Preferences...", "tools.preferences"),
    item("&Grids...", editor === "pcb" ? "grid.cartesian" : "grid.set"),
    item("&Units", "view.units"),
  ],
  S: select(editor),
  X: deselect(editor),
  Z: zoom(editor),
  ...(editor === "pcb"
    ? {
        G: [
          item("&Set Global Snap Grid...", "grid.set"),
          item("&Cartesian Grid Editor...", "grid.cartesian"),
          "-",
          item("&1 Mil", "grid.1"),
          item("&2.5 Mil", "grid.2_5"),
          item("&5 Mil", "grid.5"),
          item("1&0 Mil", "grid.10"),
          item("25 &Mil", "grid.25"),
          item("50 Mil", "grid.50"),
          "-",
          item("0.025 mm", "grid.25um"),
          item("0.05 mm", "grid.50um"),
          item("0.100 mm", "grid.100um"),
          item("0.25 mm", "grid.250um"),
          item("0.5 mm", "grid.500um"),
          item("1 mm", "grid.1mm"),
        ],
        N: [item("&Show Connections", "connections.show"), item("&Hide Connections", "connections.hide")],
      }
    : {}),
});

/** The menu for a click with the right button. */
export const contextMenu = (editor: "sch" | "pcb"): Entry[] => [
  item("Find &Similar Objects...", "edit.similar"),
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
  item("Cu&t", "edit.cut"),
  item("C&opy", "edit.copy"),
  item("&Paste", "edit.paste"),
  item("&Delete", "edit.clear"),
  "-",
  ...(editor === "pcb"
    ? [menu("Pol&ygon Actions", item("&Shelve Selected", "polygons.shelve"), ...polygonActions)]
    : []),
  item("P&roperties...", "panel.properties"),
];

/** Splits a label into the parts around its letter. */
/** For a project in the Projects panel. */
export const projectMenu: Entry[] = [
  item("Valida&te PCB Project", "project.validate"),
  "-",
  menu(
    "&Add New to Project",
    item("&Schematic", "project.addSheet"),
    item("&PCB", "project.addBoard"),
    item("&Draftsman Document...", "project.addDrawing"),
    item("Schematic &Library", "project.addSymbols"),
    item("PCB Librar&y", "project.addFootprints"),
  ),
  item("Add E&xisting to Project...", "project.addExisting"),
  item("&Remove from Project...", "project.remove"),
  "-",
  item("Show &Differences...", "project.differences"),
  item("&Variants...", "project.variants"),
  item("&Bill of Materials", "reports.bill"),
  versions,
  item("Project &Options...", "project.options"),
  "-",
  item("&Close Project", "file.closeProject"),
];

export function splitLabel(label: string): [before: string, letter: string, after: string] {
  const at = label.indexOf("&");
  return at < 0 ? [label, "", ""] : [label.slice(0, at), label[at + 1], label.slice(at + 2)];
}

export const letterOf = (item: Item) => splitLabel(item.label)[1].toUpperCase();
