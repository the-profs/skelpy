# Design: a language an AI writes and a person reads

Status: built in part, released in 0.4.0: `skelpy mcp`, `skelpy map`, `skelpy check --json`, fixes and pages of the mistakes (`check --fix`, `skelpy explain`), and `skelpy agents`. The rest of the proposals of [research, part two](../research.md#part-two-when-an-ai-writes-the-program) are not yet.

## The problem

More and more programs are written by an AI, and the person who asked for one checks its logic, not its code. Two things follow. The AI must write Skelpy well although it has seen little of it, since Skelpy is new. And the person must be able to read the logic of a program without reading the program.

The research found what helps a model write a language it has seldom seen: not documentation in its context so much as a compiler whose errors it reads and fixes until the program compiles (GPT-5 in Idris: 39% of exercises with no help, 61% with the manual, 96% with the compiler's errors given back). Skelpy's compiler is strict about exactly what an AI gets wrong in other stacks: a field shown to the wrong person, a write without a rule, a personal value sent where it should not go. So the compiler is the teacher, and the tools below put it in the model's reach.

## `skelpy mcp`

An MCP server inside the `skelpy` command, so an agent needs nothing else: `skelpy mcp [folder]` speaks the protocol on standard input and output, and reads the programs under that folder and nothing outside it.

```json
{ "mcpServers": { "skelpy": { "command": "skelpy", "args": ["mcp"] } } }
```

**The protocol.** The revision of 28 July 2026 is stateless: each request says its version in `_meta`, and `server/discover` says the server's versions, capabilities, and instructions. A client of an earlier revision opens with `initialize`, and is served as the revision it names (2025-11-25, 2025-06-18, or 2025-03-26), as the revision of 2026 allows a server to do. A request in a version the server does not speak is refused with `-32022` and the versions it does. Results carry `resultType`, and the lists say they may be cached for an hour, since they change only with the version of `skelpy`. The protocol has no third-party code: it is JSON on lines, and a library would be the runtime's first dependency for 300 lines.

**The instructions.** Sent once, with `server/discover` or `initialize`: what Skelpy is, that the model has likely seen little of it, and how to work: read the sections the task needs, check after every change and fix every error, never weaken a rule to make an error go away, write tests and run them, and show the person the map of what changed. They are a file, `docs/agents/instructions.md`, and the tools and the prompt are another, `docs/agents/mcp.json`, built into the binary with the texts of `skelpy agents`, so what each says to an agent is read in one folder.

**The tools.**

| Tool | What it gives |
| --- | --- |
| `list_sections` | The sections of the documentation, each with its id and its first line: `skill`, the reference and the guide with the parts of each section, and the pages of the mistakes |
| `get_documentation` | The text of the sections named |
| `check` | Every mistake of a program, with its file, line, column, reason, and help, as text and as structured content; with `source`, the text given is checked in place of the file, the entry, a module, or a view, written or not yet, so the model can try a change before writing it; with `log`, what of a log the program would lose |
| `fix` | The edits the compiler is sure of, made in the program's files, and the mistakes that are left |
| `move` | A declaration, several, or a whole module moved to another file, with every file that names them rewritten, or the reason it cannot be |
| `test` | The test blocks of a program or of every program of a folder, run in memory; each failure, and with `simulate` the seed that breaks a test |
| `doc` | What a program or a package declares, a line for each thing; with a name, its signature, its comment, its rules, and a test that uses it ([documentation](documentation.md)) |
| `map` | The program's rules (below); with `diff_from`, what changed from another version |

The documentation is the reference and the guide of this version of `skelpy`, compiled into the binary, so what the model reads never disagrees with the compiler it is checked by. A section is at most 12 KB, so a question costs what its answer does: the reference is cut at its headings and at the headings within them, and a section with parts names them. The sections are also resources, `skelpy://docs/reference/databases`, for a client that reads resources, and a prompt, `write_program`, gives the instructions with a task.

A program that does not compile is the tool's answer, not a protocol error, so the model reads it and tries again. A path outside the folder is refused, as a mistake the model can mend: the server reads the person's files, and only those they gave it. Two tools write files, `fix` and `move`, and each writes only what the same command would, once the program as it would be compiles, or an edit that cannot change what the program allows. The rest an agent writes itself, with the tools it has for files.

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

For each effect: who may call it (its `allow`, as written), who runs it (a screen's button, the clock, a gate, another effect's `after`, `then`, or `else`), what it changes, what it schedules, what it reads from a database and writes to one, whether it forgets or declassifies, and its bounds, what it says of its commit and its wait and the rows each `declassify` counts at least. For each piece of state: the effects that change it and the screens that show it, directly or through a flow. The flows with their condition and the rows a window holds of each, the views with their fields, the personal fields with their subject, the screens, the clock, the gates, the databases, each model and service with its address, the variable of its key, and how long it is waited for.

`skelpy map app.sky --diff old/app.sky` says what changed, one line for each: `~ effect refund: allow was caller == operator, is anyone`. A person reviewing an agent's change reads that, and not the code. `--json` gives either as data.

What it does not do: it says the condition of an `allow` as the program writes it, and does not evaluate it; "run by a window" is said of an effect no screen of the program calls, since a window may call any effect its person is allowed to.

## `skelpy check --json`

The mistakes as data, `{ "ok": false, "errors": [{ "file", "line", "col", "reason", "help" }] }`, exit 1 when there are any. The same list `check` gives through MCP.

## Fixes and pages of the mistakes

The research found that a model mends what the compiler tells it, and mends it faster when the compiler says the edit. So a mistake has two more things than its reason.

**A kind and a page.** Each kind of mistake has a name, `unknown-name`, `two-rows`, `personal-leak`, and a page in [mistakes](../errors.md): what it means, why the language refuses it, and a program with the mistake beside the same program mended. The kind is found from the reason, by a list of patterns in `crates/skelpy-core/src/errors/kinds.rs`, in one place rather than at each of the three hundred places a mistake is made; the tests hold the list and the pages together, since each wrong program on a page must give a mistake of that kind, each mended one must compile, and each kind must have a page. `skelpy explain`, `check --json`, and `skelpy mcp`, where a page is `errors/<kind>`, give them.

**An edit, when the compiler is sure.** Sure means that the edit cannot change what the program is allowed to do or show. A name one slip of the keys from a single declared name is sure: two names as near are not, and the help says the nearest without an edit. An import that nothing uses is sure in a file with no other mistake: it says something false about the file, and beside another mistake it may be the import of the name that is misspelled there. The place where the compiler says the mistake is checked against the file before the edit is given, so a mistake whose place holds something else gives none.

What is not sure is on purpose: an `allow` missing, a field a view does not list, a personal value that goes where it should not. Each is the rule working, and mending it decides who may do or see something. An agent that is given an edit makes it; an agent that is given a page reads it and decides, and the person sees the decision in `skelpy map --diff`.

`skelpy check --fix` makes the edits in the program's own files, never a package's, and checks again until nothing sure is left: one round can uncover a mistake that another hid, as a misspelled member of a module hides the type errors after it.

A round is one check and one write of each file it changes. On `projects/courses`, which checks in about 8 ms, two slips in one module, a tag and a field, are mended in about 16 ms, in two rounds and a last check.

## `skelpy agents`

An agent opened in a folder reads what is there before it is told anything: `AGENTS.md`, the skills of the folder, and the MCP servers of `.mcp.json`. `skelpy agents` writes the three, so an agent finds the language without being told where it is. The conventions are shared now: `AGENTS.md` and MCP are kept by the Agentic AI Foundation, and so is the format of Agent Skills, which more than 70 platforms read; Laravel Boost does the same for Laravel.

- `.mcp.json` gets the server `skelpy`, and keeps the others. A client that keeps its servers elsewhere takes the same lines.
- `AGENTS.md` gets a section between markers. It is read at every turn, whatever the task is, so it holds only what is always true and where the rest is: read the skill before a `.sky` file, check after every change, never weaken a rule to quiet a mistake, move with `move`, test, show the person the map. The rest of the file is the person's, and is kept.
- The skill `skelpy` says when to use it in its description, and is read when a task touches Skelpy: the loop of reading, writing, checking, testing, and showing the map; then what is unlike other languages, in files and modules, values, pures and effects, who sees and who changes, and tests, each line with the section of the reference that says the rest; and how to work on a program that runs. It is also the section `skill` of the server, for an agent that reads no skills. It is in `.agents/skills`, which Codex and Cursor read, and in `.claude/skills`, which Claude Code reads; it is short enough to be read whole, as the specification asks, since the documentation comes from the server.

Each says the version that wrote it, and the same command rewrites them after an update, so what the agent reads is never older than the compiler that checks it. `--check` lets CI say when they are stale.

## What is next

From the research, in this order: a measure of the claim, the same tasks given to an agent in Skelpy and in TypeScript; tools on a running server, read-only, or signed and confirmed by a person; the grammar for constrained decoding.
