# Testing

## The commands

```sh
scripts/check.sh quick   # format, lint, types, altidumb and fast engine tests
scripts/check.sh         # everything (uses cargo-nextest when installed, else cargo test)
npm test                 # the interface's menus, keys and geometry
cargo test -p engine --test route -- --nocapture   # one file, with its measurements
```

Installing [`cargo-nextest`](https://nexte.st/) speeds up `scripts/check.sh` significantly by running
integration tests across binaries in parallel; the script detects it automatically and runs doctests
separately.

`cargo test --lib NAME --test FILE` runs nothing in FILE unless NAME fits there too: NAME filters both.

The Rust tests need sample files in `corpus/`: run `scripts/fetch-corpus.sh` once. They come from
AltiumSharp and five real projects, all MIT licensed and pinned to a commit.

KiCad projects are in `corpus/kicad`, for `tests/kicad.rs`. They have other open licences, which the script names.

Large boards are in `corpus/more`. Only `tests/more_samples.rs` uses them, and `tests/board_shape.rs` the flexible one,
unless `ALL_SAMPLES=1` is set.

The slow test files are `board`, `sheet` and `route`, at 30 to 60 seconds each. Run them at the same
time rather than one after another, but at most three at once on a machine with 8 GB.

## What the tests are based on

We can't open our files in Altium to see whether it accepts them. So the tests lean on what Altium
itself wrote into the samples:

| Question | How it is answered | Where |
|---|---|---|
| Do we keep what we don't understand? | Take every sample apart, put it together, compare all bytes | `altium-io/tests/corpus.rs` |
| Does an edit change only what it should? | Try every kind of edit on every sample, look at which records differ, undo, compare all bytes | `board.rs`, `sheet.rs`, `symbol_library.rs`, `footprint_library.rs` |
| Do new records look like Altium's? | Compare with records of the same kind in the samples | `sheet.rs`, `footprint_library.rs`, `pcb/compare.rs` |
| Are nets right? | Compile the sheets, compare with the nets in the board Altium made from them | `nets.rs`, `sync.rs` |
| Is the rule check right? | Compare with the violations Altium stored | `drc.rs` |
| Does the rule check still find everything? | Put each pair of copper objects just inside and outside the limit, try each kind of rule, and count the violations in each sample | `rule_guard.rs`, `board_safety.rs` |
| Are pours right? | Pour again, compare the area with Altium's copper | `pour.rs` |
| Are teardrops right? | Compare with the 201 that Altium made on one sample. On other boards, check that no rule is broken and nothing else changes | `teardrops.rs` |
| Is a PDF right? | Read it with a small reader that shares no code with the writer, draw its commands, and compare with the picture on the screen | `print.rs` |
| Are planes right? | Plot those of real boards and compare the area with Altium's plots; compare the records that belong to them. Put new ones into other boards, and compare each point with what the rules say | `planes.rs` |
| Can a board be made from our files? | Draw our Gerbers and Altium's with a reader that shares no code with ours, and compare the pictures. Compare holes and positions as numbers | `fabrication.rs` |
| Do copies and turned parts have the right copper? | Compare each piece with where a separate calculation puts it | `components.rs` |
| Do harnesses connect what they should? | Draw them on new sheets and compile those. Compare their records with those of the samples | `harnesses.rs` |
| Does changing a project leave the rest alone? | Change options of all sample projects, compare line by line, and change them back | `check.rs` |
| Do variants leave out the right parts? | Compare with the pick and place list that Altium made for one | `variants.rs` |
| Do drawings look right? | Compare with what Altium wrote into two samples, and with numbers measured in the PDF files that it made of them | `engine/src/draftsman/tests.rs`, `view_tests.rs` |
| Do isometric views look the right way? | Compare the directions with those measured in Altium's files | `board/seen.rs`, `view_tests.rs` |
| Can a file end the program? | Change values in samples of all kinds, in 3D models and in KiCad sheets, and use the results. There may be no panic, no long wait and no full memory | `tampered.rs` |
| Are routes legal? | Check against every piece of copper without the router's index, then with the rule check | `route.rs` |

After a change to how files are read, try more of them: `TAMPER_ROUNDS=300 cargo test -p engine --test tampered`. It takes about seven
minutes. `TAMPER_FROM=300` tries others. A failure names the file and the round, for `TAMPER_ONLY`.

`PICTURES=/some/folder cargo test -p engine --test fabrication` writes the compared drawings: gray is in
both, red only in ours, blue only in Altium's.

The [release of the Draftsman samples](https://github.com/sstallion/PCB-PiDP11IOExpander/releases/tag/RevA) has the PDF files that
Altium made of them. To compare by eye, draw ours with `cargo run -p engine --example draw -- FILE.PCBDwf OUT.png`.

## Writing a good test

- **Use an answer that doesn't come from the code under test:** Altium's own data, or a slow and
  simple calculation.
- **Run it on all samples.** They come from several versions, and differ in ways you won't expect.
  Report the file name in every failure.
- **See it fail.** Break the code on purpose, and run the test. For geometry, make a clearance 3 mil
  too small.
- **Always check undo**, by comparing the bytes with the original.
- **Avoid exact numbers where Altium's own data is slightly off.** Some tracks in the samples are
  0.002 mil too close.
- Print a line with counts and times (`--nocapture` shows it). It makes slowdowns visible.

`crates/engine/tests/common/mod.rs` has helpers for finding samples and opening them. If a test
needs a new kind of file, add an openly licensed project to `scripts/fetch-corpus.sh`.

## Changing the rule check

A violation that is missed can end in a board that doesn't work, and nobody notices until it is made. Most of
[#63](https://github.com/sirchatalot/altidumb/issues/63) and [#64](https://github.com/sirchatalot/altidumb/issues/64) were such
misses. So do these steps, in this order, whenever
you change something the rule check depends on: `drc.rs`, `plane_rules.rs`, `uncoupled.rs`, `mask.rs`, `spacing.rs`, `length.rs`, `limits.rs`,
`rules.rs`, `planes.rs`, `copper.rs`, or the outlines in `outlines.rs`.

1. **Write the failing test first.** Put the objects on an empty board with `common::rules`, with a distance that you worked
   out yourself. Test just inside the limit, just outside it, and on the same net. See it fail.
2. **Think of the cases that are easy to forget**, and test those that apply:
   - both faces of the board, inner layers and internal planes
   - slots and turned slots, holes without plating, and pads with another shape on each layer
   - lettering, which is copper on a copper layer and an opening on a mask layer
   - objects without a net, net ties, and objects of one component
   - a rule whose scope fits only one of the two objects, in either order, and two rules with different priorities
   - the same board after saving and opening it
3. **Make the change.**
4. **Run the guards:** `cargo test -p engine --test rule_guard --test board_safety --test drc`.
   - `rule_guard` has every pair of copper objects, a case for every kind of rule, and the number of violations in every
     sample. A new kind of rule needs a line in its `CASES`. A new kind of copper object needs one in `SHAPES`.
   - `drc` compares with the violations that Altium stored in the samples.
   - Letters from a font in the board's file are the same everywhere. Those from the computer differ on each system, so
     `rule_guard` doesn't count their violations. In new tests, use stroke letters or a font in the file. Check `main` on GitHub before a release, because only that
     shows what Windows and Linux find.
5. **If the numbers in `rule_counts.txt` differ, find out why before you touch the file.** Look at each new or missing violation,
   and check it with your own calculation or with Altium's documentation. Fewer violations need the most care. Then write the
   new numbers with `RULE_COUNTS=write cargo test -p engine --test rule_guard`, and say in your commit which numbers changed
   and why each is right.
6. **Check who else uses what you changed.** The router, polygons, teardrops and the manufacturing files have to agree with the
   rule check. Run `route`, `pour` and `fabrication` too.
7. **Break your change on purpose** and see a test catch it. Then put it back.

Never make a test pass by raising a tolerance, leaving out a sample, or loosening what it compares. If one of these tests
seems wrong, say so in your report, and leave it to the maintainer.

## Looking at files without a window

```sh
cargo run -p engine --example draw -- FILE out.png [PAGE] [LEFT,BOTTOM,RIGHT,TOP] [WIDTH]
```

This draws a page to a PNG and says what is on it. For records, write a small
`crates/engine/examples/scratch_*.rs` with `altium_io::Package`, and delete it when done:

```rust
let package = altium_io::Package::open(std::fs::read(path)?)?;
for record in &package.records("/Rules6/Data").unwrap().items {
    println!("{}", String::from_utf8_lossy(&record.params().unwrap().to_bytes()));
}
```

## In the window

`npm run tauri dev` runs the real app. For agents, and for quick work on the interface, it also runs
in a browser:

```sh
npm run dev:browser
```

This starts a bridge on port 1421, which runs the same Rust commands, and the interface on port
1420. Open a file with `http://localhost:1420/?open=/absolute/path/to/File.PcbDoc`.
`.claude/launch.json` starts the same two, called `bridge` and `interface`.

**Make sure that you see your own code.** Tools that use `launch.json` may start the servers in the
main checkout although you work in a worktree. `lsof -a -p PID -d cwd` tells where a server runs. If it
is the wrong place, run `npm run dev:browser` in your worktree yourself.

- **Work on a copy** of a sample. Saving changes the file.
- After changing Rust code, restart the bridge. It keeps open files in memory, so also reload.
- Keyboard sequences are the quickest way around: `J, C` and a designator jumps to a component,
  `V, F` fits the page, `P, T` routes.
- Wait about a second between steps while you look for a cause. Then try it without waiting, too:
  clicks and keys that come early are a source of problems of their own.
- After any change to `menu.ts`, try a sequence with a submenu, such as `T, G, A`, without moving the
  pointer. It broke once, and no test noticed.
- Take a component by one of its pads as well. All of it moves, and so must everything attached.
- Messages need a double click.
- To see whether undo or saving gave back the same drawing, compare a hash of the reply to
  `/bridge/page_scene`, called from the page on port 1420. Port 1421 refuses other pages.
- In 3D, compare a part with a picture of the real one. `tests/step.rs` knows that a model is where Altium has
  it, but not whether a face inside its outline is missing.
- What the browser can't do: file dialogs, the macOS menu, and the question before quitting. Those
  need the app: `npx tauri build --debug --bundles app`. Quit it from the Dock too, not only from its menu,
  because macOS does that in another way (`src-tauri/src/quit.rs`).
- If you change the interface while the page is open, the page can have a module twice, with `?t=` in the
  address of the newer one. Import that one, or reload after restarting.
- Stop both servers when you are done.

### Trying to break it

What to try on any feature, besides its normal use:

- `Esc` and right-click halfway, then start the same tool again
- undo and redo right after, then save, close and open again
- a different grid (`G`) and unit (`Q`), zoomed far in and far out
- several objects at once, objects of a component, and locked objects
- both sides of a board, and a board without any rules
- pressing keys faster than the preview follows

Report the exact steps from opening the file, what happened, and what Altium's documentation says
should happen. Say which file it was.
