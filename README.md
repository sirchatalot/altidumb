# Altidumb

An open source schematic and PCB editor that works directly on Altium Designer project,
schematic, PCB and library files, with an interface Altium users already know. Built with
Rust and Tauri, for macOS first.

**Status:** a viewer, a library editor and a schematic editor. It opens Altium projects,
schematics, boards and libraries, with Altium's menus, hotkeys, layers, net highlighting and
cross-probing. Libraries (`.SchLib`, `.PcbLib`) and schematics (`.SchDoc`) can be created, edited
and saved, and projects can be checked and annotated. Boards (`.PcbDoc`) can be edited in part:
objects can be placed, moved and changed, and boards can be updated from the schematic and
checked against their design rules, and tracks can be routed interactively, but there is no polygon
pouring yet and the router doesn't push other tracks aside. See [docs/PLAN.md](docs/PLAN.md).

Altidumb is an independent project, not affiliated with or endorsed by Altium.
It is developed without using Altium's software, so whether Altium accepts every file
Altidumb saves is not verified. Keep backups. The version before each save goes to a `History`
folder next to the file, which keeps the last 20.

## Building

Needs Rust, Node.js and, on macOS, the Xcode Command Line Tools.

```sh
npm install
npm run tauri dev                  # run the app
npm run tauri build -- --no-bundle # build it, into target/release/altidumb

scripts/fetch-corpus.sh            # download sample files, once
cargo test --workspace
npm test
npm run bench -- FILE              # measure drawing speed; keep the window visible
```

## Licence

Licensed under either the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option. Contributions are accepted under the same
terms.

The blank footprint library in `crates/engine/templates` comes from
[AltiumSharp](https://github.com/issus/AltiumSharp), under the
[MIT license](crates/engine/templates/LICENSE.txt).
