# For AI agents that use Altidumb

Altidumb is also a server for the [Model Context Protocol](https://modelcontextprotocol.io). With it, an AI agent can read
projects, sheets, boards and libraries, check them, look at pictures of them, and change them if you allow that.
To work on Altidumb's own code instead, see [AGENTS.md](../AGENTS.md).

It is in the program itself, and needs nothing else. It talks over standard input and output, opens no window and no
network connection, and only reads files that the agent names, and those that belong to them. **What it reads goes to your agent, and so to whoever runs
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

**It can only read, unless you add `--write` after `mcp`.** Then there is also a tool that changes files. Each change is
saved at once, and the version before goes to the `History` folder beside the file. Don't let an agent change a file that is
open in Altidumb or elsewhere: whoever saves last wins.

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
| `personal_information` | Names, folders, servers and times that are in a file, also where nobody sees them |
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
