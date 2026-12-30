# Contributing to Altidumb

Thank you for looking. Altidumb is young, and there is useful work at every size: trying things and
reporting what breaks, fixing a label, or writing a whole feature.

## Ways to help

**Without writing code**

- **Open your own Altium files** and tell us what looks wrong. Keep a backup. Files that you may
  share are especially valuable.
- **Tell us how Altium behaves.** We don't use Altium's software to develop Altidumb. If you know
  it well, corrections to names, hotkeys and details are worth a lot. Please describe them in your
  own words, and don't send screenshots of artwork, or anything from inside Altium's software.
- **Follow Altium's public documentation** in Altidumb, and report the first step that doesn't work
  as written. That it should is the goal of this project.
- **Read the translations.** An AI made them, and nobody who speaks the languages has read them yet. The files are
  `ui/src/languages/*.json`: English on the left, the other language on the right. Correct what an engineer wouldn't say.
  No programming is needed.

**With code**

- Pick something from the [roadmap](docs/ROADMAP.md). Tasks marked *good first task* need little
  knowledge of the rest.
- For anything large, open an issue first, so that nobody does the same work twice.

## Getting started

You need Rust 1.101 or later and Node.js 22.18 or later. On macOS, also the Xcode Command Line Tools. On
Windows, the Microsoft C++ Build Tools, and Git for Windows, whose shell runs the scripts. On Linux, a C
compiler and WebKitGTK: `libwebkit2gtk-4.1-dev` on Debian and Ubuntu, `webkit2gtk4.1-devel` on Fedora.

```sh
npm install
scripts/fetch-corpus.sh   # sample files for the tests, about 450 MB
npm run tauri dev         # run the app
scripts/check.sh quick    # format, lint, types and the fast tests
scripts/check.sh          # everything
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how it fits together, and walks through adding
a command. If you use an AI agent, point it at [AGENTS.md](AGENTS.md). The same rules apply to its
work as to yours, and you are responsible for what you submit.

## Rules

- **Never use Altium software** to build, test or check Altidumb. That includes comparing files in
  it and its online viewer. If you use Altium at work, that's fine. Just don't use it on Altidumb's
  files or behalf.
- **No code from KiCad or other GPL projects,** or from decompiled software. If you have worked on
  such code, say so in the pull request, so that we can keep things clear.
- **No icons, fonts, logos or text from Altium.** Link to its documentation instead of copying it.
- **Don't damage files.** What we don't understand is written back unchanged. The tests check this
  on every sample.
- **Don't commit sample designs.** They belong to others. Add them to `scripts/fetch-corpus.sh`,
  pinned to a commit, if their licence allows that.

## Pull requests

1. One subject per pull request.
2. Add a test that fails without your change.
3. Run `scripts/check.sh`.
4. For anything visible, add a picture of Altidumb.
5. Update the [roadmap](docs/ROADMAP.md) if something is no longer missing, or newly known to be.

Your contribution is licensed under both the [MIT license](LICENSE-MIT) and the
[Apache License 2.0](LICENSE-APACHE), like the rest of Altidumb.

## Being decent

Be kind and assume good faith. Discuss the work, not the person. Harassment of any kind isn't
welcome, and maintainers may remove comments or block people because of it.
