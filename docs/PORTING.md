# Porting: Windows, Linux and the web

What we know about running Altidumb elsewhere than on macOS, from reading the code on 2026-12-28.
**Nothing here has been tried yet.** Correct it as you find out.

## Windows

The code is close. Tauri supports Windows, only the menu of the app is for macOS alone
(`src-tauri/src/lib.rs`), and shortcuts are Altium's own with `Ctrl`. Arial and Times New Roman, which most
files ask for, are there.

What has to be done:

| Work | Where |
|---|---|
| An icon in Windows' format. Tauri's build looks for `icons/icon.ico`, and we only have a PNG. `npm run tauri icon` makes one | `src-tauri/icons` |
| Names of files that are taken from paths by `/` only | `PdfDialog.tsx`, which should use `fileName` of `app.ts`, and messages that put a folder and a name together |
| `npm run dev:browser` uses `&` and `kill`, and the scripts need `sh`. Git for Windows has that | `package.json`, `scripts/` |
| Line ends: Git may change them in fixtures. A `.gitattributes` prevents it | new |
| A job for CI, and an installer. `bundle.active` is off | `.github/workflows/check.yml`, `tauri.conf.json` |

What to look at once it runs:

- Keys that the webview takes for itself, such as `F5`, `Ctrl+R`, `Ctrl+P` and `Ctrl+F`.
- Saving while another program has the file open, which Windows forbids. `save.rs` should leave the file as
  it was, and say why.
- One file under two paths that differ in case. The project's spelling wins now, so a file opened from a
  dialog could be open twice. macOS has the same question.
- Drawing with WebGL2, and the speed, in WebView2.

### How to build it

- **On Windows:** Rust, Node.js, and the Microsoft C++ Build Tools with "Desktop development with C++".
  WebView2 is part of Windows 10 (1803 and later) and 11. See
  [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/).
- **On GitHub**, with a `windows-latest` runner. This is the best way for us: it needs no Windows computer,
  and runs all tests for each change. It needs the repository to be there.
- **On a Mac**, with [cargo-xwin](https://v2.tauri.app/distribute/windows-installer/), which downloads
  Microsoft's SDK. The result can't be run or tested there, so it is only good for finding compile errors.

Windows warns about programs that aren't signed. A certificate costs money every year.

## Linux

Like Windows, but with WebKitGTK as the webview, whose WebGL2 is the biggest question. Arial and Times New
Roman are usually missing: see the fonts below. Names of files depend on case, which `locate` in
`project.rs` takes care of for projects.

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
