# Roadmap and open tasks

What works is in the [README](../README.md). This is what doesn't, as tasks that can be taken one by
one. [PLAN.md](PLAN.md) has the goals and decisions behind them.

Size: **S** is hours for someone who knows the code, **M** days, **L** weeks. Agents are quicker.

## In progress

Add yourself when you start, and take yourself out when it is merged.

| Task | Who | Branch | Since | Notes |
|---|---|---|---|---|
| *Nothing at the moment* | | | | |

## Good first tasks

| Task | Size | Where | Done when |
|---|---|---|---|
| Selecting by a lasso or a line, and deselecting with a lasso | S | `commands.tsx`, `Page::in_area` in `document.rs`, `scene/src/hit.rs` | As in the `S` and `X` menus |
| More preferences: Protect Locked Objects, Rotation Step, Repour Polygons After Modification, cursor types | S | `settings.ts`, `PreferencesDialog.tsx` | They work as documented on `preferences/pcb-editor` |
| What a keepout keeps out can be chosen, and the rule check finds what is in one | S | `keepouts` in `board.rs`, `set_keepout` in `footprint/shape.rs`, `board/drc.rs` | Vias, tracks, copper and pads each have a box in Properties. The router tells tracks from vias |
| Work with the Windows version, and fix what is wrong | M | [PORTING.md](PORTING.md#windows) says what to look at | It does what the macOS version does |
| Build on Linux | M | `src-tauri`, CI. See [PORTING.md](PORTING.md#linux) | It builds, runs and is checked by CI |

## Boards

| Task | Size | Where | Hints |
|---|---|---|---|
| **Board shape, the rest:** cutouts, moving its corners, boards with flexible parts | M | `pcb/shape.rs` | How Altium stores board cutouts isn't known: no sample has one |
| **Layer stack, the rest:** kinds of vias, impedance, the library of materials, reading and writing `.stackup` files, flexible parts | M | `pcb/stack.rs`, `pcb/stack_xml.rs`, `StackDialog.tsx` | Our presets aren't taken from Altium, which doesn't document its own. Impedance profiles aren't worked out again after a change |
| **More rules in the check:** height, routing layers, hole clearances of pads, silkscreen to the board's edge, acute angles, modified polygons, courtyards and real 3D shapes for component clearance | M | `board/drc.rs`, `mask.rs`, `spacing.rs` | One method for each kind. `tests/drc.rs` compares with violations Altium stored |
| **Rule editor, the rest** | S to M | `pcb/rule.rs`, `RulesDialog.tsx` | Clearances for pairs of kinds, widths and vias for each layer, routing layers, fanout, the wizard, importing and exporting rules |
| **Violations, the rest:** waiving them (those that are waived in a file are left out already), the panel PCB Rules and Violations, choosing how they are shown | M | `violations.ts` | Boards are checked after every change, which takes 80 ms at most for the samples |
| **Following tracks, the rest:** they should go around obstacles, and arcs should follow too. Pushing vias | M | `board/attached.rs`, `board/push.rs` | Tracks follow a dragged via, and a component with `M, D`, but can end up on other copper. The rule check finds that |
| **Loop removal, the rest:** shortening a stub that is left behind a pad, arcs in old routes | S | `board/attached.rs` | `tests/attached.rs` counts the stubs |
| **Differential pairs, the rest:** pushing other tracks, dragging both, classes of pairs, taking them over from the schematic, coupled lengths | M | `board/pairs.rs`, `pcb/pair.rs` | They are routed around obstacles. Where both nets are the other way around, there is no way yet |
| **Length tuning, the rest:** arcs and rounded corners (`Space`), changing bends that are there, the gauge (`Shift+G`), tuning both tracks of a pair, xSignals, pin lengths, the rule `Length` | L | `board/length.rs`, `tuneLength` in `tools.ts` | Mitered bends work, with the target of the rule `MatchedLengths`. Only one sample has a violation of that to compare with |
| **Polygons, the rest:** slicing, combining and subtracting, resizing, moving the border, making one from selected tracks, classes, arcs in hatched ones, pouring around new tracks by themselves, naming schemes. The rule check doesn't leave out polygons that say so yet | M | `pcb/contour.rs`, `pcb/polygon.rs`, `board/pour.rs` | A polygon is poured again when it changes, with those that depend on it. Altium has a preference for that |
| **Planes, the rest:** texts on planes, direct and other connections by hand, the reports about broken planes and starved reliefs, colors of nets | S to M | `board/planes.rs` | Planes work, can be split, and are stored and plotted as Altium does, except that our plots are positive |
| **Schematic from board, the rest:** pin and part swaps, parts of sheets that repeat, choosing a direction for each difference | M | `back.rs`, `BackChangeDialog.tsx` | Designators, comments and footprints go back, as in Altium |
| **Placing a component by hand** on a board | S | `pcb/source.rs`, `tools.ts` | `Board::add_component_at` exists for updating boards |
| **Rows in Properties:** texts, bodies and components have no Locked row in Properties, and the kind of a region can't be changed there | S | `pcb/mod.rs`, `board.rs` | Found by the first agent that worked with these guides |
| **Rooms, the rest:** checking that components are in their room, moving what else is inside, orthogonal and polygonal rooms around components, slicing, arranging, copying formats, making them from the schematic | M | `pcb/room.rs`, `board.rs` | Rooms are drawn, placed, reshaped, and take their components along. Two rooms in the samples say `ConfineOut`, and all others `ConfineIn` |
| **Copying components** on a board | M | `pcb/` | |
| **Classes, the rest:** structure classes, the generator, keeping `Top Side Components` and the like up to date | S | `pcb/room.rs`, `ClassesDialog.tsx` | Classes of nets, components, pads, pairs and polygons can be changed |
| **Turning by any angle** | M | `footprint/shape.rs`, `pcb/outline.rs` | `Motion::Turn` has quarters only. Arcs, pads, texts and 3D bodies each keep angles differently |
| **Teardrops, the rest:** at arcs, on tracks that go through a pad, a report as a file | S | `board/teardrops.rs` | Three quarters of ours are as good as the same as Altium's in `USB2CAN.PcbDoc`. The others are mostly at tracks that bend right after the pad, and where one was made smaller to keep clear |

## Schematics and libraries

| Task | Size | Where | Hints |
|---|---|---|---|
| Placing harnesses, off-sheet connectors, directives, parameter sets, blankets | M | `sheet/new.rs`, `tools.ts` | They are read, kept and compiled already |
| **Smart paste, the rest:** sheet entries, harnesses, notes and pictures, choosing single objects, secondary increments, smart paste on boards | S | `sheet/smart.rs`, `SmartPasteDialog.tsx` | Signals become labels, ports, texts and back, in rows and columns. Altium's documentation doesn't say what its defaults are |
| **PDF, the rest:** printing, page sizes and scales, a project's physical sheets, bookmarks for pins and ports, bill of materials in it | S to M | `print.rs`, `scene/src/pdf.rs`, `PdfDialog.tsx` | Smart PDF writes sheets and boards at full size, with bookmarks and text that can be searched |
| More kinds of violation in Validate PCB Project | M | `check.rs` | 17 of about 100 are checked. Order and wording as in the project options |
| Project options dialog | M | `project.rs`, new dialog | Reading works, writing doesn't |
| Variants | L | `project.rs`, `compile.rs`, `bom.rs` | |
| IEEE symbols on pins and sheets | S | `schematic.rs` | Kept, but not drawn |
| Pad stacks and custom pad shapes can be changed | M | `footprint/shape.rs` | The bytes are described there |
| Symbol and footprint wizards | M | `symbol/`, `footprint/` | |

## Output

Gerber X2, drill, and pick and place files work.

| Task | Size | Hints |
|---|---|---|
| **Output, the rest:** square and routed holes, a drill drawing, choosing layers and formats | M | `board/fabrication.rs`. Internal planes are plotted as copper, where Altium plots what is left out |
| IPC-2581 or ODB++ | L | |
| 3D view and STEP | L | Models are in the files. A STEP reader with a suitable licence is needed |

## Smaller things

Found by a tester, and all **S**:

- The heads-up display: dx and dy don't start again at clicks made with a tool, and what is under the
  pointer isn't updated while a tool is active. Altium also shows the routing mode there.
- Rule check messages use mils on a board that is set to millimeters.
- The Net Class in the rule editor is typed, not chosen from a list.
- A moved component keeps its distance to the grid. Altium has a preference, Snap To Center.
- A track that is dragged over copper of its own layer can hardly be seen.
- Names in Chinese and other older encodings come out wrong in some libraries (C1 on USB2CAN).
- A branch from a wide track starts with the width that the rule prefers, not with that of the track.
- Routes have one style of corner. Altium goes through several with `Shift+Space`.
- A polygon with only a little copper, on top of another pour, shows no outline.
- The message about a short circuit with poured copper zooms to all of the pour, not to the spot.
- Distributing parts on a sheet can put them off the grid. The Align dialog has an option for that,
  the menu command doesn't.
- `ending with a via` sometimes doesn't show at once in the status bar after `+`.

## Known problems

- **Whether Altium accepts our files is not known.** We can't test it, and nobody should in our
  name. See [TESTING.md](TESTING.md#what-the-tests-are-based-on) for what we do instead.
- The router's worst cases take 0.2 to 0.3 s, which can be felt while moving the pointer.
- Many interface paths were only tried in the browser. In the app itself, Save As, exporting the
  bill of materials, the question before quitting, and copying with `Cmd` need a careful look.
- Board text uses our own stroke font. Widths follow measurements, but letters look different.
- Old ASCII versions of Altium's files don't open.

## Later, or not at all

A browser version is on hold. [PORTING.md](PORTING.md#web) has what it would take. Simulation, Draftsman and Altium 365 are not planned.
