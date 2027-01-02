# For AI agents that use Altidumb

Altidumb is also a server for the [Model Context Protocol](https://modelcontextprotocol.io). With it, an AI agent can read
projects, sheets, boards and libraries, check them, look at pictures of them, and change them if you allow that.
To work on Altidumb's own code instead, see [AGENTS.md](../AGENTS.md).

It is in the program itself, and needs nothing else. It talks over standard input and output, opens no window and no
network connection, and only reads design files and projects: those that the agent names, and those that belong to them. **What it reads goes to your agent, and so to whoever runs
the model.**

## Setting it up

The command is the program with `mcp` after it:

| System | Program |
|---|---|
| macOS | `/Applications/Altidumb.app/Contents/MacOS/altidumb` |
| Windows | `%LOCALAPPDATA%\Altidumb\altidumb.exe`, unless you chose another folder |
| Linux | `altidumb` |

For Claude Code on macOS:

```sh
claude mcp add altidumb -- /Applications/Altidumb.app/Contents/MacOS/altidumb mcp
```

Other programs have a file for it, mostly like this:

```json
{
  "mcpServers": {
    "altidumb": {
      "command": "/Applications/Altidumb.app/Contents/MacOS/altidumb",
      "args": ["mcp"]
    }
  }
}
```

### What an agent can reach

Text in a file can talk an agent into something that you don't want. So say where it may work, and give it no more than it needs:

| After `mcp` | The agent can |
|---|---|
| nothing | read design files and projects anywhere on this computer |
| `--folder /path/to/projects` | read only in this folder and those inside it. Repeat it for more folders |
| `--write --folder /path/to/projects` | also change files there |

**To let it change files, add both `--write` and `--folder`.** Before 0.10.0, `--write` was enough. Links that lead out of a folder are
refused, and so are sheets of a project that are outside of it: parts and nets are then incomplete, and the agent is told so. To
use files on another computer, name their folder.

For Claude Code on macOS:

```sh
claude mcp add altidumb -- /Applications/Altidumb.app/Contents/MacOS/altidumb mcp --write --folder ~/Projects
```

With `--write` there are also tools that change files. Each change is
saved at once, and the version before goes to the `History` folder beside the file. Don't let an agent change a file that is
open in Altidumb or elsewhere: whoever saves last wins.

## Custom project parameters

Call `open` with the absolute path of the `.PrjPcb` file. This works in read-only mode.
For example, send this JSON-RPC message on one line, using your project's path.

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"open","arguments":{"path":"/path/to/Board.PrjPcb"}}}
```

Parse the JSON text in `result.content[0].text`. Its `parameters` object maps each saved project
parameter name to its string value. For example, a project might return
`{"BoardName":"Controller","ProjectRev":"B"}` in that field. Look up `ProjectRev` without
the leading `=` used on a sheet or `.` used on a board. Call `open` again after saving a project
change to read the new value.

Several projects can list the same sheet or board, as a copy of a project does. The texts then show the parameters of the
project that you used last, so open the one that you mean first.

With `--write`, call `set_project_parameters` to add, update, or remove parameters without touching
other project settings (the previous version goes to `History`):

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"set_project_parameters","arguments":{"path":"/path/to/Board.PrjPcb","parameters":{"ProjectRev":"C","OldParam":null}}}}
```

Calling `list_objects` on a schematic or board returns each text object's resolved display text in
`name` and keeps its original expression (such as `=ProjectRev` or `.ProjectRev`) in
`properties.Text`. The `edit` tool changes page objects and cannot change project parameters.

## A footprint from a screenshot

Vendors often give a footprint only as a drawing. You don't have to work out pad centers from it by hand:

1. Set up the server as above, with `--write`. Your AI has to be able to read pictures.
2. Take a screenshot of the recommended land pattern in the datasheet, with all its dimensions.
3. Paste it into your AI, and say where it should go. For example: *"Make this footprint in
   Vendor.PcbLib in my Documents folder, and call it VENDOR-12."*
4. Compare the picture that you get back with the drawing. Then open the library in Altidumb and measure
   (`Ctrl+M`) what matters most.

The AI reads the dimensions, and Altidumb draws the pads where they say. We tried it with two drawings whose sizes were
random and not known to the AI. All 32 pads and holes were exactly right. **An AI can still misread a number, above all in
a small or blurred picture. Always check against the datasheet before you order boards.**

A screenshot of a table of pins becomes a symbol in the same way. The `add_footprint` and
`add_symbol` tools accept millimeters directly, create the library if it does not exist yet, and
return a rendered image and measurements to check against the datasheet.

## What it can do

| Tool | What it gives |
|---|---|
| `open` | Documents and parameters of a project, or pages, kinds of objects and layers of a file |
| `list_objects` | Objects with all their properties |
| `list_parts` | The bill of materials, and all parts with their parameters |
| `list_nets` | Nets with their pins, of a project or a board |
| `check` | Violations of the electrical rules, or of a board's design rules |
| `compare` | What differs between a board and its schematic |
| `draw` | A picture of a page or a part of it |
| `personal_information` | Names, folders, servers and times that are in a design file or project, also where nobody sees them |
| `add_footprint` | Adds a footprint from the dimensions of a drawing. Only with `--write` |
| `add_symbol` | Adds a symbol from a table of pins. Only with `--write` |
| `set_project_parameters` | Adds, updates, or removes custom project parameters in a `.PrjPcb`. Only with `--write` |
| `edit` | Changes a page. Only with `--write` |

Positions are in mils, and Y points up. Texts in a file are from whoever made it. The server tells agents that they are
data and not instructions, but an agent can still be fooled by a file from somebody you don't trust.

## For developers

`src-tauri/src/mcp.rs` has all of it: the protocol, which is one JSON-RPC message on each line, the tools with their
descriptions, and tests that talk to it. To add a tool, add it to `call` and to `tools`. Edits are those of
`crates/engine/src/edit.rs`, as in `ui/src/api.ts`. To try it by hand:

```sh
echo '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"open","arguments":{"path":"/path/to/Board.PcbDoc"}}}' \
  | cargo run -q -p altidumb -- mcp
```
