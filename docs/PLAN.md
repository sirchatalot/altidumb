# Altidumb plan

Altidumb is an open source schematic and PCB editor that works directly on Altium
Designer files and behaves like Altium Designer. Rust and Tauri, macOS first, Linux and
Windows later.

Status: milestones 0 to 2 done, 2026-12-27. Next is milestone 3, the schematic editor.

## Ground rules

1. **Altium files are the native format.** No import or export step and no format of our
   own. Open a `.PcbDoc`, edit it, save it, and the result is meant to open in Altium.
2. **Never damage a file.** Anything we don't understand is written back byte for byte.
   Anything we can't save safely opens read-only, with the reason shown.
3. **Altium's interface, not a new one.** Same menus, panel names, hotkeys, mouse
   behaviour and command flow. When unsure, do what Altium does.

   The goal behind this is that **someone can learn Altidumb from Altium's own
   documentation.** So commands, dialogs, fields and prompts keep the names the
   documentation uses, and steps written there should work here as written.
4. **Our own artwork and code.** We copy layout and behaviour. We do not copy Altium's
   icons, fonts or logos, and do not use code derived from decompiling Altium.
5. **Altium's software is never used.** Not to build, test or check Altidumb, and that
   includes its online viewer. We work from public documentation, openly licensed code
   and openly licensed design files.

## What we are starting from

Checked on 2026-12-27.

### File formats

| File | Container | Contents |
|---|---|---|
| `.PrjPcb` | INI-style text | Document list, options, variants |
| `.SchDoc`, `.SchLib` | OLE compound file | Mostly `\|KEY=value\|` text records |
| `.PcbDoc`, `.PcbLib` | OLE compound file | One storage per object type; a mix of text and binary records |
| `.IntLib` | OLE compound file | Compressed `.SchLib` and `.PcbLib` files |

PCB coordinates are 32-bit integers in units of 1/10000 mil. Layers have three
generations of numbering (V6, V7, V8), which can appear in the same file. Older ASCII
variants also exist; we will detect them and support them later.

