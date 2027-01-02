# Architecture

```
ui/  TypeScript, React, dockview             Rust
+--------------------------------+          +-----------------------------------------+
| menus, panels, dialogs, tabs   |          | src-tauri   commands, open files        |
| commands and keys              |  JSON    |   |                                     |
| tools: ask for points,         | -------> |   v                                     |
|   show previews                |          | crates/engine   documents, edits, undo, |
| canvas: WebGL2, camera, cursor | <------- |   |     nets, rules, routing, pouring    |
+--------------------------------+  binary  |   v                                     |
                                  drawings  | crates/scene      shapes to draw        |
                                            | crates/altium-io  lossless files        |
                                            | crates/altium     decoding (vendored)   |
                                            +-----------------------------------------+
```

**There is one copy of a design, and it is in Rust.** The interface holds none. It sends commands,
and gets drawings and panel contents back. So everything about a design can be tested without a
window.

## Crates

| Crate | What it does |
|---|---|
| `altium-io` | Takes a file apart into streams, records and fields, and puts it together again byte for byte. Knows nothing about meaning. **The only way files are saved.** |
| `altium`, `altium-derive` | A copy of [altiumrs](https://github.com/korbin/altiumrs). Decodes files into typed objects for drawing and checking. Never used to save. Its own [README](../crates/altium/README.md) lists what we changed |
| `scene` | Turns lines, arcs, areas and text into shapes for the GPU, packs them for the interface, finds what is under a point, and draws PNGs without a window |
| `engine` | Everything about designs. See below |
| `altidumb` (`src-tauri`) | The app: open files, commands for the interface, the macOS menu |

## How a file is held

```
bytes --altium_io::Package--> streams --altium--> typed objects --board.rs / schematic.rs--> Page
                                 ^                                                            |
                                 +------------- Edit changes records in the streams <---------+
```

- `Package` is the file: a map from stream names to bytes. It stays in memory as it was.
- `Document` is what is shown: one or more `Page`s (sheets have one, libraries one per part).
- A `Page` is never changed. It has a `Scene` to draw, `objects` (kind, name, owner, net and
  record), `nets`, `layers`, and a `PageContent` that answers questions needing the file's own data.
- Every shape in a scene has the number of its object, which is how clicking works.

## How an edit works

1. The interface sends an `Edit` (`edit.rs`), such as `Transform`, `Place` or `Route`, with object
   numbers of the page it knows.
2. `Editor::apply` hands it to the `Editable` for the kind of file:

   | File | `Editable` | Records are changed in |
   |---|---|---|
   | `.SchLib` | `Library<Symbols>` in `symbol_library.rs` | `symbol/` |
   | `.PcbLib` | `Library<Footprints>` in `footprint_library.rs` | `footprint/` |
   | `.SchDoc` | `SheetFile` in `sheet_file.rs` | `sheet/` |
   | `.PcbDoc` | `BoardFile` in `board_file.rs` | `pcb/` |

3. That changes records and puts the changed streams into a `Transaction`. If anything fails, all
   of it is taken back.
4. The transaction becomes one undo step: the streams before and after.
5. The page is built again from the new streams, and an `Outcome` says which objects to select.

`Editor::preview` does steps 2 and 3 on a copy and draws only what is new. Tools call it on every
pointer movement, so it has to take milliseconds.

## The engine by subject

**Schematics.** `schematic.rs` draws sheets and symbols. `nets.rs` traces nets on one sheet.
`compile.rs` joins the sheets of a project into a netlist: hierarchy, channels, buses,
harnesses, net names. A sheet is in channels if one symbol repeats it, or if several symbols use it. Each use is
a `SheetInstance` with names of its own. `check.rs` (validation), `annotate.rs` and `bom.rs` work on that.
`project.rs` reads project files, and `project_options.rs`, `project_files.rs` and `variants.rs` change single
lines of them.

A sheet is in two streams, because harnesses have their own. `sheet::Sheet` has all records in one list,
harnesses last. On a page, their record numbers are marked (`sheet::HARNESS`), and `Sheet::place_of` turns
them into places in the list.

**Designs from KiCad.** `kicad/` reads KiCad 6 and later, from its published description only. `nodes.rs` reads the
brackets, `settings.rs` the project, and `names.rs` turns KiCad's marks in names into Altium's. What can't be kept is
counted as a `Loss` and told in Messages.

- *Sheets:* `project.rs` finds all sheets, and `sheet.rs` and `symbol.rs` draw them with the records that the editor makes
  as well. KiCad gives the parts of a sheet other designators each time the sheet is used, so each use becomes a file.
  Bundles such as `USB{DP DM}` become harnesses, with their connectors in a column beside the sheet. Symbols of supplies and
  global labels become power ports, which connect everywhere.
- *Boards:* `board.rs` makes `pcb::Imported`: finished records with their nets by name. `pcb/import.rs` puts those into an
  empty board in one go. Drawings on copper have no net in KiCad, so what touches is joined and gets the net of its pad.
  Silkscreen and spacing rules get KiCad's limits, because those of an empty board would find what nobody asked for.
- *Together:* the sheets are compiled first. The board then gets their names for nets and their ids of parts, so that
  *Update PCB Document* has nothing to do. `tests/kicad.rs` checks that. It is the best test there is of both halves.

Altium's ports connect at **both** ends. Where the far end of an imported port would touch something, the port is longer.

**Boards.** `board/page.rs` makes the page of a board or footprint, and `board.rs` says what is on it. `board/lists.rs` reads
the records, `board/draw.rs` draws them, `board/outlines.rs` has them as plain geometry, and `board/sections.rs` is what Properties says. `copper.rs` is all copper as
plain geometry in mils, with an `Index` for finding neighbours, `groups` for what is connected and
`missing` for connection lines. Under `board/`:

An edit makes a new page, but most of it is taken over from the page before (`Kept` in `board/page.rs`):

- Records are in one list for each kind (`Lists`). Only lists whose streams have changed are read again. `list_of` says which
  list a stream belongs to. A stream that isn't named there isn't read at all.
- Each kind of object is drawn by itself, with numbers from 0 (`Sheaf`). `KINDS` says which lists a kind depends on. **If you
  make the drawing of a kind depend on something else, add that there.** Otherwise the board looks right only after it is opened
  again. `tests/drawn_again.rs` finds that.
- Planes stay if nothing on them has changed (`Planes::new`).
- Panels are always made from scratch, because they depend on other files.

| File | What it does |
|---|---|
| `rules.rs` | Design rules, their priorities, and the scope language (`InNet('GND') And IsVia`) |
| `drc.rs` | The batch rule check. `Check` also answers "which rule applies between these two?" |
| `mask.rs` | Openings in solder and paste masks, and the checks of mask and silkscreen |
| `spacing.rs` | Checks that components have room |
| `route.rs` | Finds a path for a track: straight, stopped, or around things by a grid search |
| `push.rs` | Moves other tracks away, and drags tracks. `Layout` knows which tracks go together |
| `attached.rs` | Tracks that follow what is dragged, around what is in the way, and old tracks that a new route makes needless |
| `pairs.rs` | Routes both nets of a differential pair, as one wide track that is split |
| `length.rs` | How long nets are, the rule for matched lengths, and bends that make tracks longer |
| `pour.rs` | Fills polygons, with areas or with tracks |
| `teardrops.rs` | Where teardrops go, how they look, and which ones have lost what they belonged to |
| `planes.rs` | Internal planes: their parts, their copper, and what they connect. They have no objects, and aren't in `Page::copper` |
| `plane_rules.rs` | The rules about planes: the clearance between the parts of a split plane, and to the edge of the board |
| `fabrication.rs` | Decides what goes on each layer of the output, and writes drill files and part positions |
| `gerber.rs` | Writes Gerber X2, and knows nothing about boards |
| `solid.rs` | The board and its 3D bodies as flat shapes with heights, for the 3D view, and where the models of parts go |

**3D models.** `step/` reads STEP files (ISO 10303) into triangles, and knows nothing about boards. `records.rs`
takes the text apart, only as far as needed, because models can have hundreds of thousands of records.
`curves.rs`, `spline.rs` and `surfaces.rs` are the shapes. `faces.rs` cuts a face into triangles in the flat
coordinates of its surface; most of the care is for faces that go all the way around. `mod.rs` puts
assemblies together. A face that can't be drawn is counted in `Model::missing`, and there are none in the
samples.

**Wizards.** `wizard/` turns a description into edits, and knows nothing about files. `ipc.rs` has the calculation
of IPC-7351, `package.rs` the kinds of package, `drawn.rs` footprints from the
pads of a drawing, which the MCP server uses, and `symbol.rs` the layouts of symbols. `Edit::AddDesigned` makes a
component from the edits, as one step. The interface shows a picture of the same thing while somebody types. Common sizes
to start from are in `ui/src/packages.ts`, and reading pasted tables of pins in `ui/src/pins.ts`.

**STEP models in files.** `footprint/model.rs` puts a model into a library or board, and works out the outline and the
heights of its body. `Format::finish` does that again after a body was turned or raised.

**Writing STEP files.** `step/write.rs` makes solids from outlines with a height, and puts whole STEP files into one
assembly by giving their records other numbers. It knows nothing about boards. `board/export.rs` decides what goes into it.
Each shape in a file can have units of its own, which `step/mod.rs` reads for each.

**Between sheets.** `sheet/hierarchy.rs` makes a symbol from ports and the other way around. `sheet/values.rs` is the table of
parts for the Parameter Manager and the Footprint Manager, and `sheet/replace.rs` Replace Text.

**Dimensions on boards.** `pcb/dimension.rs` works out the lines, arrows and text from a record, and changes records.
`board/dimensions.rs` draws them.

**Pictures on sheets.** The window reads a picture and turns it into a bitmap (`bitmaps.ts`). `sheet/pictures.rs` puts that in
`/Storage`, once for each picture, and takes it out when nothing shows it any more.

**Cross Select Mode.** `selectElsewhere` in `app.ts` runs after each selection, and asks the command `counterparts` what is the same
in the other open documents.

**From a project back to libraries.** `sheet/library.rs` makes a symbol from a part, and `pcb/library.rs` a footprint
from a component. Both give a `Clipboard` that `Editor::library_of` pastes into a new library. What a component needs from
its file goes along in `Carried`: 3D models, and what the numbers of fonts mean.

**Schematic to board.** `pcb/sync.rs`: `wanted` says what a board should have according to the
netlist, `Board::compare` finds the differences, and `Board::synchronize` makes them. Synchronizing skips what it can't do, so
always ask `Editor::problems_of` first, with exactly the changes that were chosen. A netlist lacks what is on sheets that can't
be read: ask `obstacle` before you change a board by it, and `incomplete` (`commands::complete` in the program) before you make
anything else of it.

**Copying on boards.** `pcb/copy.rs` copies objects with all that other lists say about them, and components
with their 3D models. It also places components by hand.

**Outlines of polygons.** `pcb/contour.rs` reads corners and arcs, moves them, and writes only what
changed. Some files have corners twice, 0.0001 mil apart, so never take a direction from a short side.

**The shape of a board.** `pcb/shape.rs` writes the border into every place that has it. `pcb/regions.rs` reads the regions
with their layer stacks, and keeps bending lines on the board when its shape changes.
`pcb/trace.rs` puts tracks and arcs along the shape, also beside it, as a milling tool goes. `pcb/body.rs` and
`board/face.rs` take the shape from a 3D body, and `board/whole.rs` says what is on a board and moves with it.

**The layer stack.** `pcb/stack.rs` and `pcb/stack_xml.rs` read and write it in all of the ways that files
have it at the same time. [FILE_FORMAT.md](FILE_FORMAT.md) describes them.

**Board to schematic.** `back.rs` takes the same list of changes, and says what to change on which sheets
instead: designators, comments and footprints. `swap.rs` adds pads that only exchanged their nets, which it
explains by net labels that change places, by pins that do so on their symbol, or by another part of the
component. A sheet with several channels is one file, so a change has to be the same in all of them. Each
`BackChange` says which of the board's changes it settles. `differences.ts` makes one row of those, so that
half of a swap can't go one way and half the other.

**What is in front.** Symbols and drawings on sheets are drawn in the order of their records, so `restack` in
`symbol/mod.rs` and `sheet/mod.rs` moves records. Everything electrical on a sheet is in front of its drawings.

**Panels.** The `altium` crate puts the boards of a panel into its own `Document`, so nearly everything here
sees one large board. What comes from another file has no `record`, and `array_of` says which array it is in.

**Lists in panels** are `panels/Table.tsx`, which sorts by a click on a header and finds what is typed.

**The List panel** uses `Page::table`. Cells with the same name and field share one column definition,
including the net menu. `PageContent::fill_choices` adds that menu once per column or Properties selection.
`objectList.ts` filters and sorts the whole table before taking a page for `ListPanel.tsx`. The MCP server
uses `Page::listed` for a limited number of rows with their own fields.

**The page for soldering by hand.** `board/soldering.rs` fills `board/soldering.html`, which has its own style and script and
asks nothing from a network. `scene/src/svg.rs` draws shapes for browsers. Escape every name that you add with `plain`.

**Finding components.** `find.rs` lists what many libraries have without drawing it. `ui/src/find.ts` searches the list.

**PDFs.** `print.rs` decides which pages there are and what is on them. `scene/src/pdf.rs` writes any scene,
and has no font: letters are drawn as areas, and `Scene::words` says what they say, so that a PDF can be
searched. If you draw text in a new place, add its words too. A drawing that needs several sheets of paper is in the file
once, and each page shows a part of it. Print writes such a PDF to the program's cache folder and opens it.

**Draftsman documents.** `draftsman/` has them. `facts.rs` is what a drawing knows about its board: its own copy, in the file.
`board/drawing.rs` takes the same from a board, and `import.rs` writes it into the document. So views never look at the board
itself. `draw.rs`, `views.rs`, `assembly.rs`, `tables.rs` and `notes.rs` draw a sheet, `sections.rs` has the properties, `change.rs` the edits,
`new.rs` and `place.rs` new objects, `projected.rs` detail, component, isometric and realistic views, and `start.rs` the layouts of new documents. New elements are written as plans: short texts that
`plan.rs` turns into XML. What a plan names has to be in a sample.

`board/seen.rs` draws 3D shapes as lines and leaves out what is hidden. It fills a picture of depths, and keeps the pieces of edges that
are in front there. Parts get their outlines this way when a drawing is made or brought up to date, which takes up to some
seconds on a large board. Isometric views are only calculated for the sides that the drawing has.

**Commands of the window.** They are plain functions with `#[tauri::command]`, never `(async)`. `guarded` in `src-tauri/src/lib.rs` runs them
beside the window, and turns a panic into an error for whoever asked. Only those in `AT_ONCE` run one after the other.

**Numbers from files.** Any of them can be wrong, on purpose too. Read a count with `fields::count`, unpack with `Budget`, and give
each loop, recursion and allocation that depends on a file a limit. `tests/tampered.rs` tries this.

**What belongs to internal planes.** `pcb/planes.rs` keeps the record of each part, the pullback lines and
the name of the net in step. `BoardFile::apply` calls it after an edit that changes the planes
themselves, so edits don't have to. Teardrops whose pad, via or track has changed go at the same place.

**Lists that name records by position.** `pcb/lists.rs` keeps them in step. If you add a kind of record
that can come and go, look there first.

**All editors.** `align.rs` works out how far each object goes when some are lined up. Each kind of
file says what moves as a whole (`Unit`), and makes the moves as one `Edit::Arrange`. An `Edit` is
one undo step, so whatever moves several objects by different distances needs an edit like that.

### Units

Mils as `f64` everywhere outside of records. Records have integers of 1/10000 mil
(`symbol::raw` converts). The y axis points up. Angles are degrees, counterclockwise.

## The interface

| File | What it does |
|---|---|
| `api.ts` | One typed function for each Rust command. Mirrors `src-tauri/src/commands/` and the engine's `Edit` |
| `app.ts` | Open documents, the project, messages. `change()` makes an edit and shows the result |
| `space.ts` | `Space`: one open page. Camera, layers, selection, highlighting, and asking the user for a point (`choose`). Keeps clicks and keys that come before a tool is ready |
| `violations.ts` | Checks boards after every change, works out what is new, and draws markers |
| `stack.ts`, `pairs.ts` | Adding, removing and moving layers of a stack; finding differential pairs by name |
| `settings.ts` | What the user chose in Preferences. Add a field there, a default, and a line in `PreferencesDialog.tsx` |
| `defaults.ts` | What new objects start with. `fieldsOf` in `tools/items.ts` uses it, and adds to it what is chosen with Tab |
| `polygons.ts`, `planes.tsx` | The order polygons are poured in; choosing the net of a plane |
| `tools.ts`, `tools/` | What happens while something is placed, moved, routed or dragged |
| `commands.tsx` | Everything menus and keys can do, by name, and in which documents |
| `menus.ts` | The menus. `&` marks the letter that chooses an item |
| `keymap.ts` | Shortcuts, from Altium's documentation |
| `renderer.ts` | WebGL2. `Ghost` is a drawing that follows the pointer |
| `shortcuts.ts` | The list in Help, Shortcut Keys. It is made from the menus and `keymap.ts`, so there is nothing to add |
| `partvalues.ts` | What the Parameter Manager and the Footprint Manager do with their table |
| `looks.ts` | Colors of solder mask, print and metal in 3D |
| `projectfiles.tsx` | New projects, and adding and removing their files |
| `solid.ts` | Boards in space, without anything that needs a browser: the triangles, the `Camera`, and which part is at a point. Tested in `ui/test/solid.test.ts` |
| `stage.ts` | Draws them. Layers are the same shapes as in 2D, on the face of the board that is seen |
| `panels/`, `*Dialog.tsx` | Panels and dialogs |

In 3D, `Space.camera` is set. Positions given to and by `Space` are then those on the side of the board that
is seen, so that most code needs to know nothing about it. Tools need the drawing, so `choose` goes back
to 2D, at the same place.

`signal.ts` has a small observable value. Components call `.use()`; other code reads `.value`.

A tool is an `async` function that asks for points in a loop:

```ts
export async function placeThings(space: Space) {
  const going = space.startTool();           // ends whatever tool was active
  while (going()) {
    const at = await space.choose("Place Thing", { snap: true });
    if (!at) break;                          // right-click or Esc
    await change(space, () => ({ type: "place", item: { kind: "thing", points: [at] } }));
  }
  if (going()) space.stopTool();
}
```

### Version control

`src-tauri/src/git.rs` runs the `git` program that is installed, so that settings, credentials and large files work as they do
elsewhere. That file only reads. Its first lines say how it keeps a repository from starting programs. `ui/src/versions.ts`
asks again when files are opened or saved, and when the window gets the focus. An old revision is a document without an
editor (`Workspace::show_as`), so nothing can change it.

`git/change.rs` does everything that changes a repository. Keep to these rules when you add to it:

- **A repository can't be trusted.** Git starts hooks, filters and other programs that a repository names, and a project can
  come from anybody. `programs()` lists them, the interface asks the user once for each (`allowedFor` in `versions.ts`), and
  every function that writes refuses to work if one isn't in `allowed`. A hook is listed with a checksum, so that it is asked
  about again when it changes. Settings that are known to be harmless are left out: add to that list only if you are sure.
- **Designs are never merged.** If both sides changed a design file, `pull` changes nothing and returns `Choose`.
- **Nothing is forced.** There is no forced push, no discarded commit, and no stash.
- **What a file had before goes to its `History` folder** when it is put back to a revision.
- **Save first.** Functions in `versions.ts` that replace files ask about changes that aren't saved.

`crates/engine/src/compare.rs` compares two states of a document. It finds which objects belong together, lists what differs,
and makes one drawing of both states, which opens as a read-only document. `DifferencesPanel.tsx` shows the list.

Other programs change files too. `Workspace::changed_outside` finds those that aren't as they were read or saved. The
interface (`noticeOutside` in `app.ts`) reads them again, unless they have changes here. Then it warns, and asks before saving.

### Texts and languages

The interface is in English, Australian English, German, Spanish, French, Brazilian Portuguese, Ukrainian, Chinese, Japanese and Korean. The English
text itself is the key, so code stays readable, and a text without a translation appears in English.

| For | Use, from `ui/src/language.ts` |
|---|---|
| A text | `t("Place Track")`, or `t("Open {file}", { file })` with something to fill in |
| A number of things | `plural(count, "{count} net", "{count} nets")` |
| What the engine says: errors, violations, names of steps | `told(message)`. It finds the text that fits, and translates what is filled in |
| An entry of a menu | `item("&Track", ...)` as before. The letter after `&` stays the same in every language |
| A name of a property, and one of its choices | `rowName`, `choiceName`. They leave names from files as they are |

- **Never translate what a file says**: names of nets, layers, parts and parameters.
- **The engine speaks English.** Its texts are listed in `ui/src/languages/engine.txt`, with `{...}` for what is filled in.
  `cargo test -p engine --test texts` says if one is missing.
- `node scripts/texts.mjs` lists what each language lacks, and what nobody uses any more. `npm test` fails until all have all.
- Texts are read once, when Altidumb starts. So `t` also works outside functions, and a new choice counts from the next start.
- To add a language, put `ui/src/languages/CODE.json` next to the others, and add it to `LANGUAGES` and `FORMS`.

## Adding a command, from top to bottom

As an example, "Repour Selected" took these steps. `git show e46dc2a` has all of it.

1. **`edit.rs`:** a variant `Edit::Repour { objects }` with a doc comment, and its name for the Undo
   menu in `label()`.
2. **`board_file.rs`:** a match arm in `change` that does it. `preview` runs the same code. Sheets
   refuse edits they don't know, but `symbol_library.rs` has a list without a catch-all, so add it
   there too. If it names objects, add it to `objects_of` in `library.rs`.
3. **A test** in `crates/engine/tests/` that applies it to real boards, checks the result, and that
   undo gives the original bytes.
4. **`api.ts`:** the same variant in the `Edit` type. Only something that isn't an edit needs a new
   command in `src-tauri/src/commands/`, `lib.rs` and `api.ts`.
5. **`commands.tsx`:** `"polygons.repour": { edits: "board", run: ... }`. A test finds commands by this
   pattern, `"name": {` or `"name": helper(`.
6. **`menus.ts`:** the item where Altium has it, with Altium's letter. It was there already, greyed
   out, because it had no command.
7. **`keyboard.test.ts`:** a line for the letters Altium documents.

**A new kind of object to place** needs `ItemKind` in `symbol/new.rs`, how it is made in
`footprint/new.rs`, `sheet/new.rs` or `symbol/new.rs`, `ItemKind` in `api.ts`, its name in `NAMES` and
`placePath` or `STEPS` in `tools/draw.ts`, and a line in the lists of kinds in the tests. `git show 0448d5a`
is an example.

## Speed

Measured on an M2 with 8 GB. Please keep it that way.

| | |
|---|---|
| Panning and zooming | 60 frames a second with 200,000 shapes |
| Opening a board | about 50 ms |
| Preview while a tool is active | aim for 16 ms; the worst route takes 0.2 s |
| Rule check | 0.1 s on usual boards, 0.4 s on the largest samples. It runs beside other work |
| Pouring a whole board | 0.4 s at most on the samples |

**The window keeps the drawing it has.** After an edit, `page_scene` compares the new page with the one it sent last, and
sends only the difference: 15 KB instead of 47 MB on the largest sample. `crates/scene/src/changes.rs` writes that and
`ui/src/scene.ts` reads it. Layers without changes stay on the graphics card.

`npm run bench -- FILE` measures drawing. It opens a window, which must stay visible.
