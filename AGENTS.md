# Guide for coding agents

Read this first. It is written for AI agents, but nothing in it is only for them. People should
start with [CONTRIBUTING.md](CONTRIBUTING.md).

Altidumb is an open source editor for Altium Designer files, in Rust (engine) and TypeScript
(interface), on Tauri. It edits those files in place and behaves like Altium Designer.

| To | Read |
|---|---|
| Find your way around the code, or add an edit, a command or a rule | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Touch anything that is saved | [docs/FILE_FORMAT.md](docs/FILE_FORMAT.md) |
| Test, or see your change in the window | [docs/TESTING.md](docs/TESTING.md) |
| Change the rule check, or anything that decides what is copper, connected or too close | [Changing the rule check](docs/TESTING.md#changing-the-rule-check) |
| Pick a task, or see what is missing | [docs/ROADMAP.md](docs/ROADMAP.md) |
| Push, watch GitHub's checks, look at issues, or make a release | [docs/MAINTAINING.md](docs/MAINTAINING.md) |
| Let an AI agent use Altidumb, or change its MCP server | [docs/MCP.md](docs/MCP.md) |
| Run it on Windows, Linux or the web | [docs/PORTING.md](docs/PORTING.md) |
| Know why things are the way they are | [docs/PLAN.md](docs/PLAN.md) |

## Rules that are not up for discussion

1. **Never use Altium software**, including its online viewer, and don't ask anyone to check a
   file in it. It might violate its licence. Work from public documentation, openly licensed code
   and the sample files.
2. **No KiCad code, no GPL code or dependencies**, and don't read KiCad's source for ideas.
   Altidumb is MIT or Apache-2.0. Check the licence of every new dependency.
3. **No Altium artwork.** We copy layout, names, hotkeys and behaviour, not icons, fonts or logos.
4. **Never damage a file.** Bytes we don't understand are written back as they were. Save through
   `altium-io`, never with the writers of the vendored `altium` crate, which lose data.
5. **When in doubt, do what Altium does**, going by its public documentation. Someone who follows
   that documentation should get the same result here. Use its words for commands and fields.
6. **Sample files are not ours.** `corpus/` is ignored by Git. Never commit it, or anything cut
   out of it.

## Before you start

```sh
scripts/fetch-corpus.sh   # sample files, once; nearly every test needs them
scripts/check.sh quick    # should pass before you change anything
```

`quick` builds the whole workspace. In a new worktree, or on a small machine, build only what you need
while you work: `cargo test -p engine -j 4 --test NAME`.

Then claim your task: see [Working in parallel](#working-in-parallel).

### Where Altium's behaviour is described

Start from these pages, because guessed addresses rarely exist. All are under
`https://www.altium.com/documentation/altium-designer/`: `shortcut-keys`, `design-object-selection`, `editing-multiple-design-objects`,
`pcb/placement-editing-techniques`, `schematic/placement-editing-techniques`,
`pcb/defining-polygons-copper-regions`, `pcb/editing-polygonal-shaped-design-objects`, `shortcut-keys/pcb-editors`,
`shortcut-keys/schematic-editors`,
`pcb/rigid-flex-design/standard/defining-bending-lines`, `pcb/3d-view`, `pcb/removing-unused-pads-adding-teardrops`, `pcb/rooms`,
`defining-board-shape`, `pcb/board-panelization`, `sch-pcb/classes`, `sch-pcb/keeping-synchronized`,
`sch-pcb/swapping-pins-pairs-parts`, `preferences`, `preferences/pcb-editor`, `preferences/schematic` and
`preparing-for-manufacture/output-jobs`. If you find another useful one, add it here. For
Preferences and dialog implementations, use the images in the public documentation as a reference
for formatting, order and grouping, and read text in those images to capture settings not
mentioned in the prose (still copying layout and names only, never artwork or icons). If the
documentation is silent, choose what seems most natural, and write the choice down in your commit.

## Before you say it's done

- `scripts/check.sh` passes. It runs everything CI does: about four minutes once everything is built,
  and eight or more in a new worktree. Run it in the background if your tools have a time limit.
- New behaviour has a test that **fails without the change**. For anything geometric, break the
  code on purpose once and see the test catch it. A test here once passed while tracks were 3 mil
  too close, because it compared with the wrong limit.
- If the change touches the rule check, or anything it measures, you have followed
  [Changing the rule check](docs/TESTING.md#changing-the-rule-check), and your report says which numbers in
  `rule_counts.txt` changed and why.
- If it can be seen, you have [seen it in the window](docs/TESTING.md#in-the-window).
- `docs/ROADMAP.md` says what is still missing, and the other guides are still true.
- Your report says what you did not do or could not check. Say so plainly rather than hedge.

## Traps

These have all cost someone time.

- **Don't run plain `cargo fmt`.** It reformats the vendored `crates/altium`. Use
  `scripts/check.sh fmt`.
- **Positions are the identity of records.** Board records refer to each other by position in
  their stream. Adding or removing one shifts others, in up to eight places. Use `Board::add` and
  `Board::remove`, which take care of that, and never keep a record number across an edit.
- **Object numbers belong to one `Page`.** After an edit there is a new page. Use the objects in
  the returned `Outcome`.
- **Regions and 3D bodies have a twin** in a second stream. Change both.
- **Boards are drawn at fixed positions** (`scene.origin` is 0). Recentring them breaks previews.
- **The vendored decoder drops some things.** It expects class members in fields called `MEMBER0`,
  but files say `M0`. If a decoded value looks empty, look at the raw record. Unknown fields are in
  `additional_parameters`.
- **A board's rules are the only source of clearances.** Never compare with a constant. A rule can
  have other values for pairs of kinds (`OBJECTCLEARANCES`). Use `Check::rule_among` and
  `Rule::clearance`.
- **A rule check that finds less is worse than one that fails.** Never write new numbers into `tests/rule_counts.txt`, raise a
  tolerance or leave out a sample just to make a test pass. Each difference needs a reason that you checked.
- **The router must be stricter than the rule check** (`route::SLACK` is half of `drc::SLACK`),
  because positions are rounded to 1/10000 mil when stored.
- **Drawings are less exact than files.** Bounds from a scene are `f32`, and include line widths and
  mask openings. Round before you move anything by them, or parts leave their grid.
- **A test that prints isn't a test.** Count what was compared, and assert the count. Twice here, a
  loop compared nothing, or its limits had never been put in.
- **Each edit makes a new page.** On boards, what didn't change is taken over, so say what your code depends on: see `Kept` in
  [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). What takes 10 ms on one board is felt on a large one. Measure with
  `cargo run --release -p engine --example speed -- a.PcbDoc`, before and after. Windows takes about twice as long as a Mac.
- **`draw.rs` and `speed.rs` in `crates/engine/examples` are tools, not leftovers.** Name scratch examples
  `scratch_*.rs` and delete only those.
- **What only one system uses is dead code on the others,** and `clippy` fails there, not here. Give it the
  same `#[cfg(target_os = "macos")]` as what uses it. It has stopped a release twice.
- **Files can be damaged, or made to do harm.** Never let a number from a file decide how much memory or how many steps
  something takes: compare it with what the file can hold. Unpack with `altium::sch::binary::unpack`, which has a limit. What
  calls itself needs a depth, and what follows links between records a count of steps. Write through `save.rs`, never through a
  link that came with a project, and don't look for a file on another computer because a file says so (`is_on_network`).
- **Every new text needs its translations.** Wrap it in `t()`, and add it to all files in `ui/src/languages`; texts of the
  engine also to `engine.txt`. See [Texts and languages](docs/ARCHITECTURE.md#texts-and-languages).
- **Two menu items can't share a letter.** `ui/test/keyboard.test.ts` checks this, because
  `P, T` and the like go through the menus.

## Style

- **Write in plain language, by ISO 24495-1:2023.** This holds for guides, release notes, commit messages, issues,
  reports, and every text in the program. Its four principles, as questions to ask of what you wrote:
  1. *Relevant:* does it have what this reader needs, and leave out the rest?
  2. *Findable:* is the most important thing first, and do headings, lists and tables lead to the rest?
  3. *Understandable:* are the words familiar, the sentences short and active, and is each term explained or
     avoided? Keep Altium's names for commands, because readers look for those.
  4. *Usable:* does the reader know what to do next, and can they do it? Try the steps yourself.
- Plain words in names, comments and messages. Comments say why, or what a caller must know, not
  what the next line does. Doc comments on modules say what the module is for.
- Prefer small functions, early returns, and iterators where they read well. No `unwrap` on
  anything that comes from a file: damaged input gives an error, never a crash.
- Rust: `rustfmt` and `clippy` clean. TypeScript: strict, two spaces, double quotes, 100 columns.
- Commit messages: one line in the imperative that says what a user or developer gets, such as
  "Push tracks aside, and drag them". Details in the body if needed.
- Before committing, read `git status --short`. Stage files by name, and make sure every deletion
  is meant.

## Working in parallel

Several agents and people may work at once.

1. Pick a task in [docs/ROADMAP.md](docs/ROADMAP.md). Each says which files it touches. Don't take
   one whose files are being changed by a task under *In progress*, unless you only read them.
2. Work in your own Git worktree and branch. Two agents never write in the same checkout.
   Link `corpus`, `testdata` and `node_modules` instead of fetching them again:

   ```sh
   git worktree add ../altidumb-rules -b rules
   cd ../altidumb-rules
   ln -s "$OLDPWD/corpus" corpus && ln -s "$OLDPWD/testdata" testdata
   ln -s "$OLDPWD/node_modules" node_modules
   ```

3. Add a line under *In progress* in the first commit of your branch. Take it out in the last.
4. Keep commits small and working, and rebase often. `board.rs`, `edit.rs`, `commands/`,
   `api.ts`, `menus.ts` and `commands.tsx` are touched by most features: only add to them, near
   related lines, and don't reorder them.
5. The browser preview uses ports 1420 and 1421, so only one agent can use it at a time.
6. Builds need memory. On a machine with 8 GB, don't run more than two Rust builds at once.

### Handing over

If you stop halfway, leave the branch building and write under your task in the roadmap: what
works, what doesn't, what you tried that failed, and the next step. Assume the reader has seen
none of your conversation.

## Roles that work well

- **Builder:** one task from the roadmap, one branch, with tests.
- **Tester:** changes no code. Follows a page of Altium's documentation in the window, or tries to
  break one feature, and reports exact steps, what happened and what the documentation promises.
  See [docs/TESTING.md](docs/TESTING.md#trying-to-break-it).
- **Reviewer:** reads a diff against the rules and traps above. The most useful questions are
  "which test fails without this?" and "what happens to the bytes we don't understand?"