There is no official specification. The best public description is
[KiCad's import notes](https://dev-docs.kicad.org/en/import-formats/altium), which also
list what is still unknown (some pad fields and a number of PCB storages, for example).

### Existing code

| Project | Licence | Use |
|---|---|---|
| [altiumrs](https://github.com/korbin/altiumrs) (Rust) | MIT or Apache-2.0 | **Decodes files for us,** all the formats above except `.PrjPcb`. Not used for saving (see milestone 0) |
| [AltiumSharp](https://github.com/issus/AltiumSharp) (C#) | MIT | Second opinion on the formats, and sample files |
| [python-altium](https://github.com/vadmium/python-altium) | WTFPL | Schematic format notes |
| KiCad (C++) | GPL-3.0-or-later | **No code used, and its source is not a reference.** It may be run as a separate program to check that it can read our files |
| [altium-cli](https://github.com/akiselev/altium-cli) (Rust) | Unclear: README says Apache-2.0, its published crate says GPL-3.0 | **Avoid.** Its README says it is built on reverse-engineered Delphi and C# code |
| [Signex](https://github.com/alplabai/signex) (Rust) | FSL (source-available) | Closest similar project. It converts Altium files one way into its own format; we differ by editing them in place |

altiumrs has one maintainer and little use, so we keep a copy in this repository instead of
depending on it, and offer fixes back.

### This Mac

- 8 GB of memory: keep the number of crates small and debug info light.
- No Altium files were found on it, so `scripts/fetch-corpus.sh` downloads samples: the
  AltiumSharp test files and four real projects, all MIT licensed.

## Architecture

```
ui/  (TypeScript, React, dockview)       src-tauri/ + crates/  (Rust)
+-------------------------------+        +----------------------------------+
| Menus, panels, dialogs, tabs  |        | engine     documents, tools,     |
| Keymap -> command IDs         | -----> |            undo, selection,      |
| Canvas: WebGL2, camera,       |  IPC   |            netlist, rules, sync  |
|   cursor, grid                | <----- | scene      geometry for the GPU, |
|                               | binary |            and to PNG for tests  |
+-------------------------------+        | altium-io  file read and write   |
                                         +----------------------------------+
```

For working on the interface, it can also run in a browser: `npm run dev:browser` serves the same
commands over HTTP to this computer only.

**One copy of the design, in Rust.** The interface sends commands and pointer events, and
gets back drawing data and panel contents. This keeps editing logic testable without a
window.

**Every edit is a transaction.** Tools, the Properties panel, find-and-replace and
schematic/PCB sync all commit changes the same way, so undo, dirty state and the list of
records to rewrite come from one place.

**Interactive tools are state machines in Rust.** Input goes in; a preview, a status-bar
prompt and a cursor come out. That matches Altium's model, where `Tab` pauses, `Space`
rotates, and right-click or `Esc` ends the command.

**Drawing uses WebGL2 in the Tauri webview.** Geometry goes over as binary buffers, with
one set per layer. Pan, zoom and cursor stay in the webview and never wait on Rust.
WebGL2 works in all three platforms' webviews. The alternative, a native GPU surface
under a transparent webview, is faster on paper but fragile across platforms.
*Main risk:* the delay between pointer movement and preview. Milestone 0 measures it.

### Saving safely

- The original file stays in memory, split into raw records. An edit changes named fields of
  one record; everything else keeps its original bytes, including what we don't understand.
- Only changed streams are written, into a copy of the original container.
- Opening and saving without edits must reproduce every stream exactly.
- Editing one object may change only that object's records and known dependents.
- Data derived from an edited object (poured copper, for example) is recalculated or
  marked out of date, never left silently wrong.
- Saves go to a temporary file, are re-read and checked, then replace the original. The
  previous version goes to a `History` folder, as in Altium.

## Matching Altium's interface

**Layout.** Menus at top left, Active Bar at the top of the canvas, document tabs,
dockable panels (Projects on the left, Properties on the right), layer tabs under the
PCB, status bar, and the Panels button at bottom right. PCB adds the heads-up display.

**Keyboard.** Altium has three systems, and all three are needed:

1. Shortcuts, such as `Ctrl+W`, `Shift+S`, `Q` and `L`.
2. Menu accelerators typed in sequence, such as `P, W` (wire), `P, T` (route),
   `D, R` (rules), `T, D, R` (design rule check) and `V, F` (fit).
3. Keys that only apply during a command, such as `Space`, `Tab`, `Shift+R` and `Shift+W`.

The keymap is a data file with an editor scope and command state on each entry, taken
from Altium's
[shortcut documentation](https://www.altium.com/documentation/altium-designer/shortcut-keys).
Where those pages omit or contradict something (`Shift+H` is listed twice), we go by
Altium's other public documentation, then ask the owner.

**macOS conflicts.** These would otherwise break Altium habits:

| Problem | Plan |
|---|---|
| Altium uses `Ctrl`, Mac users expect `Cmd` | Accept both, except where macOS owns the `Cmd` key (`Cmd+Q`, `H`, `M`, `Tab`) |
| macOS turns `Ctrl+Click` into a right-click | Intercept it; Altium uses it to finish a route and highlight nets |
| `Ctrl+Arrow` can be taken by Mission Control | `Cmd+Arrow` also nudges the selection |
| Laptops have no numeric keypad for layer switching | Main-row `+`, `-` and `*` also work |
| No middle button or wheel on a trackpad | Pinch to zoom, two fingers to pan |

## Milestones

Each one ends with something usable and a check that decides whether it is done.

### 0. Foundations

- Create the workspace and an empty Tauri window.
- Bring in altiumrs. Collect test files: AltiumSharp's MIT-licensed samples, plus a script
  that fetches pinned open hardware projects without committing them.
- Build the fidelity test: open, save, compare every stream.
- Prototype the canvas with a synthetic board of about 200,000 objects.

**Done when** the fidelity results are known for every sample, pan and zoom hold 60 fps,
and pointer-to-preview delay is under 16 ms.
**Decision:** if altiumrs is too lossy, keep its parsers and write our own save layer. If
the delay is too high, move the interactive tools into WebAssembly in the webview, using
the same Rust code.

#### Results

**Files: altiumrs is too lossy to save with, so we wrote our own save layer.** It reads all
248 samples. On a plain open and save, it leaves only 85 unchanged:

| Type | Unchanged with altiumrs | Unchanged with `altium-io` |
|---|---|---|
| `.PcbDoc` | 3 of 9 | 9 of 9 |
| `.PcbLib` | 82 of 93 | 93 of 93 |
| `.SchDoc` | 0 of 9 | 9 of 9 |
| `.SchLib` | 0 of 137 | 137 of 137 |

Most of its changes are cosmetic, such as number formatting, field name capitals and record
order, but one schematic loses two parameters. `altium-io` rebuilds every file exactly after
taking its records and fields apart, and in each file, editing one text field changes only
that record.

Four real projects have since been added to the samples, and all of their files rebuild exactly
as well. Adding and removing records, and editing binary board objects, are not built yet.

**Drawing: WebGL2 in the webview is fast enough.** Measured in the real app on an M2 with a
2800 x 1610 canvas and 200,000 shapes, over three runs (`npm run bench`):

| Measure | Target | Result |
|---|---|---|
| Panning and zooming | 60 fps | 60 fps; the worst single frame took 29 ms |
| Drawing the whole board | | 4 ms typical |
| Pointer to preview drawn | under 16 ms | 9 to 10 ms typical, 16 ms or less for 99%, 19 ms worst |

The preview is close to its limit, though the test is a hard one: it outlines about 730 nearby
shapes each time. Most of the time goes to drawing, not to the trip to Rust (2 to 3 ms). If it
gets tight, keep the drawn board as an image and redraw only the preview.

### 1. Viewer

- Projects panel from `.PrjPcb`, with sheet hierarchy; single files open on their own.
- Draw `.SchDoc`, `.SchLib`, `.PcbDoc`, `.PcbLib` and the contents of `.IntLib`.
- Full navigation: zoom, pan, fit, jump, units, grids, board flip, single-layer mode,
  layer tabs, Layers and Colors.
- Selection, read-only Properties, net highlighting, measuring, find, and cross-probing
  between schematic and PCB.
- The dockable shell and the full keyboard system. Commands that don't exist yet appear
  greyed out in their correct place.

Order: shell, schematic, PCB, libraries, cross-probing.

**Done when** every sample opens without errors, drawings match reference images, and an
Altium user can get around without instructions.

#### Results

- **Files:** all 326 samples open, from five sources and several Altium versions.
- **Drawing:** compared with PDFs that Altium itself exported, which three of the projects
  publish. Sheets match closely after correcting details such as sheet entry shapes, pin arrows
  and the title block. Boards have no such reference yet, and were checked by eye.
- **Nets:** nets traced from the wires match the ones stored in the board: 58 of 58, 25 of 25,
  and 37 of 41, where the other four really differ between the two files.
- **Cross-probing:** all 218 parts and 642 pins of the ODrive project are found on its board.
- **Speed** on an M2, with real boards of up to 200,000 shapes: 60 fps, 2 ms to draw, and 9 ms
  from a click to its selection being drawn. Boards open in about 50 ms.

Still missing from the viewer:

- The Navigator and net highlighting show one sheet's nets at a time, though projects are now
  compiled as a whole.
- Net names on tracks, text in picture frames whose file is missing, and the date in the title
  block.
- Board text uses our own stroke font. Its widths follow measurements, but the letter shapes
  are not Altium's.
- Component variants, and older ASCII files.

### 2. Library editor

This is the first milestone that writes files. Libraries come first because the documents
are small and self-contained.

- Transactions, undo, editable Properties, clipboard, move/rotate/mirror, snapping, save.
- **Symbols:** pins, graphics, multi-part components, parameters, footprint links, the
  SCH Library panel.
- **Footprints:** pads (including slots, custom shapes and pad stacks), tracks, arcs,
  regions, text, reference point, the PCB Library panel. STEP models are kept but not
  drawn yet.
- New libraries from scratch, and copying components between libraries.

**Done when** new and edited libraries pass every check in
[Checking saved files](#checking-saved-files-without-altium).

#### Results

- **Every edit on every sample.** Placing, moving, turning, mirroring, changing, deleting and
  adding were each tried on every symbol and footprint library in the samples. The result
  must save, follow the same rules as Altium's own files (counts, positions, lists), change
  nothing outside the edited component, and return to the original bytes when undone.
- **Every object in every sample footprint** was turned and mirrored, and lands where it should.
- **New footprint objects** match Altium's records in every byte that never varies in the samples.
- **Another reader,** the `altium` crate's own, sees the same changes.
- **Speed:** 1 to 13 ms for an edit in the largest sample libraries.

Check 3 of [Checking saved files](#checking-saved-files-without-altium) is only partly done.
AltiumSharp and KiCad's importer haven't read these files, because neither is installed here.

Known differences and gaps:

- Pads with a different size or shape on each layer, and custom pad shapes, are kept and can be
  moved, but those sizes and shapes can't be changed.
- 3D bodies can be moved and their heights changed, but not placed. Their models aren't drawn.
- No symbol or footprint wizards, IEEE symbols, Paste Array, alternate display modes or pin
  functions yet, and no aligning.
- "Always Show Comment/Designator" isn't saved with the library, because none of the samples
  show how Altium stores it.
- Libraries are files. Altium 365 workspaces, which its documentation now starts from, are not
  planned.

### 3. Schematic editor

- Place parts from libraries; wires, buses, junctions, net labels, power ports, ports,
  sheet symbols, directives and harnesses.
- Dragging with connections kept, smart paste, find similar objects, annotation.
- Project compile into a netlist, including hierarchy, multi-channel naming and net scope.
- Electrical rule check in the Messages panel; BOM; PDF.

**Done when** the netlist of each multi-sheet sample project matches the nets stored in
its own `.PcbDoc`, and edited sheets pass the saved-file checks.

#### Results

- **Netlists:** the four sample projects have 520 nets on their boards, and every one has the same
  pins when compiled from the sheets. That covers hierarchy, buses, harnesses, repeated sheets and
  numbered local nets. 498 have the same name too. The others mostly come from labels that were
  renamed after the board was last updated.
- **Edited sheets:** every kind of change was tried on every sample sheet. Each result saves,
  follows the rules of Altium's own files and undoes to the original bytes. More than 500 parts
  placed from the sample libraries match the records Altium wrote for the same parts.
- **Dragging:** parts were dragged on every sample sheet, and none of their 2,856 connections was
  lost or shorted by a wire. A wire with no clear way is left loose instead.
- **Rule check:** Validate PCB Project uses the levels and connection matrix stored in the project,
  and Altium's wording. It takes under 5 ms on the samples.
- **Annotation:** quietly, for all parts, or resetting them, in the project's own order.
- **Bill of materials:** lists all 206 parts of the ODrive board, leaving out only its net ties.
  Unlike a new report in Altium, it separates parts by value.

Not built yet:

- Placing harnesses, off-sheet connectors, directives, parameter sets and blankets. Existing ones
  are kept, and count when compiling.
- Smart paste and PDF. The bill of materials exports CSV only, with fixed columns.
- The rule check covers 17 of about 100 kinds of violation, plus the connection matrix. Bus syntax,
  harness types, models and differential pairs aren't checked.
- IEEE symbols are kept but not drawn.

### 4. PCB layout and sync

Sync comes first here because a layout needs its components and nets before routing.

1. **Editing and sync.** Object placement and movement, layer stack, board shape. The
   Engineering Change Order dialog in both directions, matching components by unique ID.
2. **Rules and checking.** Rule editor, rule query expressions, live and batch checks.
3. **Interactive routing.** Our own router: ignore, stop and walkaround first, then push,
   then hug and push. Vias, track widths, loop removal, dragging tracks. Differential
   pairs and length tuning last.
4. **Polygon pours.** Pour, repour, thermal reliefs, planes.

**Done when** a two-layer board goes from schematic to a routed board with no rule
violations, a separate brute-force clearance check agrees, and the file passes the
saved-file checks.

#### Results so far

- **Editing boards:** objects and components can be placed, moved, turned, flipped to the other
  side, changed and deleted. Tested on every kind of sample board; each edit undoes exactly.
- **Compared with Altium:** components moved by us onto another placement of the same footprint
  match Altium's records there for 99% of pads, 98% of tracks, and all vias and arcs.
- **Sync:** Design, Update PCB Document compares the schematic with the board and lists the
  differences as an Engineering Change Order. After making them, all four sample boards match their
  schematics, and undoing gives the original bytes. An empty board fills with up to 217 components
  in 0.2 s. Footprints placed from the sample libraries match Altium's records for 94% to 100% of
  pads, vias, tracks and arcs.
- **Connection lines:** drawn for whatever isn't routed. The finished sample boards have none, and
  one that was given up half way has 411.
- **Rule check:** clearance, shorts, unrouted nets, widths, hole sizes, annular rings, hole to hole
  and antennas, by the board's own rules, priorities and scope expressions. It finds every violation
  of these kinds that Altium stored in the samples, more than 300 in all, and nothing else where
  Altium had checked. It takes at most 85 ms.
- **Interactive routing:** `P, T` routes in 45 degree steps from pad to pad, with sizes from the
  rules. It ignores obstacles, stops at them, walks around them, or pushes other tracks aside
  (`Shift+R`), changes layer through a via (`*`), and takes back the last piece with Backspace.
  Poured copper is no obstacle, because it makes way when it is poured again. Routes keep the
  clearance to the edge of the board if there is a rule for it.
- **Dragging tracks:** with the mouse or `M, D`. Neighbours keep their directions, and other tracks
  are pushed aside.
- Routes, pushed and dragged tracks are checked against every piece of copper by a separate
  calculation, and 116 edits that push others with the full rule check. None adds a violation or
  leaves something unconnected.
- **Not yet:** pushing vias, removing loops, dragging the ends of tracks and vias, tracks that
  follow a component, differential pairs and length tuning.
- **Polygon pours:** `P, G` draws one, and `T, G, A` fills all of them again. The copper keeps the
  clearances of the rules, connects pads with spokes where the rules ask for that, and leaves out
  narrow necks, small islands and dead copper. On six sample boards, the copper of each net and
  layer matches what Altium stored by 98.4% to 100%, and filling a whole board takes 0.02 to 0.4 s.
- **Not yet:** filling polygons by themselves after a change, hatched polygons, polygon cutouts
  from the menu, reshaping polygons, the polygon manager, shelving, a rule editor, the other kinds of rule (silkscreen, solder mask, lengths,
  differential pairs, component spacing), checking while editing, updating the schematic from the
  board, component classes and rooms from sheets,
  angles between quarter turns, layer stack, board shape, copying components, and swapping paired
  mechanical layers when flipping.

#### Routing

We write our own router and use no KiCad code. KiCad's router is mature, but it feels like
KiCad, has no hug and push mode, and would force Altidumb under the GPL.

Pushing tracks well is the hardest feature in this plan. To limit the risk:

- The router sits behind one interface, so it can be replaced.
- Walkaround routing is useful by itself and ships first.
- Push mode is judged on a fixed set of recorded routing tasks, with no clearance
  violations allowed, and stays off by default until it passes.
- The design comes from published papers and Altium's public documentation of how each
  mode behaves. [Topola](https://codeberg.org/topola/topola), an MIT-licensed router in
  Rust, is worth studying; it is early and routes at any angle.

### Later

**On hold:** a browser version, for example on Cloudflare. Decided by the owner, 2026-12-27.

Gerber, drill and pick-and-place output is the first item: until then, manufacturing
a board made in Altidumb can't be sent to a manufacturer that needs them. Then Linux and Windows builds, 3D view with STEP models,
variants, output jobs, and ASCII files. Simulation, Draftsman and Altium 365 are not
planned.

## Testing

- **Fidelity:** the no-edit and one-edit tests above, on every sample, on every change.
- **Documentation:** for each feature, follow the matching page of Altium's public
  documentation step by step. Every step must work, or be listed as a known difference. We
  link to those pages and don't copy them.
- **Drawing:** scenes rendered to PNG and compared with approved images. References are
  AltiumSharp's renderings and the PDFs that open hardware projects publish.
- **Tools:** recorded input sequences run without a window, checking the resulting design.
- **Broken files:** damaged input must give an error, never a crash.

### Checking saved files without Altium

We cannot confirm that Altium accepts our files, and the README must say so. Instead:

1. **Change as little as possible.** Edited files keep Altium's own bytes everywhere
   except the edited records.
2. **Follow real examples.** Each new record is compared, field by field, with records of
   the same kind that Altium saved in the sample files. New documents start from the
   blank templates in AltiumSharp.
3. **Cross-check with other readers.** AltiumSharp and KiCad's importer must read the file
   and see the same design. Both are more forgiving than Altium may be.
4. **Limit what is allowed.** An object type can be edited only once it passes 1 to 3.
   Until then it can be viewed but not changed.
5. **Always back up,** so a bad save can be undone.

## Biggest risks

| Risk | Response |
|---|---|
| A saved file looks fine here but Altium rejects or misreads it | Can't be ruled out without Altium. Reduced by the saved-file checks and backups |
| Push-and-shove routing is a project in its own right | Ship walkaround first; push stays off by default until it passes its tests |
| Rule queries are a small language with many functions | Support the common ones; keep and flag the rest rather than ignore them |
| Pours differ slightly from Altium's | Keep Altium's stored copper until something forces a repour |
| Text widths differ because fonts differ | Draw our own stroke font to matching widths; use system TrueType fonts |

## Decisions

| Decision | Choice | Status |
|---|---|---|
| Altium software | Never used | Decided by the owner, 2026-12-27 |
| Router | Write our own, no KiCad code | Decided by the owner, 2026-12-27 |
| Licence | MIT or Apache-2.0, at the user's choice. No GPL code or dependencies | Decided by the owner, 2026-12-27 |
| File I/O | Decode with altiumrs, save with our own `altium-io` | Decided by milestone 0 |
| Drawing | WebGL2 in the webview, tools in Rust | Decided by milestone 0 |
| Interface | React with dockview | Built in milestone 1 |
| Altium version to match | Current release for behaviour; keep each file's existing format version when saving | Proposed |
