# Altidumb

An open source schematic and PCB editor that works directly on Altium Designer project,
schematic, PCB and library files, with an interface Altium users already know. Built with
Rust and Tauri, for macOS first.

**Status:** early groundwork. The app opens a window and draws a made-up board; it can't open
your files yet. See [docs/PLAN.md](docs/PLAN.md).

Altidumb is an independent project, not affiliated with or endorsed by Altium.
It is developed without using Altium's software, so whether Altium accepts every file
Altidumb saves is not verified. Keep backups.

## Building

Needs Rust, Node.js and, on macOS, the Xcode Command Line Tools.

```sh
npm install
npm run tauri dev        # run the app
npm run bench            # measure drawing speed; keep the window visible

scripts/fetch-corpus.sh  # download sample files, once
cargo test --workspace
```

## Licence

Licensed under either the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option. Contributions are accepted under the same
terms.
