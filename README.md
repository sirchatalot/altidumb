# Altidumb

**Altium for the modern age. Built to be as fast as you are.** A clean-slate reproduction of the
schematic and PCB editor, open source and made for more than one platform.

When your $6k/year subscription software can be replaced by a $20 AI plan in a weekend, you had better
reassess where your value lies.

Altidumb opens your `.PrjPcb`, `.SchDoc`, `.PcbDoc`, `.SchLib`, `.PcbLib` and `.IntLib` files, edits them
in place, and saves them in the same format. The menus, hotkeys and panels are the ones Altium users
know. `Ctrl+W` starts Interactive Routing on a board and places a wire on a sheet.
`P, T` routes and `T, G, A` repours. It is written from public documentation, without any of
Altium's code or artwork.

It also imports projects from KiCad 6 and later, with their sheets and board: *File, Import Wizard*.

![Dragging an FPGA schematic symbol, live-highlighting nets, routing a differential pair around vias, and orbiting the 6-layer Titan board in 3D](docs/images/kiwi-demo.webp)

*Dragging a multi-pin FPGA symbol with attached wires, live-highlighting nets, routing a differential
pair around vias, and orbiting in 3D on the 6-layer [Titan](https://github.com/jsloan256/titan) board —
recorded on an M2 MacBook Air with 8 GB of RAM. Board by jsloan256, CC BY 4.0.*

## Speed vs. KiCad

Measured on the 6-layer Titan board (215 components, 259 nets, 1,217 pads, 835 vias, 6,050 tracks)
on an Intel UHD Graphics 600 Linux machine (4 cores, vsync off; full methodology and caveats in
[#23](https://github.com/sirchatalot/altidumb/issues/23)):

| Operation | KiCad 9.0.2 | Altidumb (pre-0.8.1) | Faster |
|---|---|---|---|
| Open board | ~24 s | < 10 s | **> 2×** |
| Switch to 3D | 3.9 s | 0.9 s | **~4.3×** |
| 3D wheel zoom | 17.4 fps (58.4 ms) | 33.3 fps (27.3 ms) | **~1.9×** |
| 3D rotate | 22.4 fps (44.6 ms) | 38.2 fps (24.8 ms) | **~1.7×** |
| 3D pan | 23.0 fps (43.1 ms) | 38.0 fps (26.3 ms) | **~1.65×** |
| 2D pan (whole board) | 26.0 fps (38.5 ms) | 31.1 fps (31.5 ms) | **~1.2×** |
| 2D pan (zoomed in) | 25.0 fps (40.0 ms) | 23.0 fps (43.1 ms) | KiCad ~8% |

*In **0.8.1**, Altidumb's 2D pan got another **2.4–3.4× faster**, 3D rotate **1.2–1.5× faster**, and
hit-testing **37× faster** on the same board (measured before/after on Apple Silicon; not yet re-run
on the Intel Linux machine).*

![The ODrive v3 board open in Altidumb](docs/images/board.jpg)

![The same board in 3D](docs/images/board-3d.jpg)

*The [ODrive v3](https://github.com/odriverobotics/ODriveHardware) board, by ODrive Robotics, MIT
licensed.*

Built with Rust and Tauri. **[Download it](https://github.com/sirchatalot/altidumb/releases)** for macOS,
Windows and Linux. Available in English and 10 translations (German, Australian English, Spanish, French,
Japanese, Korean, Brazilian Portuguese, Toki Pona, Ukrainian and Chinese). The Windows version has had limited
hands-on testing compared to macOS and Linux.

> [!WARNING]
> **Altidumb is young. Keep backups.** It is developed without Altium's software, so nobody has
> checked that Altium accepts the files it saves. Every save keeps the version before it in a
> `History` folder next to the file, up to 20 of them.

## Footprints from a screenshot

The vendor only has a drawing of the footprint? Take a screenshot, paste it into your AI, and get a footprint with the
right measurements, without working out pad centers by hand. Altidumb has a
[server for AI agents](docs/MCP.md#a-footprint-from-a-screenshot) (MCP) that makes this possible: the AI reads the
dimensions, and Altidumb draws the pads. An AI can misread a number, so compare the result with the datasheet.

## What works

| | |
|---|---|
| **Viewing** | Projects, sheets, boards and libraries. Boards and footprints in 3D (`3`, rotate with `Shift` + drag or trackpad drag on macOS), with the STEP models of their parts. Net highlighting, cross-probing, measuring, layers, Cartesian Grid Editor (`Ctrl+G`) and `G` grid menu, object snap cycling (`Shift+E`) |
| **Libraries** | Symbols and footprints: draw, edit, copy between libraries. Wizards for footprints by IPC-7351 and for symbols from a table of pins. STEP models. Libraries from the parts of a project |
| **Schematics** | Parts, wires, buses, labels, ports, sheet symbols, harnesses, off-sheet connectors and directives. Dragging keeps wires attached. Compiling with hierarchy and repeated channels, project options, variants, validation, annotation, bill of materials. Smart Paste |
| **Boards** | Placing, moving, flipping, copying, and turning by any angle. Linear dimensions. Updating from the schematic, and the schematic from the board, with a direction for each difference and an Engineering Change Order. Rooms and object classes. Interactive routing that walks around or pushes and replaces old routes, also of differential pairs, length tuning, dragging tracks, vias and components with their tracks, polygon pours, solid or hatched, the shape of the board and cutouts in it, panels of several boards, keepouts, teardrops, internal planes that can be split, the layer stack, and design rules that are checked while editing |
| **Output** | Gerber X2, drill, and pick and place files. Boards as STEP files. PDFs that can be searched. Draftsman drawings (`.PCBDwf`) for fabrication and assembly. [Compared with Altium's](docs/TESTING.md#what-the-tests-are-based-on) for the same boards, they match |
| **Git** | States of files in the Projects panel, and the revisions of each file. Commit, revert, tag, switch branches, fetch, pull and push. Compare two revisions of a sheet, board or library: what changed is colored in the drawing, and listed by components, nets, rules, layers and parts |
| **Your files** | What they say about you, also where nobody sees it (File, Personal Information). [A server for AI agents](docs/MCP.md) that can look at them, check them, and draw parts from a datasheet |

### Work with projects

File → New → Project adds `.PrjPcb` if you leave it off. Ctrl-double-click a sheet symbol
(Cmd-double-click on Mac) to open its child sheet. Use File → Close Project or right-click
the project in the Projects panel to close its documents. Other tabs stay open.

### Route and measure

On a board, press `Ctrl+W` and click a starting point. Press `Ctrl+W` again while routing to toggle
live clearance boundaries, `Shift+E` to cycle object snapping (*All Layers*, *Current Layer*, *Off*),
or hold `Ctrl` to temporarily inhibit snapping. Press `Tab` to pause Interactive Routing.
In Properties, set the track width, via diameter, hole size and conflict resolution mode. The
board’s rules supply the size limits. Choose **Resume Routing** to continue from the same point
or **Cancel** to continue with the previous settings.

Press `Ctrl+M` and click two points to measure the distance (snapping to pads, vias, track
endpoints and the active snap grid). Drag the results by the title
to uncover the board. Click **OK** to measure again or press `Esc` after **OK** to finish.
The lines stay on screen until you confirm **Clear all measurements** with `Shift+C` or close
the document. These temporary measurements are never saved to the file.

### Export drill files again

After NC Drill writes the new files, it moves obsolete drill files it recognises for the
same board to a new *Previous drills* folder beside the output folder. Check Messages for
their new locations and for files it could not identify before sending the output to a manufacturer.

### Edit several objects in the List panel

Press `Shift+F12`, choose a kind such as Track and click a column heading to sort the whole list.
Use *Choose Columns* to show, hide or reorder properties. *Automatic* shows a property when every
listed object has it. The page selector takes you through long lists, 100 rows at a time.

Click a cell and use Up and Down to move by one row, Page Up and Page Down to move by a page,
or Home and End to jump to the first or last row. Hold Shift to extend a selection across pages.
You can also drag across rows or Shift-click the last row. Ctrl-click (Cmd-click on a Mac) adds
or removes a row. With a cell focused, `Ctrl+A` selects every row that matches the current filter.

In *Edit* mode, press `F2` or Space on a shared property, or right-click and choose
*Edit*. Enter or a click outside the field applies the change to the selected rows in the current
filter, including rows on other pages. Esc cancels it. One Undo takes the whole change back.

## What doesn't, yet

- Pushing tracks aside with a differential pair, and tuning the length of both its tracks at once.
- Choosing alternate parts for variants.

The [roadmap](docs/ROADMAP.md) has the full list, sorted into tasks you can take.

## Build it

You need [Rust](https://rustup.rs) 1.101 or later, [Node.js](https://nodejs.org) 22.18 or later and,
on macOS, the Xcode Command Line Tools, on Windows, the Microsoft C++ Build Tools, or on Linux, the
development files of [WebKitGTK](CONTRIBUTING.md#getting-started).

```sh
npm install
npm run tauri build -- --no-bundle
./target/release/altidumb path/to/Project.PrjPcb
```

No Altium files at hand? `scripts/fetch-corpus.sh` downloads the open hardware projects we test with
into `corpus/`. Then open `corpus/odrive/v3/two_ax_PCB.PrjPcb`.

## Contributing

**Help is very welcome,** and you don't have to write code. Open your own files and tell us what looks
wrong. If you know Altium well, tell us where we differ.

| | |
|---|---|
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to help, set up and send changes |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Open tasks, including good first ones |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | How it fits together, and how to add a command |
| [docs/FILE_FORMAT.md](docs/FILE_FORMAT.md) | What we know about Altium's files |
| [docs/TESTING.md](docs/TESTING.md) | How we check things without Altium |
| [AGENTS.md](AGENTS.md) | For AI agents, and those who work with them |
| [docs/PLAN.md](docs/PLAN.md) | Goals, decisions and results |

## How it stays safe

A file is kept as its original records. An edit changes only the fields it is about, and everything
else is written back byte for byte, including what we don't understand. The tests try every kind of
edit on hundreds of sample files, compare the results with what Altium wrote, and check that undo
gives back the original bytes.

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer.

Altidumb includes a copy of [altiumrs](https://github.com/korbin/altiumrs), under the same licences,
for decoding files, and blank templates from [AltiumSharp](https://github.com/issus/AltiumSharp),
under the [MIT license](crates/engine/templates/LICENSE.txt).

Altidumb is an independent project. It is not affiliated with or endorsed by Altium. Altium and Altium
Designer are trademarks of their owner, and are named here to say which files Altidumb works with, and
what it is an alternative to.
