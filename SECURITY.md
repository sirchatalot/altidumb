# Reporting a security problem

Please report it in private, so that it can be fixed before others know of it:

1. Open [the form for private reports](https://github.com/sirchatalot/altidumb/security/advisories/new). You need a GitHub account.
2. Say what somebody could do with the problem, and how: a file or steps that show it help the most. Don't send designs that
   aren't yours to share.
3. We answer there, tell you which version has the fix, and name you in its release notes if you want that.

Only the newest version gets fixes.

## What counts

Altidumb opens files that other people made. Opening, looking at, changing or saving any file may end in an error, but must never:

- end the program, hang it, or fill the memory
- read or write files outside of the project, or reach other computers without asking
- run anything that is in the file or in its repository without asking.

The same goes for what an AI agent can ask of `altidumb mcp`: see [its guide](docs/MCP.md#what-an-agent-can-reach).

Mistakes in a design, such as a rule check that misses something, are serious too, but not secret. Please
[open an issue](https://github.com/sirchatalot/altidumb/issues) for them.
