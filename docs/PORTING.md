# Porting: Windows, Linux and the web

What we know about running Altidumb elsewhere than on macOS. Correct it as you find out.

## Windows

GitHub builds it and runs all tests on it for each change (`.github/workflows/check.yml`), and makes the
installer for releases. **Nobody has worked with it by hand yet.** What to look at first:

- Keys that the webview takes for itself, such as `F5`, `Ctrl+R`, `Ctrl+P` and `Ctrl+F`.
  Check Ctrl-double-click on a sheet symbol ([#16](https://github.com/sirchatalot/altidumb/issues/16)).
  Check that `Ctrl+W` starts Interactive Routing on a board and Place Wire on a sheet ([#9](https://github.com/sirchatalot/altidumb/issues/9)).
- Saving while another program has the file open, which Windows forbids. `save.rs` should leave the file as
  it was, and say why.
- One file under two paths that differ in case. The project's spelling wins now, so a file opened from a
  dialog could be open twice. macOS has the same question.
- Drawing with WebGL2, and the speed, in WebView2.
- Pinching on a trackpad. WebView2 keeps pinches to itself unless it may zoom the page, so `tauri.windows.conf.json`
  allows that, and `start.tsx` keeps the page from zooming. This was tried on a Windows machine of GitHub's with
  `Input.synthesizePinchGesture`: no events arrive without the setting, and a dozen with it. Pinching on a touchscreen
  isn't supported.

To build it there, see [CONTRIBUTING.md](../CONTRIBUTING.md#getting-started). WebView2 is part of Windows
10 (1803 and later) and 11.

macOS and Windows don't know who made the programs, as we have no paid certificates, so both warn at the first
start. [The notes of the first release](releases/v0.1.0.md#download) say how to get past that.

## Making a release

See [MAINTAINING.md](MAINTAINING.md#releases).

## Linux

**Fonts on Linux.** Nearly all boards have their fonts in the file, and look the same everywhere. For the others, Liberation
Sans, Serif and Mono stand in for Arial, Times New Roman and Courier New. Words are as wide, but
single letters reach further by up to 0.13 of their size. So the rule check can find a text a few mil closer to something than on
Windows and Mac.

GitHub runs all tests on it, and makes a `.deb` and an `.rpm` for releases. It builds on Ubuntu 22.04, because
programs also run on newer systems than they were built on, but not on older ones. Before a release, both are
installed and started in containers (`scripts/try-package.sh`): on Debian 12, Ubuntu 22.04 and the latest
one, and on Fedora. Interactive 2D and 3D viewing has been exercised on X11/Mesa, though Wayland and
other desktop/driver combinations still benefit from hands-on reports.

- These two packages are meant to be enough for most people. We don't make special ones for each distribution.
- The webview is WebKitGTK, from the system. Boards are drawn with WebGL2, also without a graphics card.
- If the window stays empty, which some graphics drivers cause with WebKitGTK, try to start it with
  `WEBKIT_DISABLE_DMABUF_RENDERER=1 altidumb`.
- Without desktop services, such as on a bare server, starting takes half a minute.
- Arial and Times New Roman are usually missing. Liberation Sans and Serif, which have the same widths, stand in
  for them (`choose_stand_ins` in `crates/altium/src/render/text.rs`). The packages recommend them.
- Names of files depend on case, which `locate` in `project.rs` takes care of for projects.

To build it, see [CONTRIBUTING.md](../CONTRIBUTING.md#getting-started).

## Web

On hold until the owner says otherwise. The idea: compile the engine to WebAssembly and run it in the
visitor's browser. The host then only serves files, and designs never leave the computer.

Cloudflare's free plan is enough: requests for static files are
[free and unlimited](https://developers.cloudflare.com/workers/platform/pricing/), with up to
[25 MiB a file and 20,000 files](https://developers.cloudflare.com/workers/platform/limits/). The
interface is 0.9 MB. The size of the engine in WebAssembly isn't measured.

What helps: the interface runs in a browser already (`npm run dev:browser`), and nearly all calls to the
engine go through `invoke` in `ui/src/api.ts`.

| Work | Size | Notes |
|---|---|---|
| Move the commands out of `src-tauri` into a crate without Tauri | M | About 60, mostly mechanical. The app uses the same crate |
| Files in memory instead of on a disk | M | `Workspace::file`, `project.rs`, `pcb/source.rs`, panels with boards in them, `save.rs`. Read a folder first, then work on that |
| Compression without C | S | `flate2` uses the C library zlib through its feature `zlib`. The Rust version may pack differently, so tests that compare whole files could notice |
| Clock and random numbers | S | `SystemTime::now` panics in WebAssembly, and `RandomState` isn't random there. Unique ids depend on both: `symbol/new.rs`, `footprint/new.rs`. The crate `cfb` asks for the time as well |
| Fonts | S | A browser doesn't give out the system's. Ship free ones of the same widths, such as Liberation Sans and Serif, and load them in `render/text.rs` |
| A worker for the engine | S | So that the page doesn't stop while a board loads or pours |
| Opening, saving, outputs | M | Chrome and Edge can write into a folder that the user chose. Safari and Firefox can only download |
| Tests | S | Open, change and save the samples with the WebAssembly build too |

Order: load one board and measure size and time. If that is good enough, a viewer, then editing.

It takes the target `wasm32-unknown-unknown` and the tool `wasm-bindgen`. **Ask the owner before you add
them**, and before anything is published. The owner signs in to Cloudflare.

Browsers keep some keys, such as `Ctrl+Tab` and `Ctrl+W`.
