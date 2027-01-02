# Roadmap and open tasks

What works is in the [README](../README.md). This is what doesn't, as tasks that can be taken one by
one. [PLAN.md](PLAN.md) has the goals and decisions behind them.

Size: **S** is hours for someone who knows the code, **M** days, **L** weeks. Agents are quicker.

## In progress

Add yourself when you start, and take yourself out when it is merged.

| Task | Who | Branch | Since | Notes |
|---|---|---|---|---|

## First: what users ask for

What people report or ask for in [issues](https://github.com/sirchatalot/altidumb/issues) goes before everything below. Name
the issue in the row. If a request belongs to a task further down, move that task up here.

### Fixed in 0.8.7

See [the release notes](releases/v0.8.7.md). Later ones: [0.9.0](releases/v0.9.0.md), [0.10.0](releases/v0.10.0.md).

The regression tests in `board_safety.rs`, `drc.rs` and `fabrication.rs` cover the 13 cases in
[#63](https://github.com/sirchatalot/altidumb/issues/63), including #60 and #62. The checks now
use the full slot, the copper on each face and the lettering plotted for manufacture. Both length
limits include the distance through vias. A multilayer pad needs a plated hole to connect layers
(#64, item 6).

When collision checking is on, the router keeps via holes apart even on the same net (#61).
Routing Via Style checks both the via diameter and the hole size against their limits (#64, item 5).

The unrouted net check now detects connections lost when a fill divides an internal plane or
a larger clearance removes copper around a pad or via (#64, items 2 and 3).

The clearance check also compares the parts of a split plane, and the check of the board outline includes
planes (#64, items 1 and 4). Planes have no objects, so these violations only have a place. `plane_rules.rs` measures
the copper that is left after all cuts. Parts that are on the same net aren't compared.

A wire that is dragged stays connected to what it was connected to, and wires and labels on it follow (#58). A drag
that would still connect it to another net, or take it off its own, is refused. So is a net label where wires cross
without a junction, however it gets there (#59). `sheet/held.rs` does both. Files that already have such a label open as
before, and still connect the two wires. No sample has one.

Dragging a component with many wires there and back gives the wires back their shape, and can't join nets or
take anything off its net any more (#29). `Sheet::follow_paths` first lets the corners of all wires go along at once (`Nets::slide_corners`), then finds ways for
the rest, and lets net labels make room if that keeps a net or saves corners. Drags and turns that would still change a net are
refused: about 4 in 100 drags and 10 in 100 turns in the samples, nearly all of them because a pin lands on something.

*Reset Parts Designators On Paste* is on for new users, as in the picture in Altium's documentation (#53).

`rule_guard.rs` and [Changing the rule check](TESTING.md#changing-the-rule-check) are there so that the rule check doesn't lose
anything that it finds now.

Not covered: a pin that is on no net still connects to what it is dropped on, and anything that is moved without `Drag` can
still connect to another net.

### High priority for the 0.9 series

| Task | For | Size | Where | First checks |
|---|---|---|---|---|
| Import KiCad libraries and 3D models | [#21](https://github.com/sirchatalot/altidumb/issues/21) | M | `engine/src/kicad` | *File, Import Wizard* makes a project with sheets and board from KiCad 6 and later. Still missing: `.kicad_sym` and `.kicad_mod` files by themselves, 3D models, tables, JPEG pictures, title block drawings, and choosing layers as in Altium's wizard. KiCad lets copper touch a keepout. Altium's Clearance rule holds there too, so the rule check finds those places |
| Draftsman, how views look: the places of captions, a variant for one view, choosing the order of layers and how much one can see through a color | [#78](https://github.com/sirchatalot/altidumb/issues/78) | M | `engine/src/draftsman/assembly.rs`, `sections.rs`, `facts.rs` | Done: copper, pads, mask, paste, silkscreen, mechanical layers, the colors of parts, outlines and edges from 3D models, all captions, parts that aren't fitted |
| Draftsman, the rest: sections, counterholes, templates, revision tables, rigid-flex boards, bills of materials over several sheets, and shaded pictures for realistic views | [#19](https://github.com/sirchatalot/altidumb/issues/19), [#80](https://github.com/sirchatalot/altidumb/issues/80) | L | `engine/src/draftsman`, `board/drawing.rs`, `drawings.tsx` | **Sections and counterholes:** none of 323 published drawings has such a view, so nobody here knows what Altium calls them in the file. Never guess. [#80](https://github.com/sirchatalot/altidumb/issues/80) asks for samples. With one they are a small task: `board/seen.rs` and the view from the side have most of it |
| Implement [Altium Designer Preferences](https://www.altium.com/documentation/altium-designer/preferences) | Priority | L | `settings.ts`, `PreferencesDialog.tsx`, engine & UI | Prioritize implementing settings from Altium's Preferences documentation across System, Schematic, and PCB Editor pages. Use the images in the documentation as a reference for formatting, order, and grouping, and read text in those images to catch settings not mentioned in the prose. Done on the page *Schematic - General*: directions of pins, entries and ports, Pin Settings, Secondary increment, Include with Clipboard, Optimize Wires & Buses (for wires; it also leaves out loops back to the same wire). On *Graphical Editing*: harness color, Show Pin Designators, Auto Pan. On *PCB Editor - General*: Auto Pan without its styles Shift Accelerate, Shift Decelerate and Ballistic; cursor color and digits. *Defaults* for sheets and boards: what new objects start with, and Permanent; without saving them to a file, and without components, polygons and text styles. Next: what is missing on *Graphical Editing* (Clipboard Reference, Click Clears Selection, colors of selections), *PCB Editor - Display* (masking and highlighting) and *Interactive Routing* (where widths come from, favorites). A setting for how sheets are drawn needs a field in `SheetDisplay`, and a line in `tests/display.rs`. Where the underlying feature does not exist yet (such as Convert Cross-Junctions, Repour All Dependent Polygons After Editing, or remaining display/editing/routing options), implement that functionality too |

### From 0.9.0 onwards

| Task | For | Size | Where | First checks |
|---|---|---|---|---|
| The Active Bar, the rest: Selection Filter, styles of power ports, Slice Polygon Pour (which doesn't exist yet), and choosing what is on it | [#43](https://github.com/sirchatalot/altidumb/issues/43) | S to M | `bargroups.ts`, `ActiveBar.tsx` | Groups open when their button is held down or right-clicked, and remember the command used last. Hiding the bar ([#55](https://github.com/sirchatalot/altidumb/issues/55)) is in Preferences, *System - General* |
| Git, the rest: resolving a merge that another program began, changing who commits, comparing whole projects at once, a setting for where Git is ([#77](https://github.com/sirchatalot/altidumb/issues/77)) | [#44](https://github.com/sirchatalot/altidumb/issues/44) | M | `src-tauri/src/git/change.rs`, `ui/src/versions.ts`, `VersionDialogs.tsx` | Everything else of the request works. Read the rules under [Version control](ARCHITECTURE.md#version-control) before you add something that writes |
| Scripts and add-ons, in the order under [Scripts and add-ons](#scripts-and-add-ons) | [#79](https://github.com/sirchatalot/altidumb/issues/79) | L | See there | Take one part at a time. Each is of use without the next |

### Other user reports

| Task | For | Size | Where | Hints |
|---|---|---|---|---|
| Check Ctrl-double-click on Windows | [#16](https://github.com/sirchatalot/altidumb/issues/16) | S | `DocumentView.tsx` | Cmd-double-click opened the child sheet on the Titan project in the Mac preview |
| Check pinch zoom on a Windows touchpad | [#7](https://github.com/sirchatalot/altidumb/issues/7) | S | [PORTING.md](PORTING.md#windows) | Synthetic gestures worked. Check real hardware in 2D and 3D |
| Check Ctrl+W in Windows WebView2 | [#9](https://github.com/sirchatalot/altidumb/issues/9) | S | `keymap.ts` | The shortcut was missing in 0.6.0. See [PORTING.md](PORTING.md#windows) |

The drag that briefly jumped back on release ([#8](https://github.com/sirchatalot/altidumb/issues/8)) was fixed in 0.6.0.
See [the release notes](releases/v0.6.0.md) and `ui/test/held.test.ts`.

### Scripts and add-ons

For [#79](https://github.com/sirchatalot/altidumb/issues/79). The MCP server already reads, checks and changes files for another program,
with a folder to stay in. Build on its tools instead of a second interface.

| | Part | Size | What to know |
|---|---|---|---|
| 1 | Sign in to Git servers | S | `git.rs` sets `GIT_TERMINAL_PROMPT=0`, so a server that needs a password only works with a credential helper. First say so in the message, and how to set one up. Keep no passwords |
| 2 | Scripts on files: an example in Python that uses `altidumb mcp`, and a guide | S | Works today. It needs no new code in the program, only a promise which tools stay as they are |
| 3 | Scripts on what is open, in the menu, with one undo step | M | The MCP server works on files on the disk. This needs the same tools on the documents of the window |
| 4 | Component sources: a program that lists and delivers symbols and footprints | M | *Find Component* lists library files now (`find.rs`). Start with a CSV or SQLite file as the source. It must also find a component by the IDs that are in sheets and boards already |
| 5 | Filling in parameters and the bill of materials from a source | M | After 4 |

**An add-on is a program that somebody else wrote**, and can do all that the user can. A folder or a permission that Altidumb checks doesn't stop
it. So ask before the first start, name the program, and never start one because a project says so, as with Git's programs.

**Not planned for now:** Python inside the program, which would make the downloads much larger; signing in to web services; panels made
by add-ons; syncing of projects other than with Git. Altium's own scripts (DelphiScript) would need an interpreter and Altium's whole object
model.

## Good first tasks

| Task | Size | Where | Done when |
|---|---|---|---|
| Work with the Windows version, and fix what is wrong | M | [PORTING.md](PORTING.md#windows) says what to look at | It does what the macOS version does |

## Boards

| Task | Size | Where | Hints |
|---|---|---|---|
| **Board shape, the rest:** boards with several regions, each with a layer stack: splitting a board, changing its shape, adding and changing bending lines, showing it folded in 3D. For a shape from a 3D body, choosing the face, and moving the body to the board's height | L | `pcb/regions.rs`, `pcb/shape.rs`, `pcb/body.rs`, `reshapeBorder` in `tools/border.ts` | No sample has more than one region, so their shape can't be changed yet, and Create Primitives doesn't offer Altium's *Include layer stack regions*. One flexible sample is in `corpus/more/pi-mx8`. A model gives its largest level face |
| **Layer stack, the rest:** kinds of vias, impedance, the library of materials, reading and writing `.stackup` files, flexible parts | M | `pcb/stack.rs`, `pcb/stack_xml.rs`, `StackDialog.tsx` | Our presets aren't taken from Altium, which doesn't document its own. Impedance profiles aren't worked out again after a change |
| **More rules in the check:** routing layers, hole clearances of pads, acute angles (no sample has that rule), Silk to Board Region (Altium doesn't describe it), polygons that changed since they were poured, courtyards and real 3D shapes for component clearance | M | `board/drc.rs`, `mask.rs`, `spacing.rs` | One method for each kind. `tests/drc.rs` compares with violations Altium stored |
| **Rule editor, the rest** | S to M | `pcb/rule.rs`, `RulesDialog.tsx` | Clearances for pairs of kinds, widths and vias for each layer, routing layers, fanout, the wizard, importing and exporting rules |
| **Violations, the rest:** waiving them (those that are waived in a file are left out already), the panel PCB Rules and Violations, choosing how they are shown | M | `violations.ts` | Boards are checked after every change, which takes 80 ms at most for the samples |
| **Following tracks, the rest:** arcs should follow too, tracks between two things that move, pushing vias and other tracks | M | `board/attached.rs`, `board/push.rs` | Tracks follow a dragged via, and a component with `M, D`, and go around what is in the way. Where that isn't possible they end up on other copper, and the rule check finds that |
| **Loop removal, the rest:** shortening a stub that is left behind a pad, arcs in old routes | S | `board/attached.rs` | `tests/attached.rs` counts the stubs |
| **Differential pairs, the rest:** pushing other tracks, dragging both, classes of pairs, taking them over from the schematic, changing gaps and widths for each layer in the rule editor | M | `board/pairs.rs`, `pcb/pair.rs` | They are routed around obstacles. Where both nets are the other way around, there is no way yet |
| **Length tuning, the rest:** arcs and rounded corners (`Space`), changing bends that are there, the gauge (`Shift+G`), tuning both tracks of a pair, xSignals, pin lengths, the rule `Length` | L | `board/length.rs`, `tuneLength` in `tools/route.ts` | Mitered bends work, with the target of the rule `MatchedLengths`. Only one sample has a violation of that to compare with |
| **Polygons, the rest:** slicing, combining and subtracting, resizing, moving the border, making one from selected tracks, classes, arcs in hatched ones, pouring around new tracks by themselves, naming schemes. The rule check doesn't leave out polygons that say so yet | M | `pcb/contour.rs`, `pcb/polygon.rs`, `board/pour.rs` | A polygon is poured again when it changes, with those that depend on it. Altium has a preference for that |
| **Planes, the rest:** texts on planes, direct and other connections by hand, the reports about broken planes and starved reliefs | S to M | `board/planes.rs` | Planes work, can be split, and are stored and plotted as Altium does, except that our plots are positive |
| **Colors of nets, the rest:** patterns instead of one color (Board Insight Color Overrides), buses and harnesses, undoing them on sheets, choosing whether an update takes them over, and showing them in PDFs | S to M | `net_color.rs`, `netcolors.ts`, `renderer.ts` | Colors are read and written on both sides, `F5` hides them, and boards take them over from the schematic |
| **Differences, the rest:** the swap commands on the board (Tools, Pin/Part Swapping) with swap groups, comparing any two documents, Explore and Report Differences, making component links by hand, nets named after a renamed part in one go | M | `swap.rs`, `differences.ts` | Swaps go back to the schematic, however they were made on the board. After a designator went back, nets called after its pins differ until the next comparison |
| **Panels, the rest:** boards on the other side (`MIRROR`), whether the layers of panel and boards fit, choosing another file or the origin link for an array, V-grooves and route tool paths | M | `pcb/array.rs`, `flatten.rs` in `crates/altium`, `ArrayDialog.tsx` | Arrays can be placed, moved, turned and changed. Their boards are always read from their file, and are where Altium has them |
| **Board Insight, the rest:** the lens, and more about what is under the pointer | S | `insight` in `DocumentView.tsx` | `Ctrl` and a click with the wheel lists what is there |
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
| **Channels of a sheet:** showing a sheet that repeats as each of its channels, and going through them with the wheel | M | `compile.rs`, `space.ts` | `wheelChannel` in Preferences does nothing yet. A sheet that is used several times shows only the values that all its sheet symbols agree on: see `above.rs` |
| **List panel, the rest:** all components of a library and editing parameters held in separate records together | M | `ListPanel.tsx`, `objectList.ts`, `Page::table` | All objects on the active page can be listed. Only cells with the same editable field and value type can be changed together |
| **Harnesses and directives, the rest:** turning harness connectors, harness definition files (`.Harness`), dragging a connector with its harness, setting the harness type of ports by itself, taking differential pairs and classes from directives over to the board | M | `sheet/mod.rs`, `sheet/new.rs`, `compile.rs` | Harnesses are in a stream of their own, `/Additional`. `Sheet` has them after its other records |
| **Pictures, the rest:** choosing another file for a picture, pictures in symbols, pictures that are only linked, keeping them smaller | S | `sheet/pictures.rs`, `pictures.ts` | They are placed on sheets, as bitmaps, which is what Altium's files have |
| **Cutting, the rest:** Slice Tracks and Break Track in footprints | S | `pcb/slice.rs`, `footprint_library.rs` | They work on boards |
| **Notes, the rest:** their author, and closing and opening them with the red mark | S | `render_note_paper` in `render/sch.rs`, `symbol/new.rs`, `schematic.rs` | They are placed, shown, moved and deleted, and their text can be changed in the List panel and Properties |
| **Personal information, the rest:** older versions in `History`, `.OutJob` and other files of a project, names in texts that nobody marked as such, and what is in PDFs and Gerber files that we make | S to M | `privacy.rs`, `privacy/clean.rs`, `PrivacyDialog.tsx` | Copies without it can be saved. Numbers in files can look like text, so only fields that are known to be text change there |
| **MCP, the rest:** components of several gates, routing and placing with less detail, making output files, working in the open window instead of on files | S to M | `src-tauri/src/mcp.rs` | It reads everything, draws, checks, makes any edit that the program has, and adds footprints and symbols from a datasheet |
| **Smart paste, the rest:** sheet entries, harnesses, notes and pictures, choosing single objects, secondary increments, smart paste on boards | S | `sheet/smart.rs`, `SmartPasteDialog.tsx` | Signals become labels, ports, texts and back, in rows and columns. Altium's documentation doesn't say what its defaults are |
| **Page for soldering, the rest:** ticking single parts, parameters such as the supplier's number, nets of a pad, putting an order of work together | S | `board/soldering.rs`, `soldering.html` | It shows both sides, lights up what has a value, and remembers what is placed |
| **Find Component, the rest:** several folders, a picture of what is chosen, operators such as greater than, placing footprints that aren't saved yet | S to M | `find.rs`, `PartDialog.tsx`, `ui/src/find.ts` | All words are searched in names, descriptions and parameters |
| **PDF and printing, the rest:** a dialog of the system's printers in the window, margins, dashes where pages are cut, a project's physical sheets, bookmarks for pins and ports, bill of materials in it | S to M | `print.rs`, `scene/src/pdf.rs`, `PdfDialog.tsx` | Smart PDF writes sheets and boards at full size or on paper, with bookmarks and text that can be searched. Print opens such a PDF in the system's program for them |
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
| **Projects, the rest:** moving files, project groups | S | `project_files.rs`, `ProjectsPanel.tsx` | |
| Pad stacks and custom pad shapes can be changed | M | `footprint/shape.rs` | The bytes are described there |

## Output

Gerber X2, drill, and pick and place files work.

| Task | Size | Hints |
|---|---|---|
| **Output, the rest:** square and routed holes, a drill drawing, choosing layers and formats | M | `board/fabrication.rs`. Internal planes are plotted as copper, where Altium plots what is left out |
| **Check manufacturing files (#76):** write an IPC-D-356A netlist, read the Gerber and drill files back, work out what they connect, and compare the two, as in Altium's CAM Editor | L | `fabrication`, new module |
| IPC-2581 or ODB++ | L | |
| **3D, the rest:** the other settings of View Configuration, measuring between parts, marks of violations, holes that are drilled from the back again, and what `step/` leaves out: curves on their own, and colors by name. STEP export: holes that end inside the board, copper, and trying the files in other programs | M | `ui/src/solid.ts` has the camera, `stage.ts` the drawing. Both are independent of each other. Holes are real: `Stage.drawHoles` takes the board away where they are, and draws their walls |

## Smaller things

Found by a tester, and all **S**:

- Routes have slanted and square corners, or none. Altium also has rounded ones, for which routes would
  need arcs.
- With `Shift+Space`, the corners of a route are square or go anywhere only where nothing is in the way.
  Ways around something always have slanted corners.
- Reports and the page for soldering by hand are in English only.

## Found with the new samples

`corpus/more` has large, modern boards. Two tests that compare with Altium leave them out, because there is more to do
(take out `!path.ends_with("more")` to see it), and `ALL_SAMPLES=1 cargo test -p engine` runs all others on them.

- Boxes of dimensions: 7 more of 18 differ from Altium's by over 5 mil, mostly by the size of their texts
  (`board/dimensions.rs`).
- Components that are moved: 96 of 100 pads are like Altium's, where 99 are in the other samples (`pcb/compare.rs`).
- Old text files (`ASCII`), such as Novena's Romulator board, don't open.

## Known problems

- **Damaged files, the rest ([#75](https://github.com/sirchatalot/altidumb/issues/75)).** `tampered.rs` changes single values. It doesn't
  change what is packed inside boards, such as the layer stack and fonts, and it doesn't try projects, integrated libraries
  or KiCad's boards. What was fixed for network paths on Windows couldn't be tried there. `render/pcb.rs` and `libpkg.rs` in the vendored crate
  have no limits, and aren't used.
- **Whether Altium accepts our files is not known.** We can't test it, and nobody should in our
  name. See [TESTING.md](TESTING.md#what-the-tests-are-based-on) for what we do instead.
- With the List panel open, an edit fetches the whole table again. On the Novena mainboard (44,109 objects)
  the list took several seconds to return in the browser preview while tests were running.
- On crowded sheets, a net label that is dragged along with its part can still end up on the wire of another net if its own
  wire has no free place (`place_for_mark` in `sheet/links.rs`). In trial drags of the samples, that was 13 of 10,420 labels.
- The router's worst cases take 0.2 to 0.3 s, which can be felt while moving the pointer.
- Copying and pasting with `Cmd+C` and `Cmd+V` in the macOS app hasn't been tried by hand since the menu
  bar was added. The same commands work from the Edit menu in the window.
- On Windows, nobody has tried what happens to changes when the system shuts down.
- If you give a text another TrueType font, that font isn't put into the file. On a computer without it, Altidumb says so and
  uses other letters. Altium stores it, and has a *Missing fonts* dialog to choose another.
- Board text uses our own stroke font. Widths follow measurements, but letters look different.
- Old ASCII versions of Altium's files don't open.

## Later, or not at all

A browser version is on hold. [PORTING.md](PORTING.md#web) has what it would take. Simulation and Altium 365 are not planned.
