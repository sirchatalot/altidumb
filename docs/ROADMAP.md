# Roadmap and open tasks

What works is in the [README](../README.md). This is what doesn't, as tasks that can be taken one by
one. [PLAN.md](PLAN.md) has the goals and decisions behind them.

Size: **S** is hours for someone who knows the code, **M** days, **L** weeks. Agents are quicker.

## In progress

Add yourself when you start, and take yourself out when it is merged.

| Task | Who | Branch | Since | Notes |
|---|---|---|---|---|
| The plan for 0.5.0, step by step | the main agent | `next` | 2026-12-29 | Take a later step if you like, and say so here |

## First: what users ask for

What people report or ask for in [issues](https://github.com/sirchatalot/altidumb/issues) goes before everything below. Name
the issue in the row. If a request belongs to a task further down, move that task up here.

| Task | For | Size | Where | Hints |
|---|---|---|---|---|
| **Flicker on Windows** when the window changes its size: see what the reporter says about 0.3.0 | | S | `attach` in `space.ts` | #6. The drawing is no longer empty for a frame, but nobody has looked at it on Windows |

## Plan for 0.5.0: getting a design safely out of the door

In this order. Reports from users still go first. A step is done when it has tests, was seen in the window, and is in
`docs/releases/v0.5.0.md`.

| # | Step | Size | Where | Done when |
|---|---|---|---|---|
| 4 | **Before you order.** One command that looks for what usually goes wrong: rule violations, unrouted nets, polygons not poured, parts outside the board, missing drill or outline | M | new, next to `board/information.rs` | It runs before Gerber files are written, and can be skipped |
| 5 | **Taking out personal information.** Remove names, paths and leftovers from files, with a list of what goes | M | `privacy.rs`, `PrivacyDialog.tsx` | A cleaned file has none of what the list showed, and is otherwise the same |
| 6 | **Printing** sheets and boards, with page size and scale | S to M | `print.rs`, `PdfDialog.tsx` | File, Print works on all three systems |
| 7 | **Find Component:** search all libraries of the project and a folder, and place what is found | M | `ui/src/PartDialog.tsx`, `library.rs` | It finds by name, description and parameters |
| 8 | **Cutting tracks in footprints,** and copying rooms and dimensions | S | `pcb/slice.rs`, `pcb/copy.rs`, `footprint_library.rs` | They work as on boards |
| 9 | **Old files:** texts in Cyrillic and Japanese | S | `encoding::decode_local` | Samples or made-up files show the right letters |
| 10 | **A page for soldering by hand.** One HTML file with both sides of the board and its parts: click a row, and all parts with that value light up. Boxes for what is placed. It works without a network, also on a telephone | M | new, next to `board/fabrication.rs` | It opens in a browser from the disk, parts of the chosen variant are in it, and nothing personal is |

**Size:** the downloads stay about as large as those of 0.4.0 (Windows 6.0 MB, Mac 16.9 MB). Avoid new libraries, and don't add sounds or
pictures as files.

## Planned for 0.6.0

| Step | Size | Where | Done when |
|---|---|---|---|
| **Other languages,** Chinese first. Move all texts of menus, dialogs, panels and messages into files, one for each language. The letters of menus stay those of Altium's documentation, so `P`, `T` starts a track in every language | L | `ui/src/menus.ts`, all dialogs, messages of `crates/engine` | A language can be chosen in Preferences, and a test finds texts that no file has |
| **Chinese in designs:** look at texts on sheets, boards, in PDFs and Gerber files, in new and old files | S to M | `render/text.rs`, `encoding.rs`, `board/gerber.rs` | Samples or made-up files show the right characters everywhere |

## Good first tasks

| Task | Size | Where | Done when |
|---|---|---|---|
| More preferences: Smart Component Snap, Repour All Dependent Polygons After Editing, cursor types on sheets | S | `settings.ts`, `PreferencesDialog.tsx` | They work as documented on `preferences/pcb-editor` |
| Work with the Windows version, and fix what is wrong | M | [PORTING.md](PORTING.md#windows) says what to look at | It does what the macOS version does |

## Boards

| Task | Size | Where | Hints |
|---|---|---|---|
| **Board shape, the rest:** Modify Board Shape, Move Board with all that is on it, primitives from the shape, a shape from a 3D body, rounding a corner while it is dragged, boards with flexible parts | M | `pcb/shape.rs`, `pcb/contour.rs`, `reshapeBorder` in `tools.ts` | The border has the same handles as a polygon. Cutouts work, and are regions |
| **Layer stack, the rest:** kinds of vias, impedance, the library of materials, reading and writing `.stackup` files, flexible parts | M | `pcb/stack.rs`, `pcb/stack_xml.rs`, `StackDialog.tsx` | Our presets aren't taken from Altium, which doesn't document its own. Impedance profiles aren't worked out again after a change |
| **More rules in the check:** routing layers and via styles, hole clearances of pads, acute angles (no sample has that rule), Silk to Board Region (Altium doesn't describe it), polygons that changed since they were poured, courtyards and real 3D shapes for component clearance | M | `board/drc.rs`, `mask.rs`, `spacing.rs` | One method for each kind. `tests/drc.rs` compares with violations Altium stored |
| **Rule editor, the rest** | S to M | `pcb/rule.rs`, `RulesDialog.tsx` | Clearances for pairs of kinds, widths and vias for each layer, routing layers, fanout, the wizard, importing and exporting rules |
| **Violations, the rest:** waiving them (those that are waived in a file are left out already), the panel PCB Rules and Violations, choosing how they are shown | M | `violations.ts` | Boards are checked after every change, which takes 80 ms at most for the samples |
| **Following tracks, the rest:** arcs should follow too, tracks between two things that move, pushing vias and other tracks | M | `board/attached.rs`, `board/push.rs` | Tracks follow a dragged via, and a component with `M, D`, and go around what is in the way. Where that isn't possible they end up on other copper, and the rule check finds that |
| **Loop removal, the rest:** shortening a stub that is left behind a pad, arcs in old routes | S | `board/attached.rs` | `tests/attached.rs` counts the stubs |
| **Differential pairs, the rest:** pushing other tracks, dragging both, classes of pairs, taking them over from the schematic, coupled lengths | M | `board/pairs.rs`, `pcb/pair.rs` | They are routed around obstacles. Where both nets are the other way around, there is no way yet |
| **Length tuning, the rest:** arcs and rounded corners (`Space`), changing bends that are there, the gauge (`Shift+G`), tuning both tracks of a pair, xSignals, pin lengths, the rule `Length` | L | `board/length.rs`, `tuneLength` in `tools.ts` | Mitered bends work, with the target of the rule `MatchedLengths`. Only one sample has a violation of that to compare with |
| **Polygons, the rest:** slicing, combining and subtracting, resizing, moving the border, making one from selected tracks, classes, arcs in hatched ones, pouring around new tracks by themselves, naming schemes. The rule check doesn't leave out polygons that say so yet | M | `pcb/contour.rs`, `pcb/polygon.rs`, `board/pour.rs` | A polygon is poured again when it changes, with those that depend on it. Altium has a preference for that |
| **Planes, the rest:** texts on planes, direct and other connections by hand, the reports about broken planes and starved reliefs | S to M | `board/planes.rs` | Planes work, can be split, and are stored and plotted as Altium does, except that our plots are positive |
| **Colors of nets, the rest:** patterns instead of one color (Board Insight Color Overrides), buses and harnesses, undoing them on sheets, choosing whether an update takes them over, and showing them in PDFs | S to M | `net_color.rs`, `netcolors.ts`, `renderer.ts` | Colors are read and written on both sides, `F5` hides them, and boards take them over from the schematic |
| **Differences, the rest:** the swap commands on the board (Tools, Pin/Part Swapping) with swap groups, comparing any two documents, Explore and Report Differences, making component links by hand, nets named after a renamed part in one go | M | `swap.rs`, `differences.ts` | Swaps go back to the schematic, however they were made on the board. After a designator went back, nets called after its pins differ until the next comparison |
| **Panels, the rest:** boards on the other side (`MIRROR`), whether the layers of panel and boards fit, choosing another file or the origin link for an array, V-grooves and route tool paths | M | `pcb/array.rs`, `flatten.rs` in `crates/altium`, `ArrayDialog.tsx` | Arrays can be placed, moved, turned and changed. Their boards are always read from their file, and are where Altium has them |
| **Board Insight, the rest:** the lens, and more about what is under the pointer | S | `insight` in `DocumentView.tsx` | `Ctrl` and a click with the wheel lists what is there |
| **Rows in Properties:** the kind of a region can't be changed | S | `pcb/mod.rs`, `board.rs` | Found by the first agent that worked with these guides |
| **Dimensions, the rest:** other kinds than linear, a standard dimension, holding on to vias, arcs and the edge of the board | M | `pcb/dimension.rs`, `board/dimensions.rs` | Files don't have the lines, so they are worked out. The samples have 38 linear ones and a baseline, whose boxes ours fill |
| **Pouring by itself, the rest:** while a track is dragged | S to M | `repour_near` in `board_file.rs`, `changed` in `board/information.rs` | It looks for copper that is different after a change |
| **Rooms, the rest:** checking that components are in their room, moving what else is inside, orthogonal and polygonal rooms around components, slicing, arranging, copying formats, making them from the schematic | M | `pcb/room.rs`, `board.rs` | Rooms are drawn, placed, reshaped, and take their components along. Two rooms in the samples say `ConfineOut`, and all others `ConfineIn` |
| **Classes, the rest:** structure classes, the generator, keeping `Top Side Components` and the like up to date | S | `pcb/room.rs`, `ClassesDialog.tsx` | Classes of nets, components, pads, pairs and polygons can be changed |
| **Measuring, the rest:** objects without copper | S | `board/information.rs` | Measure Primitives works between copper, on any layers. Measure Selected Objects adds up tracks and arcs |
| **Copying, the rest:** rooms and dimensions | S | `pcb/copy.rs` | Components, polygons, and what belongs to none, can be copied within a board and to another one |
| **Teardrops, the rest:** at arcs, on tracks that go through a pad, a report as a file | S | `board/teardrops.rs` | Three quarters of ours are as good as the same as Altium's in `USB2CAN.PcbDoc`. The others are mostly at tracks that bend right after the pad, and where one was made smaller to keep clear |

## Schematics and libraries

| Task | Size | Where | Hints |
|---|---|---|---|
| **Channels of a sheet:** showing a sheet that repeats as each of its channels, and going through them with the wheel | M | `compile.rs`, `space.ts` | `wheelChannel` in Preferences does nothing yet |
| **List panel, the rest:** more than one object at a time, columns to choose, boards with more than 2000 objects, all components of a library | M | `ListPanel.tsx`, `Page::listed` | It shows the properties that all listed objects have |
| **Harnesses and directives, the rest:** turning harness connectors, harness definition files (`.Harness`), dragging a connector with its harness, setting the harness type of ports by itself, taking differential pairs and classes from directives over to the board | M | `sheet/mod.rs`, `sheet/new.rs`, `compile.rs` | Harnesses are in a stream of their own, `/Additional`. `Sheet` has them after its other records |
| **Pictures, the rest:** choosing another file for a picture, pictures in symbols, pictures that are only linked, keeping them smaller | S | `sheet/pictures.rs`, `pictures.ts` | They are placed on sheets, as bitmaps, which is what Altium's files have |
| **Cutting, the rest:** Slice Tracks and Break Track in footprints | S | `pcb/slice.rs`, `footprint_library.rs` | They work on boards |
| **Notes, the rest:** their author, and closing and opening them with the red mark | S | `render_note_paper` in `render/sch.rs`, `symbol/new.rs`, `schematic.rs` | They are placed, shown, moved and deleted, and their text can be changed in the List panel and Properties |
| **Personal information, the rest:** taking it out, above all data that is no longer in use (our own saves keep it, too), older versions in `History`, `.OutJob` and other files of a project, and what is in PDFs and Gerber files that we make | S to M | `privacy.rs`, `PrivacyDialog.tsx` | It is found and listed |
| **MCP, the rest:** components of several gates, routing and placing with less detail, making output files, working in the open window instead of on files | S to M | `src-tauri/src/mcp.rs` | It reads everything, draws, checks, makes any edit that the program has, and adds footprints and symbols from a datasheet |
| **Smart paste, the rest:** sheet entries, harnesses, notes and pictures, choosing single objects, secondary increments, smart paste on boards | S | `sheet/smart.rs`, `SmartPasteDialog.tsx` | Signals become labels, ports, texts and back, in rows and columns. Altium's documentation doesn't say what its defaults are |
| **PDF, the rest:** printing, page sizes and scales, a project's physical sheets, bookmarks for pins and ports, bill of materials in it | S to M | `print.rs`, `scene/src/pdf.rs`, `PdfDialog.tsx` | Smart PDF writes sheets and boards at full size, with bookmarks and text that can be searched |
| More kinds of violation in Validate PCB Project | M | `check.rs`, `project_options.rs` | 27 of about 90 are checked. For 10 of those, the number that project files have for them isn't known (`Kind` says which), so they are always warnings. Order and wording as in the project options |
| **Project options, the rest:** class generation, comparator, multi-channel, output path | M | `project_options.rs`, `ProjectOptionsDialog.tsx` | Error reporting, connection matrix, names of nets and parameters work. Only lines that change are written |
| **Variants, the rest:** choosing alternate parts, crosses for repeated sheets that differ, paste mask of parts that aren't fitted, parameters of a variant, a report | M | `variants.rs`, `VariantsDialog.tsx`, `print.rs` | Which parts are fitted and which values they have works, in the bill of materials and the part positions too. Alternate parts that are there are kept and listed |
| IEEE symbols on pins and sheets | S | `schematic.rs` | Kept, but not drawn |
| **Footprint wizard, the rest:** oscillators, SOJ, PLCC, lead shapes for the 3D body, solder paste in parts under thermal pads, several footprints at once (IPC Footprints Batch Generator) | S to M | `wizard/package.rs`, `packages.ts` | Pads come out as Altium's in `STM32 F4.PcbLib` and `ActiveComp.PcbLib`, to within one step of rounding. The solder goals of molded parts, MELF and BGA aren't checked against anything yet, so the dialog shows them |
| **Symbols, the rest:** pins that stand for several functions, splitting a pin table into parts, places and fonts of pin names in Make Schematic Library, the pin table for a part on a sheet | S to M | `wizard/symbol.rs`, `symbol/table.rs`, `sheet/library.rs` | New libraries draw pin names in their own font |
| **3D bodies, the rest:** cylinders and spheres, a picture in the dialog, taking models out of a file that nothing uses any more, dropping a STEP file on a footprint | S to M | `footprint/model.rs`, `BodyDialog.tsx` | Models from STEP files and outlines with a height work |
| **Parameter and Footprint Manager, the rest:** renaming and removing parameters, a picture of the footprint, checking that pads fit the pins, sheets' own parameters | S to M | `sheet/values.rs`, `PartsManager.tsx` | |
| **Sheet symbols, the rest:** updating a symbol after the ports of its sheet changed (Synchronize Sheet Entries and Ports), moving parts into a new sheet | S to M | `sheet/hierarchy.rs` | |
| **Make libraries, the rest:** asking what to do if parts with the same name look different. Now the first one is used | S | `sheet/library.rs`, `pcb/library.rs` | |
| **Projects, the rest:** a menu for the right mouse button in the Projects panel, moving files, project groups | S | `project_files.rs`, `ProjectsPanel.tsx` | |
| Pad stacks and custom pad shapes can be changed | M | `footprint/shape.rs` | The bytes are described there |

## Output

Gerber X2, drill, and pick and place files work.

| Task | Size | Hints |
|---|---|---|
| **Output, the rest:** square and routed holes, a drill drawing, choosing layers and formats | M | `board/fabrication.rs`. Internal planes are plotted as copper, where Altium plots what is left out |
| IPC-2581 or ODB++ | L | |
| **3D, the rest:** the other settings of View Configuration, measuring between parts, marks of violations, holes that are drilled from the back again, and what `step/` leaves out: curves on their own, and colors by name. STEP export: holes that end inside the board, copper, and trying the files in other programs | M | `ui/src/solid.ts` has the camera, `stage.ts` the drawing. Both are independent of each other. Holes are real: `Stage.drawHoles` takes the board away where they are, and draws their walls |

## Smaller things

Found by a tester, and all **S**:

- Routes have slanted and square corners, or none. Altium also has rounded ones, for which routes would
  need arcs.
- With `Shift+Space`, the corners of a route are square or go anywhere only where nothing is in the way.
  Ways around something always have slanted corners.
- Old files don't say which encoding their texts have. Chinese is recognised, others such as Japanese
  and Cyrillic aren't (`encoding::decode_local`).

## Found with the new samples

`corpus/more` has large, modern boards. Two tests that compare with Altium leave them out, because there is more to do
(take out `!path.ends_with("more")` to see it), and `ALL_SAMPLES=1 cargo test -p engine` runs all others on them.

- Boxes of dimensions: 7 more of 18 differ from Altium's by over 5 mil, mostly by the size of their texts
  (`board/dimensions.rs`).
- Components that are moved: 96 of 100 pads are like Altium's, where 99 are in the other samples (`pcb/compare.rs`).
- The Novena mainboard takes half a second for an edit if polygons pour again. Half of that is drawing the board, which
  happens twice: before pouring, to see what changed, and after.
- Old text files (`ASCII`), such as Novena's Romulator board, don't open.

## Known problems

- **Whether Altium accepts our files is not known.** We can't test it, and nobody should in our
  name. See [TESTING.md](TESTING.md#what-the-tests-are-based-on) for what we do instead.
- The router's worst cases take 0.2 to 0.3 s, which can be felt while moving the pointer.
- Copying and pasting with `Cmd+C` and `Cmd+V` in the macOS app hasn't been tried by hand since the menu
  bar was added. The same commands work from the Edit menu in the window.
- On Windows, nobody has tried what happens to changes when the system shuts down.
- Board text uses our own stroke font. Widths follow measurements, but letters look different.
- Old ASCII versions of Altium's files don't open.

## Later, or not at all

A browser version is on hold. [PORTING.md](PORTING.md#web) has what it would take. Simulation, Draftsman and Altium 365 are not planned.
