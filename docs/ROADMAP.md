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
| Place » Polygon Pour Cutout | S | `tools.ts`, `commands.tsx`, `menus.ts` | It places a region with `KIND=1`, and repouring leaves it free. The engine can do both already |
| Select commands: Inside Area, Outside Area, Free Objects, All Locked | S | `commands.tsx`, `space.ts` | The greyed-out items in the `S` menu work as documented |
| Align and distribute (`A` menu) | S | `commands.tsx`, uses `Edit::Transform` | They work on sheets and boards, as one undo step |
| Keepout tracks, fills and regions from the menu | S | `tools.ts`, `menus.ts` | Placed with the keepout flag, and the router avoids them |
| Jump to Pad, String and Error Marker | S | `commands.tsx` | As in the `J` menu |
| Build on Linux or Windows | M | `src-tauri`, CI | It builds, runs and is checked by CI. Shortcuts follow the platform |
| Dialog for Preferences, with the few settings there are | S | new dialog | `T, P` opens it |

## Boards

| Task | Size | Where | Hints |
|---|---|---|---|
| **Board shape:** define from selected objects, edit, cutouts | M | `pcb/`, `board_file.rs` | The outline is in `Board6`, with the same `KIND`, `VX`, `VY` fields as polygons. Pours and routes already keep clear of it |
| **Layer stack manager** (`D, K`): add, remove, order and name layers | L | `layers.rs`, `pcb/`, new dialog | In `Board6`, in up to three versions of numbering in one file. Read them all before writing any |
| **More rules in the check:** silkscreen, solder mask sliver, component spacing, height, routing layers, hole clearances of pads | M | `board/drc.rs` | One method for each kind. `tests/drc.rs` compares with violations Altium stored |
| **Rule editor, the rest** | S to M | `pcb/rule.rs`, `RulesDialog.tsx` | Clearances for pairs of kinds, widths and vias for each layer, routing layers, fanout, the wizard, importing and exporting rules |
| **Checking while editing** | M | `drc.rs`, `app.ts` | Check only what changed, using the index. Show violations in the design space |
| **Tracks and vias follow** a component or via that is dragged | M | `board/push.rs` | `Layout::line` finds what is attached. Pushing vias belongs here too |
| **Loop removal** when a connection is routed again | M | `board/route.rs` | `copper::groups` tells whether the net stays connected without the old tracks |
| **Differential pairs** (`P, I`), then **length tuning** | L | `board/route.rs` | `DifferentialPairs6`, and the rules `DiffPairsRouting` and `MatchedLengths` |
| **Polygons:** reshape, manager, shelve, hatched fill, pour by themselves after a change | M | `pcb/polygon.rs`, `board/pour.rs` | Only solid fills are in the samples |
| **Planes:** split planes, clearances and reliefs drawn | M | `board/pour.rs` | Planes are negative: what is drawn is removed |
| **Schematic from board:** Design » Update Schematics | M | `pcb/sync.rs`, `sheet/` | The other half of the change order. Designators and comments first |
| **Placing a component by hand** on a board | S | `pcb/source.rs`, `tools.ts` | `Board::add_component_at` exists for updating boards |
| **Copying components**, rooms, component classes | M | `pcb/` | |
| **Turning by any angle** | M | `footprint/shape.rs`, `pcb/outline.rs` | `Motion::Turn` has quarters only. Arcs, pads, texts and 3D bodies each keep angles differently |
| **Teardrops** | M | new file in `board/` | |

## Schematics and libraries

| Task | Size | Where | Hints |
|---|---|---|---|
| Placing harnesses, off-sheet connectors, directives, parameter sets, blankets | M | `sheet/new.rs`, `tools.ts` | They are read, kept and compiled already |
| Smart paste | M | `sheet/` | |
| PDF of sheets and boards | M | new crate or module | `scene` has all shapes. Text should stay text |
| More kinds of violation in Validate PCB Project | M | `check.rs` | 17 of about 100 are checked. Order and wording as in the project options |
| Project options dialog | M | `project.rs`, new dialog | Reading works, writing doesn't |
| Variants | L | `project.rs`, `compile.rs`, `bom.rs` | |
| IEEE symbols on pins and sheets | S | `schematic.rs` | Kept, but not drawn |
| Pad stacks and custom pad shapes can be changed | M | `footprint/shape.rs` | The bytes are described there |
| Symbol and footprint wizards | M | `symbol/`, `footprint/` | |

## Output

Without these, a board made here can't be sent to most manufacturers.

| Task | Size | Hints |
|---|---|---|
| **Gerber X2 and drill files** | L | Start from `copper.rs`. Pads need masks and pastes, with expansions from the rules. Check by drawing them with another open program |
| Pick and place | S | Component positions are on the page |
| IPC-2581 or ODB++ | L | |
| 3D view and STEP | L | Models are in the files. A STEP reader with a suitable licence is needed |

## Known problems

- **Whether Altium accepts our files is not known.** We can't test it, and nobody should in our
  name. See [TESTING.md](TESTING.md#what-the-tests-are-based-on) for what we do instead.
- The router's worst cases take 0.2 to 0.3 s, which can be felt while moving the pointer.
- Many interface paths were only tried in the browser. In the app itself, Save As, exporting the
  bill of materials, the question before quitting, and copying with `Cmd` need a careful look.
- Board text uses our own stroke font. Widths follow measurements, but letters look different.
- Old ASCII versions of Altium's files don't open.

## Later, or not at all

A browser version is on hold. Simulation, Draftsman and Altium 365 are not planned.
