# Design: a language an AI writes and a person reads

Status: `skelpy mcp`, `skelpy map`, and `skelpy check --json` are built. The rest of the proposals of [research, part two](../research.md#part-two-when-an-ai-writes-the-program) are not yet.

## The problem

More and more programs are written by an AI, and the person who asked for one checks its logic, not its code. Two things follow. The AI must write Skelpy well although it has seen little of it, since Skelpy is new. And the person must be able to read the logic of a program without reading the program.

The research found what helps a model write a language it has seldom seen: not documentation in its context so much as a compiler whose errors it reads and fixes until the program compiles (GPT-5 in Idris: 39% of exercises with no help, 61% with the manual, 96% with the compiler's errors given back). Skelpy's compiler is strict about exactly what an AI gets wrong in other stacks: a field shown to the wrong person, a write without a rule, a personal value sent where it should not go. So the compiler is the teacher, and the tools below put it in the model's reach.

## `skelpy mcp`

An MCP server inside the `skelpy` command, so an agent needs nothing else: `skelpy mcp [folder]` speaks the protocol on standard input and output, and reads the programs under that folder and nothing outside it.

```json
{ "mcpServers": { "skelpy": { "command": "skelpy", "args": ["mcp"] } } }
```

**The protocol.** The revision of 28 July 2026 is stateless: each request says its version in `_meta`, and `server/discover` says the server's versions, capabilities, and instructions. A client of an earlier revision opens with `initialize`, and is served as the revision it names (2025-11-25, 2025-06-18, or 2025-03-26), as the revision of 2026 allows a server to do. A request in a version the server does not speak is refused with `-32022` and the versions it does. Results carry `resultType`, and the lists say they may be cached for an hour, since they change only with the version of `skelpy`. The protocol has no third-party code: it is JSON on lines, and a library would be the runtime's first dependency for 300 lines.

**The instructions.** Sent once, with `server/discover` or `initialize`: what Skelpy is, that the model has likely seen little of it, and how to work: read the sections the task needs, check after every change and fix every error, never weaken a rule to make an error go away, write tests and run them, and show the person the map of what changed.

**The tools.**

| Tool | What it gives |
| --- | --- |
| `list_sections` | The sections of the reference and the guide, each with its id and its first line |
| `get_documentation` | The text of the sections named |
| `check` | Every mistake of a program, with its file, line, column, reason, and help, as text and as structured content; with `source`, the text given is checked in place of the file, so the model can try a change before writing it |
| `test` | The program's test blocks, run in memory; each failure |
| `map` | The program's rules (below); with `diff_from`, what changed from another version |

The documentation is the reference and the guide of this version of `skelpy`, compiled into the binary, so what the model reads never disagrees with the compiler it is checked by. The sections are also resources, `skelpy://docs/reference/databases`, for a client that reads resources, and a prompt, `write_program`, gives the instructions with a task.

A program that does not compile is the tool's answer, not a protocol error, so the model reads it and tries again. A path outside the folder is refused, as a mistake the model can mend: the server reads the person's files, and only those they gave it.

## `skelpy map`

The rules of a program, computed from the program each time, so they cannot drift from it:

```
- buy(personal note of caller: Text, total: Money[eur])
  allowed when: stock > 0
  run by: screen Page
  changes: orders (a row); stock
...
- orders: List[Order]
  changed by: buy
  shown on: Page, through mine
```

For each effect: who may call it (its `allow`, as written), who runs it (a screen's button, the clock, a gate, another effect's `after`, `then`, or `else`), what it changes, what it schedules, what it reads from a database and writes to one, whether it forgets or declassifies. For each piece of state: the effects that change it and the screens that show it, directly or through a flow. The flows with their condition, the views with their fields, the personal fields with their subject, the screens, the clock, the gates, the databases.

`skelpy map app.sky --diff old/app.sky` says what changed, one line for each: `~ effect refund: allow was caller == operator, is anyone`. A person reviewing an agent's change reads that, and not the code. `--json` gives either as data.

What it does not do: it says the condition of an `allow` as the program writes it, and does not evaluate it; "run by a window" is said of an effect no screen of the program calls, since a window may call any effect its person is allowed to.

## `skelpy check --json`

The mistakes as data, `{ "ok": false, "errors": [{ "file", "line", "col", "reason", "help" }] }`, exit 1 when there are any. The same list `check` gives through MCP.

## What is next

From the research, in this order: an error that has a sure fix says it as an edit; `skelpy agents` writes the `.mcp.json`, a section of `AGENTS.md`, and an Agent Skill into a program's folder, matched to the version; a measure of the claim, the same tasks given to an agent in Skelpy and in TypeScript; tools on a running server, read-only, or signed and confirmed by a person; the grammar for constrained decoding.
