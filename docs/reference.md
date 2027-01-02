# Reference

Forms the interpreter in this repository accepts, including changes that are not in a release yet. Released versions are in the [changelog](../CHANGELOG.md). The [guide](guide.md) explains why the forms are shaped this way.

## Commands

```
skelpy dev [file.sky | folder] [--port <port>] [--host <address>] [--slow] [--at <instant>] [--take-over | --fresh]
skelpy check [file.sky | folder] [--db] [--json] [--fix] [--log <file.log>]
skelpy explain [name]
skelpy map [file.sky | folder] [--json] [--diff <file.sky | folder>] [--field <Record.field>]
skelpy doc [file.sky | folder] [name] [--out <folder>] [--check] [--json]
skelpy surface [file.sky | folder] [Screen] [--json]
skelpy why [file.sky | folder] [Screen] <name> [--data <folder>]
skelpy place [file.sky | folder] [--nodes <a,b,c>]
skelpy move [file.sky | folder] <from> <to>
skelpy mcp [folder] [--remote <url>]
skelpy agents [folder] [--check]
skelpy test [file.sky | folder] [--only <module | words>] [--runs <n>] [--json] [--simulate [--seed <seed>] [--nodes <n>]]
skelpy bench [file.sky | folder] [--only <module | words>] [--time <time>] [--against <file>] [--json]
skelpy graph [file.sky | folder]
skelpy build [file.sky | folder] [--host] [--runtime <folder>]
skelpy call [file.sky | folder] <effect> [arguments...] [--remote <url>] [--in <id>] [--data <folder>]
skelpy person [file.sky | folder] <id-hex> [--data <folder>]
skelpy processing [file.sky | folder] [--json]
skelpy security [file.sky | folder] [--out <folder>] [--json] [--check] [--runs <n>]
skelpy forget [file.sky | folder] <id-hex | lost-keys> [--data <folder>]
skelpy status [file.sky | folder] [--json] [--remote <url>] [--data <folder>]
skelpy operator [file.sky | folder] <link | unlink> [--data <folder>]
skelpy copy [file.sky | folder] <dest> [--data <folder>]
skelpy restore [file.sky | folder] <copy> [--data <folder>]
skelpy package <name>
skelpy add <folder | url | name[@version]>
skelpy install
skelpy publish [folder]
skelpy --help | --version
```

Each command takes only its own flags, each flag a value of its kind, and as many arguments as it says. A command or a flag it does not know, an `--at` that is not an instant, or a port that is not one is a usage error: it names what is wrong, suggests the nearest name, and exits 2. `skelpy <command> --help`, or `skelpy help <command>`, says one command and exits 0, and `--version` says the version and the commit. A mistake in the program is shown with its line and exits 1, and so is a failure the command knows of, in one line. Anything else is a fault of skelpy: the command shows it whole, asks for it to be reported, and exits 70. After `--`, every word is an argument, for one of `call` that starts with dashes or that names a program.

A command of a program takes the program first: its `.sky` file, its folder, when the folder's `sky.json` names the program's file with `main`, its `sky.json`, one of its views, or one of the modules it reads, and is of the whole program: `skelpy check orders.sky` checks the program that imports `orders`. Without one it is of the program of this folder, or of the nearest one above, by its `sky.json`: `skelpy call shop.sky buy 3`, or `skelpy call buy 3` in its folder. A program written after another word, `skelpy call buy shop.sky 3`, is a usage error that says the order, and not a text given to `buy`. `test` is of every program under this folder when none is given, and of that one when the folder is a program's. A `sky.json` may say `"skelpy": ">=0.4.0"`, the oldest skelpy that runs the program, and an older one stops and says so before it reads anything.

### While a program is written

`dev` serves the program at `http://localhost:4173` to this machine only; `--host 0.0.0.0` opens it to the network, and the first line says where it listens. It answers to `localhost`, to an address, to a name of the network it is in, and to the name `--host` gives, and to no other, since any site may give its name this machine's address; behind a proxy or a tunnel, `SKELPY_TRUST_PROXY=1` lets it answer to every name. The log is `<file.sky>.log`, next to the source. With `--take-over`, started while another server holds the log, it takes that one's place, without the program going down ([An update](#an-update)). With `--fresh` it starts with an empty log, for a program that is still being written, whose records change as it goes: the log that was there is kept beside it, `<file.sky>.log.replaced`, and `skelpy restore` puts it back. `check` compiles the program, with the tests in its files and in those beside its modules, `orders.test.sky`, and reports every mistake without running it. The folder of a package, whose `sky.json` names no `main`, is its front: `lib.sky`, or its one file. With `--db` it also asks each database the program connects to about each of its statements (see Databases). It says too which `.sky` files of the folder no file imports, and which test files are beside no module, since nothing in them runs. With `--json` it prints one document, `{ "ok": false, "errors": [{ "file", "line", "col", "reason", "help", "kind", "fix" }] }`, and exits 1 when there are any; beside the mistakes it holds `fixed`, `notes`, `log` as `{ "file", "ok", "events" }` or with its `problems`, and `databases`, each `{ "name", "ok", "statements", "problems" }`, when there is something to say of them, and `reason` when the check could not start. `kind` names the kind of the mistake, whose page `skelpy explain <kind>` prints ([mistakes](errors.md)); `fix`, when the compiler is sure how to mend it, is `{ "title", "edits": [{ "line", "col", "endLine", "endCol", "text" }] }`, lines and columns from 1 and the end the first character after what is replaced. It is sure of a name one slip of the keys from a single declared name, written as the file writes it, and of an import or a `use` that nothing uses, or some of whose names nothing does, on a line of its own in a file with no other mistake, which may be the name it brings, misspelled; an edit is given only when the file holds, at its place, what the compiler expects there. With `--log <file.log>` it reads that log, also while a server holds it, as a server opens it and without running anything that waits in it, and says what of it the program would lose ([The log](#the-log)), each on a line, and exits 1 when anything would be; a new version is checked so before it takes the place of the running one. With `--fix` it makes those edits in the program's files, never a package's, keeping each file's byte order mark and line endings, says each one at the place the check found it, and checks again, round after round, until the program compiles or no sure edit is left; then it says what is left as `check` does. A program whose screens or components are written with the nodes of Skelpy, which no longer compile, has them moved to views first: each becomes a `.skyview` beside its module, named with a capital letter for each word, `price_tag` as `PriceTag`, the entry's beside the entry and a module's in a folder of the module's name, each node an element with a class of its own name, `<div class="sky-column">`, and its look a `style`; `skelpy.css` gives those classes what the nodes looked like; the module exports what its views read and loses an import only they used; and a `sky.json` is written when there is none. A `layer` becomes a `<dialog>` that Escape closes as it did, an input's call is sent on Enter, or as it is typed with `live`, and waits on its `check` by `when`, and an `Int` input says when it does not hold one; an input's local is declared, and a scroll is the window of the flow its rows come from. A screen whose name changes, as one of a module is now named by its file alone, says `was` with the name the log knew, so the windows open on it stay. What a view cannot say as the nodes did, an input's `else` call, is said in a line `note:` with its place. A program of one file that shares its folder with other programs is not moved, since its views would be theirs too: it is moved to a folder of its own first. A mistake that is a rule working, as an `allow` missing or a field a view does not show, has no sure edit: its page says how to decide it.

`explain` prints the page of a kind of mistake: what it means, why the language refuses it, and a program with the mistake and mended. With no name it lists them.

`map` prints the rules of a program in its own words, computed from it: for each effect, who may call it, what it holds whole, what it refuses and when, who runs it, what it changes, schedules, reads from a database, and writes to one, and the bounds it says, of its commit, its wait, and the rows of each `declassify`, its own or of a pure it calls; for each piece of state, the effects that change it and the screens that show it; the flows, with how many rows a window holds of each, the views, the enums with their tags, the pures that a rule reads, an `allow`, a refusal, a `where`, or an invariant, with what each gives, the migrations, the personal fields, the clock, the gates, with how long each keeps the keys it took, the databases, each model and service at its address with the variable of its key and how long it is waited for, and the invariants. For each field of each record it says who sees it and through what: a view and the flows and screens that show it, of the row itself or of one that holds it, `rows: List[Item]`, only the person a personal field or a field `to` a person names, a total a screen receives, a view that reads it from a replica, a shared value a screen shows, a message that carries it to another effect, what an effect gives back to a gate, another system that is sent it, and what an effect says when it refuses, a `reject` or an `err` made of it; a field nothing shows says that no window sees it. Its last part, the guarantees, says where each value can go as the compiler enforces it, one sentence each: each field of each record, to whom and through which flow, only as a total, as a copy, to the effect a message goes to, or to another system, and that a person's field is cleared by `forget`; a field that reaches no window says so; each shared value, to the windows of which screens, or none; and each secret, to no window and no log; and it says of each effect that asks another system and then changes something that what came back is kept in the log, in the event of its call. `--field Booking.note` prints that one line. `--diff old.sky` says only what changed from that version, for a person who reviews a change by its logic: `~ effect borrow: refuses - "it is out", when loans.count(|l| l.tool == tool) > 0`. Nothing a program does is changed without a line, down to the lines of an effect and of a pure that something reads, `~ pure late: + fee(rate, days) * 3`; a body of which more than twelve lines changed is to be read whole, and says so. What one change does is said once: the fields that a flow comes to show are one line for each record, what an effect changes is said of the effect and not again of the value, and what was renamed or moved, as its `was` says, is said to have been and compared under its new name. `--json` prints either as data, the bounds of each effect as `bounds`, the rows of each flow as `rows`, and every pure the program reads. The map says a bound by its number, not by how or where it is written: an effect's `commits` and `waits` when they are not the language's, so writing `commits 64.kib` changes nothing, and each `declassify` with the rows it counts, named by what it is written to, `the declassify written to total`, so a line moved changes nothing either.

`surface` prints what a screen receives and may do, which no one writes and the compiler knows: its address and who may open it; each name it reads and where that lives, on the server and kept current, a flow with its view, which rows, how many, and which of its fields are a person's or a copy that may be old, a total, the address, the window (`local`), presence, the device only (`own`), a text of the window's language, or the state of a call; each pure the window runs and what of the server's state it reads; each effect it may call, who may, and what it changes, forgets, calls, schedules, and writes; and the screens it opens. A value only an `allow` compares with is not there, as no window receives it. Without a screen it prints every screen, and `--json` prints it as data.

`why` says why a value is what it is. With a screen, `skelpy why shop.sky Home o.note` says through which flow, view, and `allow` a name the screen reads reaches the window, and that a person's field reaches only that person's window, and the windows a view shows it to, and every other sealed; `limit` is the page's own where it has one, and `app.limit` the program's. Without one, `skelpy why shop.sky orders[<id>].qty` reads the program's log and prints each event that changed the value, `stock`, a row `orders[<id>]`, or a field of it, an entry of a map or a set by its key, `'prices[tea]'`, or a collection or a table whole, each row or entry an event wrote said by its id or its key, with its number, its time, the effect, its caller, the clock, the operator, or a gate by name, and from what to what; a person's value is said to have changed, and not printed. A value of a module is named with it, `members.limit`, or by its name alone when no other module has one of that name.

`place` prints where each domain of the program runs on many nodes ([Many nodes](#many-nodes)): for each shared name, the group it is kept in, and with `--nodes a,b,c` the node of that group; spread by row; or with its organisation; and why. What cannot be placed is said: an effect that keeps an organisation's rows with a value of the whole program, and one outside the organisations or across them that locks a collection of theirs, or finds a row of one by the row's own `Id`, since an organisation's rows are on the node of the organisation.

### The pages of a program

`doc` writes the pages of a program, or of a package, in `doc/` beside it, or in the folder `--out` names, from what its files say already ([design](design/documentation.md)). `skelpy doc quarry` writes a page for this file, `quarry/doc/stones.html`:

```sky
// What a stone is, and how it is told from another.

enum Size { Pebble, Block }

// The size of a stone of some grams, one of `Size`.
export pure size_of(grams: Int) -> Size {
  if grams <= 1000 { Pebble } else { Block }
}

test "a kilogram is still a pebble" {
  expect size_of(1000) == Pebble
}
```

- **The comment just above a declaration** is what its page says of it, and there is no other form to learn. The first comment of a file is of the file, when a blank line or its imports follow it; that of a view is the `<!-- ... -->` its file starts with. Paragraphs, lists, `` `code` ``, `**what matters**`, links to an `http`, an `https`, or a `mailto` address, and lines of code between ```` ``` ```` are read as in Markdown, and anything else is as it is written. A name in `` ` ` `` leads to its page: one of the file, `` `Size` ``, or of another, `` `stones.Size` ``.
- **What the compiler knows** is beside it, as `map` says it: who may call an effect, what it refuses and changes, what changes a value and where it is shown, who sees each field. So are its signature, whose names lead to theirs, and all of its code.
- **Its examples are the tests that name it.** The shortest is shown whole, and the others are linked. An example that is a test does not grow old: it runs.
- **Of a program** the pages show every declaration of every file, its screens and its components, and its tests. **Of a package**, the one that is documented or one that the program uses, they show what it gives and no more, by the names a program uses it with: what it exports, what one of its files gives again of another it keeps inside, its components, how its kinds have interfaces, and the kinds that those are written with; and its version.
- A page is HTML, whole by itself, with no script and nothing read from elsewhere: a folder of them opens from a disk, or from any server of files. `index.html` is the first, and `every-name.html` lists every declaration. Run again, `doc` writes only the pages that changed, takes away one whose file is gone, and never writes over a file that it did not make, nor over the page of another program: the second of a folder is given its own with `--out`.
- `skelpy doc quarry stones.size_of`, or `size_of`, prints what is said of one declaration, of a module, or of a package, on the terminal. `--json` prints it as data, and all of it when no name is given.
- `--check` writes nothing, and exits 1 when something that is exported has no comment, or when a comment names what is not there, `` `stones.sise_of` ``, or the tag or the field that a kind does not hold, `` `Size.Bloc` ``, each with its place: for the CI of a package. With `--json` it prints `{ "ok": false, "errors": [{ "file", "line", "reason" }] }`.

### For an AI agent

`mcp` serves the language to an AI agent over the Model Context Protocol, on standard input and output (docs/design/ai.md). It gives the reference, the guide, and the pages of the mistakes of this version by section, of each section a part at a time, `reference/types/match`, and how to write Skelpy as one, `skill`. It checks the programs under the folder, a text of one file before it is written, and a log before a new version runs on it; makes the edits the compiler is sure of, `fix`; moves declarations and modules, `move`, as `skelpy move` does; runs their tests, also many times over as `--simulate` does; says what they and the packages they use declare, `doc`; maps them, writes their security reports, reads what their running servers hold, and changes it once a person says yes, and nothing outside it, a link that leads out of it included; a mistake comes with its kind and, when the compiler is sure, its edits. It speaks the revision of 2026-07-28 and answers `initialize` from a client of 2025. An agent is told to start it with `{ "mcpServers": { "skelpy": { "command": "skelpy", "args": ["mcp"] } } }`. The server of a program is read on this machine through the lock of its log, which says its port and its token, or at the address `--remote <url>` names, each read signed with `SKELPY_OPERATOR_KEY` under `SKELPY_OPERATOR_KEY_ID`, which the server finds in its `sky.operator.json`, as for `skelpy call --remote` (docs/design/operate.md): `server_state` gives a value, a row, or a field as it is now, `server_events` the last events or those after a number, each with its time, its effect, who called it, and the names it changed, `server_log` the last lines of the server's log, and `server_status` how it goes, as `skelpy status` says it; `why` answers from the running server when there is one. A person's value is given as `"a person's value"`, never in clear. Two tools change the state, and only once a person has said yes: `server_call` calls an effect as the operator, with its arguments as words and `in` for its organisation, as `skelpy call` takes them, and `server_forget` forgets a person, as `skelpy forget` does. The first call of either runs nothing: it answers with a request for input of the protocol (`elicitation/create`, in form mode), whose message says what will happen in the words of `map`, the effect, its arguments, who may call it, and what it changes, or what a forget clears and that it cannot be undone, and asks for one yes; the client shows it to the person and sends the call again with their answer and the state it was given. The state is signed with a key of the `skelpy mcp` process, names the call and what the person was shown, lives five minutes, and is taken once: a yes runs the call and says its outcome, a no or a dismissed question runs nothing, a yes sent again runs nothing again, and a state for another call or not given by this process is refused. A question too old, or about a program that has changed since, is asked again. A client that does not say it can ask a person, in form mode, with the revision of 2026-07-28, is told so and nothing runs; the operator runs the call with `skelpy call`.

`agents` writes into a folder, the current one when none is given, what an AI agent opened there needs: the server `skelpy` in `.mcp.json`, kept beside the servers already there; a section of `AGENTS.md` between `<!-- skelpy:begin -->` and `<!-- skelpy:end -->`, with the few rules an agent must follow in Skelpy, and where the rest is, what is outside the markers kept; and an Agent Skill, `skelpy`, in `.agents/skills/skelpy/SKILL.md` and `.claude/skills/skelpy/SKILL.md`, where the agents that read skills look for them, with the loop of a change, what is unlike other languages in files, values, effects, and who sees what, and the steps on a program that runs: read through its server, tell the person, change the state only by an effect it has and on their yes, and change the program when no effect does it, checked against the log and put in place with `--take-over`. Each says the version of skelpy that wrote it, and running the command again after an update rewrites them; a skill of that name that skelpy did not write, and a `.mcp.json` that is not JSON, are kept and said. `--check` writes nothing, and exits 1 when a file is not as this version would write it.

### Running the tests

`test` runs the tests of one program, or of every `.sky` file under a folder, the current one when none is given, leaving out `packages/`, `dist/`, `release/`, `node_modules/`, and hidden folders. It says each program, each test that does not hold with its line and what was found there ([Tests](#tests)), then how many tests ran in how many programs; a program that does not compile is said, and the others run. A test `for all (...)` runs with a hundred values or more, the same each time, or with `--runs` ([Tests](#a-test-for-all-the-values-of-a-kind)), and one `for each (...)` with each value it names. It exits 1 when a test fails, when a program does not compile, or when there was no test to run. `--json` prints it as one document.

`test --simulate` runs each test a thousand times, or `--runs` times, each time with what a server meets between the lines of the test, chosen by a seed ([the generator of a seed](spec/seed.md)): the messages of `after` with a key delayed and delivered in another order, a message delivered a second time by its key, the clock moving on by up to a second, the server stopping and starting again from its log between two commits, what it asks of [other systems](#what-other-systems-are-asked) answered late, and the calls that a test makes [at once](#calls-made-at-the-same-moment) made in any order. After each step every `invariant` must hold, and a message delivered again must change nothing. Before each `expect` the messages that can be delivered are, in an order the seed chooses, so an `expect` checks what the program ends in; `expect reject` and `expect failure` check the answer of the call before them, as always. A test that breaks is said with its seed, the rule it broke, its last steps, and the command that replays it: `--seed <seed>` runs that seed alone and says each step. Two people who act at once have no order between them, as messages of two intents have none, so a test that needs Anna's booking to be confirmed before Luigi asks says so with an `expect` before Luigi's line; a simulation finds a test that leans on an order the server does not promise. A test that holds a time to the millisecond says it with `at`. With `--nodes 3` each test runs on three nodes of a cluster ([Many nodes](#many-nodes)): a person's window stays on a node the seed chooses, a line of no person runs at any, each call runs on the node of its domain, a gate's message taken there once for its key and a `queue ... full` holding that node's queue, the state a test starts from, `stock = 0`, is put where it is held, each row of a collection on the node of its row, and between two lines a node delivers what it sent itself, by the pass a server makes or one message alone, and the network loses, repeats, and reorders the messages and the copies between the nodes, starts a node again from its log, and leaves a node without answer for a while. Before each `expect` every message and copy arrives, and the check reads the state as the windows of the node the call ran on see it, with `history` that node's log; every invariant holds of what each node's windows see. The nodes reach the same databases.

### Running the benches

`bench` measures the `bench` blocks of one program, or of every program that `test` finds under a folder, and says for each, with each of its values, how long a turn of what it measures takes and how many steps it computes ([How fast it is](#how-fast-it-is)). Each is measured for a second, or for `--time`, as `--time 200ms`, and all those of a program take turns. `--only` measures those of one module, or whose names hold some words. `--json` prints one document, `{ "ok": true, "benches": [{ "file", "bench", "with", "nanoseconds": { "median", "low", "high" }, "steps", "logged", "turns" }], "programs": 1, "failures": [], "errors": [] }`, and `--against <file>` compares with one printed before, which adds a `before` to each: what it cost then, and `now`, which is `slower`, `faster`, or `as before`. It exits 1 when a bench stops, when a program does not compile, or when there was none to measure, and not when one is slower than it was. `skelpy test` runs no bench.

### Reports

`processing` prints the record of processing that article 30 of the GDPR asks of whoever holds personal data, from the program alone: for each `purpose`, its sentence, the personal fields kept for it, whose each is, how long it is kept, and who receives it, as the guarantees of `map` say; the declarations that use it, and the databases those write to. The personal fields kept for no stated purpose follow, and then where all of it is kept and the rights a person has, `person` and `forget`. `--json` prints it as data.

`security` writes the program's security report, `security.md`, and its software bill of materials, `sbom.cdx.json` in CycloneDX 1.6, into `security/` beside the program or the folder `--out` names (docs/design/security.md). The report is the technical documentation the Cyber Resilience Act (Regulation (EU) 2024/2847) asks of a product, in the order of its Annex VII, as far as the program says it: the product; its architecture, and where each field of a record goes; its attack surface, every route the server answers with who may use it and how much it reads, each gate, each system the program reaches, and each widget; what each screen receives and may call; how a fix reaches the users; the risk assessment, each requirement of Annex I, Part I, with how the program meets it and who answers for it, Skelpy, the program, the operator, or the manufacturer, naming the effects open to anyone that change something and the personal fields kept for no stated purpose, and the program's longest wait for the queue, its largest commit, and how long its models and services are waited for, as its effects and secrets say; and the evidence of its tests, each run once and `--runs` times under the simulation, 1000 when not given. What only the manufacturer knows is read from the `security` of `sky.json`, `{ "manufacturer", "purpose", "contact", "disclosure", "support", "standards" }`, each a text, `support` a day as `2031-12-31` and `standards` a list; what is missing is listed at the end of the report, never made up. The bill of materials holds the program, Skelpy, the platform the server runs on, the Rust that compiled it, each package at the hash its lock holds, each widget's file with its hash, and, as services, each system the program reaches, and is the same file for the same program. `--json` prints both as JSON and writes nothing; `--check` writes nothing and exits 1 while the manufacturer has something still to give or a test breaks, for CI. The report is evidence for the manufacturer, and not a declaration that the program conforms.

### A built server

`build` writes `dist/`: the screens, the browser runtime, and a standalone server of that program, `dist/<name>-<system>`, for this machine and for Windows, Linux, and macOS, or for this one alone with `--host`. Each screen the compiler of screens takes whole is also a module of JavaScript, `dist/screens/<Screen>.js`, beside `dist/front.js`, what those modules are drawn with and nothing the screens of the program do not reach: the two draw the screen in any page, with no engine of the language ([screens compiled to JavaScript](design/compiled.md#what-a-page-downloads)). An expression JavaScript does not compute as the language does, a `Decimal` shown, a number past 2^53, is asked of the engine, which is beside them when a screen may ask it, `dist/engine.js`, `dist/engine.wasm`, and `dist/screens/<Screen>.e.js`, and which a page downloads only once it asks ([the engine as a reserve](design/compiled.md#the-engine-as-a-reserve)). `build` says each expression that is always the engine's, ``Home asks the engine: line 7, a hole of the kind `Decimal` ``; one it does not name is asked only when a value leaves what JavaScript holds exactly. What an earlier build wrote of the screens and this one does not is taken away. The built server serves the page of those modules when every screen of the program is compiled, which downloads no engine but for such an expression ([with a Skelpy server](design/compiled.md#with-a-skelpy-server)). When one screen is not, it serves the window that interprets a screen, and `build` says each such screen after what it built, with the line of the view and what it holds, as ``Page is drawn by the engine: line 17, a `<dialog>`, which is not compiled yet``. A server is the `skelpy` command of its system with the program after it: its source, `app.css`, `sky.lock.json`, and the packages it uses, checked against the lock when it is built. `skelpy` builds for its own system, and for another with `--runtime <folder>`, a folder that holds `skelpy-<system>` as a release publishes them, for Linux on x64 and on ARM, Windows, and macOS on Intel and on Apple's chips. A system that has no command is reported and skipped; the command fails only when nothing was built.

A built server keeps its log beside itself, `<name>.sky.log`, or in the folder given by `--data <folder>` or `SKELPY_DATA`. It listens on every address, or on `--host <address>`, at `--port <port>` or `PORT`. `--version` prints the program, the version its `sky.json` says, and the version of skelpy it is built on, `notes 0.1.0 on skelpy 0.6.0`, and `--help` its flags and its commands. `--take-over` starts a new version in the place of the running one, as `dev --take-over` does ([An update](#an-update)).

It has the commands of the operator too, `call`, `status`, `person`, `forget`, `operator`, `copy`, `restore`, and `why`, and `check`, on its own log, so the machine it runs on needs neither skelpy nor the source: each is written as below without the file, `./notes-linux-x64 call write 1 "first" --data /var/lib/notes`, and asks the running server when there is one. `check` says whether the program it carries reads the log that is there, as `skelpy check --log` does, which is asked before a new version takes over. `skelpy` runs the same commands on the log of a built server when `--data <folder>` names the folder of its data: the log is then `<folder>/<file.sky>.log`, and without it the one beside the file.

### On a program that runs

A log has one writer, which holds the system's lock of the file `lock` in the log's folder, and says who it is in `holder` beside it. While `dev` or a built server holds it, `call`, `forget`, and `copy` ask that server, on loopback, with the token `holder` says, whichever address it listens on and whether or not it serves TLS; a second server on the same log stops and says which process has it. A command that writes to the log itself holds it a moment, and a server that starts, or another command, waits for it, ten seconds at most. The system lets go of the lock when the process that holds it ends, however it ends, so a server stopped from outside leaves nothing to clear, and one started right after it was killed waits until the lock is free. `restore` puts a copy back in place of the log when nothing holds it and the copy is a log of that program. The log it takes the place of is kept beside it, as `<file.sky>.log.replaced`, unless the copy holds every event of it: that folder is a copy as any other, so `skelpy restore app.sky.log.replaced app.sky` undoes a restore, and removing it is the operator's job. A log whose people's values are sealed with keys that are not beside it is opened by no server and no command that writes, which would give each person another key: put back its file `keys`, or, when it is lost for good, say so with `skelpy forget lost-keys app.sky`, and what the log held of its people reads as forgotten from then on.

`status` asks the server that runs the program how it goes, and says since when it runs, the last event, how many windows are open on each screen, the calls that wait for another system to answer, and what waits to run, a job of `after` or a message, those due first first, each with the event that sent it, when it is due, how many times it did not run, and why; then each job of `every` with its next run and, when the run it is to make did not run, why, the variables of the environment the program reads that are not set, and the last ten lines of the server's log. `--remote <url>` asks the server at that address, signed as `call --remote` is. Of a log no server holds it says what the log holds. `--json` prints it as one document, for what watches a server.

The server's log is what a server writes on its standard error: what it could not do, what it refused, and what it did on its own, a line each, after its time, `2026-12-25T09:30:00.120Z ship: bank: the service answered 503 (line 15)`. It says a call that stopped, with the line of the program, and one an `allow` refused; a mistake met in a pure says the pure and its line, then each pure that called it, `judge: division by zero, in math.mean at math.sky:3, called by math.spread at math.sky:7 (line 8)`, a pure that calls itself once, `in down at line 13, 6 times`, and eight of them at most, `and 33 more`; a job or a message that runs again later, or no more; a request a gate, the operator's route, or a node did not take for its signature; a window or a code refused to an address or a person over its share; as it starts, each variable of the environment that is not set; and a log given to a new version. A line said again within a minute is counted, and said once more after it, `..., 41 more times in the minute after`, so a system that is down, or one who floods the server, does not hide the rest. The last thousand lines are kept in memory for `status` and for an agent.

`call` runs an effect as the operator. The words after the effect are its arguments, one word for each parameter: `Text` as it is, a number as its kind's `parse` reads it (`-3`, `0.22` for a `Decimal`, `1.5e3` for a `Float`, without `_` or `0x`), `Money` as a whole number of minor units, `Id` as 32 hex digits, `Time` with its zone, `2026-12-25T09:30:00Z` or `2026-12-25T09:30:00+01:00`, `Duration` by its units, `"1h 30min"`, `Date` as `2026-12-25`, `TimeOfDay` as `09:30`, `Zone` as `Europe/Rome`, `Zoned` as a text shows one, `"2026-12-25T09:30:00+01:00 Europe/Rome"`, `Bytes` in hex, `Bool` as `true` or `false`, and a tag by its name; one that holds values is JSON, `'{"Rect": [3, 4.5]}'`. An `Option` is `none`, or the word of what it holds, and `some(none)` is the text `none`. A `Result` is `ok(3)` or `err(SoldOut)`, around the word of what it holds. A list, a tuple, a map, a set, a record, and a `Json` are [JSON](#json), `'["a", "b"]'`, in which a name that no field has is a mistake. A number its kind does not hold, or a day the calendar does not have, is a usage error, which says what the kind takes. After `ok`, what the effect gave back is printed on a line of its own in the same form, so `course=$(skelpy call app.sky open_course "Spanish A1" ... | tail -1)` keeps it for the next call. `skelpy call projects/booking/booking.sky open_slot 19:00 4` opens a slot. A trimmed log prints a line on standard error and leaves `ok` on standard output. `--remote <url>` sends the call to the server at that address, on another machine too, signed with `SKELPY_OPERATOR_KEY` under the id `SKELPY_OPERATOR_KEY_ID`: the signature covers the effect, its arguments, the time, a word used once, and the organisation of `--in`. In a program with a tenant, `--in <id>` names the company an effect of one runs in, `skelpy call teams.sky add_project Rockets --in <company>`, which must be there; an effect of a company called without it is a usage error. The server takes it when its `sky.operator.json` (beside the program for `dev`, beside the log for a built server) holds that key, active, the stamp is within five minutes of its clock and not before it started, and the word is new.

`operator link` asks the server that runs the program for a code, which it prints; given at `/account` in a window, where a code from another device is given, it makes that window the operator, as `allow caller == operator` and `skelpy call` know it, from then on and after the server starts again. A code is given once and lives five minutes, and an address that gives codes that are not there is told to wait, as for a device. `operator unlink` makes every window that is the operator a stranger again, and closes it; it asks the server that runs, or, when none does, writes the log itself. A window that is the operator holds the operator's power in its cookie, so it is a device the operator keeps as they keep the operator's key.

`person` prints as [JSON](#json) everything the program holds about the person with that Id, for them to read and to take elsewhere (GDPR articles 15 and 20): `erasing`, each service and each node of a cluster that has not yet said it deleted them; `values`, each value that holds something of theirs, a row whole with where it is, `tickets[<id>]`; `waiting`, each message and each job of `after` not yet delivered that carries something of theirs, with the effect it goes to and when it is due; `history`, each value of theirs that the log still holds and the state no longer does, with the number and the time of its event: what was written before, and what a call someone else made was given of theirs, gave back, or sent; `rows`, each row that names them by their Id and holds nothing of theirs; and `calls`, each call they made, its number, its time, the effect, and what it was given by the names of its parameters. Another person's value in any of these is `"another person's value"`, what the log keeps of a call as several people's is `"a value of several people"`, and neither says what it is. It reads the log with the keys beside it, as the server would after a restart, and `forgotten` says whether `forget` has run for them and `erasing` is empty. Their values are `"forgotten"` as soon as it has run here.

`forget` forgets the person with that Id, given as 32 hex digits, as the `forget` statement does, and deletes their keys, so nothing the log holds of them is read again. It runs the effect `forget` that every program has and that only the operator may run, which is, as if the program said it:

```sky fragment
effect forget(subject: Id) {
  allow caller == operator
  forget subject
}
```

When the log holds nothing personal of that Id, it says so, as it does of an Id mistyped, and still asks the services and the nodes.

`copy` writes the log to another folder, a store as the log is: its root, its checkpoints, and its segments up to the last commit, which a running server only appends to, so the copy is the log at one commit. It is written beside its place and renamed into it once it is durable, then read back with the program, which says how many events it holds. Into a folder that is not a log it is written as `<file.sky>.log` there. It takes the place only of a log that no process is writing, so a program or anything else is never overwritten; and that one is let go of when the new copy holds every event of it, as one made each night to one place does, and kept beside it, as `<dest>.replaced`, when it does not, as when the log was begun again since. The copy holds each person's values sealed with their key and not the keys, which stay beside the log, so `forget` reaches the copy as it reaches the log; removing the copy is the operator's job.

### Packages

`add` installs into the program of the current folder, or of the nearest folder above it that has a `sky.json`, as git finds `.git`; a relative folder is read from where the command runs. In the folder of a package it adds to what that package requires. `copy` does not replace a log that a server is writing.

### Environment and files

What the commands and a server read of the environment, and the files that are beside a program.

| Name | What it is |
| --- | --- |
| `PORT` | The port of `dev` and of a built server, when `--port` is not given. Not a port is an error |
| `SKELPY_DATA` | The folder of a built server's log, when `--data` is not given |
| `SKELPY_REGISTRY` | Where `add` finds a package given by name: a folder, or an `https` address |
| `SKELPY_OPERATOR_KEY`, `SKELPY_OPERATOR_KEY_ID` | The key that `call --remote` signs with, and its id, `operator` when not set |
| `SKELPY_TRUST_PROXY` | `1` when the server is behind a proxy it trusts, so a caller's address is the last one in `x-forwarded-for` |
| `SKELPY_TLS_CERT`, `SKELPY_TLS_KEY` | The certificate, with the chain of its authorities after it, and its private key, files of PEM, that the server serves TLS with: its page, its routes, and its windows' sockets over https, and its cookie `Secure`. A certificate renewed in its files is served from the next connection, without a stop; one that cannot be read leaves the one before served |
| `SKELPY_CORES` | How many cores a server alone runs its domains on, from 1 to 64, each a node with a thread and a log of its own ([the cores of a server](#the-cores-of-a-server)). Not set, it runs on as many as wrote its logs, and on one when there are none |
| `SKELPY_NODES`, `SKELPY_NODE`, `SKELPY_CLUSTER_KEY` | The nodes of a cluster with their addresses, the node or the nodes this server hosts, and the key that signs what the nodes send each other ([Many nodes](#many-nodes)) |
| `SKELPY_CLUSTER_CA` | A file of PEM of the authorities the certificates of the other nodes of a cluster are held to, beside the ones the system trusts |
| `sky.json` | The manifest of a program, which `add` writes, or of a package. A program's may say `main`, its file, `skelpy`, the oldest version it needs, and in `require` a package by its path, `"common": { "path": "../common" }` |
| `sky.lock.json` | The version and the hash of each package the program uses |
| `sky.operator.json` | The operator's keys, `{ "keys": [{ "id", "secret", "active" }] }`, beside the program for `dev` and beside the log for a built server; never in what a server carries |
| `sky.published.json` | What `publish` wrote: the version, the signature of each export, and what a log keeps of each record a program may have rows of, which the next `publish` compares with |
| `<file.sky>.log` | The log, a folder: its root, its segments, its checkpoints, the people's keys, and the lock of its one writer. A log of SQLite or of the file of 0.3 found there is taken over when it is opened, and kept beside it as `<file.sky>.log.sqlite` or `.file` |

## Keywords

`if` `else` `match` `for` `in` `while` `break` `continue` `return` `let` `var` `as` `is` `not` `and` `or` `true` `false` `none` `some` `anyone` `history` `presence` `preview` `pending` `forgotten` `declassify` `allow` `reject` `drop` `forget` `after` `stop` `tell` `expect`

These start a line of an effect or a value, or go on from one, and are the only words a program cannot use as a name; one written where a name goes is refused as a word of the language. A field is read after a dot, so any word names one, these too: `record Booking { for: Id, in: Date, message: Text }`, and `booking.for`. A line of a test does not start with `session anna`, `close session anna`, or `gate name` unless it is that form.

Other words are words only where a form puts them, and names everywhere else: those an item starts with, `shared`, `replica`, `record`, `enum`, `view`, `message`, `flow`, `pure`, `effect`, `secret`, `gate`, `test`, `bench`, `migrate`, `every`, `export`, and `use`, on a line that starts with one and goes on as that item does; `screen`, `local`, `own`, and `derived` in the setup of a view; `personal` before a field of a record; `failure` after `expect`; `go` before a screen, and `back`, in the action of an event and after `tell`; the nodes of a screen written before 3.9 (`column`, `row`, `text`, `button`, `input`, `scroll`, `table`, `cell`, `layer`) and the options of its input (`label`, `check`, `hint`, `placeholder`), which `skelpy check --fix` reads to move it to a view, `key`, `limit`, `where`, `sort`, and `locks` in their forms, `at` before a duration and after the duration of `every`, `all` and `each` after the `for` of a test, `measure` before the block of a bench, `import`, `interface`, and `implement` where an item starts, `self` as the first parameter of a pure of these two and `Self` as a kind in them, `was` after a `shared`, a record's or an enum's name, an effect's header, a secret's source, or a gate's header, and in the setup of a screen's view, and `queue` before `name full`, `purpose`, `retired`, and `log keep` where an item starts, `tenant` and `relation` where an item starts and `outside tenant` and `across tenants` after an effect's header or in a screen's setup, `keep` after a field's kind, `commits`, `waits`, and `steps` in an effect's header, and `keeps nothing`, `forget`, and `waits` after the address of a model or a service. What is asked of a list, `map`, `fold`, `sum`, `first`, is a method, whose names are of no one: a pure or a parameter may be called so. `ok(x)` and `err(x)` are a `Result` unless the program has a pure or an effect of that name. So `record Line { text: Text, key: Text, limit: Int }` compiles. A name that something is bound to, as in `is some(found)`, is not a keyword.

The grammar of the language is written in [its specification](spec/grammar.md), and published from it for constrained decoding, as GBNF for llama.cpp and as Lark, so a model that writes through such a decoder writes a program that parses. A part of a form said to be on a line, a currency, `keep` and `for` of a field, `for` after a call, `by` after a block, or the text and the arguments of a gesture, is on the line where what comes before it ends, the last line of a text that runs over lines. Each declaration of a file starts a line of its own, and so does each line of the setup of a view: the comment above a line is of one declaration.

A comma may stand after the last of a list between brackets, `place(total, note,)`, of parameters, arguments, kinds, items, or names, so that each may have a line of its own and a new one changes no other line.

After `tell`, the gestures are `focus`, `scroll`, `go`, `back`, and `download`, and no others. `go` takes a screen: `tell go Detail(id)`. `scroll` takes `"top"` or `"bottom"`, `focus` the name of an input, `back` nothing, and `download` the name of the file and the text that it holds: `tell download "report.csv"(text)`. The window hears it once the call commits, wherever the call ran, and whether a screen opens is asked of what the call wrote: a call that refuses tells its window nothing, and one whose person may not open the screen stays where it is and says so. What a gesture is given is on its line: a text or a call on the next line is a line of its own.

## Names

A name means one thing, and the compiler holds a program to it.

- A tag is a name of its enum, `Token.If`, or `tokens.Token.If` of the module `tokens`, and by itself, `If`, of the file too, when nothing else there has the name. So two enums of a file may each have an `If`, and a tag may be named as the record it holds, `enum Shape { Circle(Circle), Dot }`: there it is written with its enum, and by itself it does not compile, or is the record ([name-taken](errors.md#name-taken)).
- A top-level name is declared once, whatever it names: a `shared`, a `record`, an `enum`, a `view`, a `message`, a `pure`, an `effect`, a `screen`, a `flow`, a `component`, a `secret`, a `gate`. The error names the line of the first one. A test name is used once. A parameter, a field of a record, and a field of a view are given once.
- `caller`, `operator`, and `clock` are made by the language, and so is `tenant` in a program that keeps organisations apart. A program reads them, and a parameter, a `let`, a `local`, a loop variable, or a `shared` cannot take one of those names.
- A name made inside an effect, a pure, a flow, a component, a screen, or a test does not take the place of another name that can be seen from there. A parameter does not hide a `shared`. A `let` may declare a local again, as in Rust, `let total = total + line.price`: a parameter, a `let` before it, a row of a `for`, or a name a test of `if` holds; the new one is read from its line to the end of its block, and its own value reads the one before. A declaration of the program, a session, `caller`, `operator`, and `clock` are not declared again, and a row of a `for`, a name a test holds, and a name a function is given do not take the place of a local. Two blocks that do not contain each other may use one name, and so may two tests of an option, `is some(x)`.
- The one exception is a `secret` parameter: `effect charge(db: secret)` asks for the secret `db`, and it names it on purpose. An effect that uses a secret asks for it, to query a database, to ask a model or a service, to write to one, or to verify a text, so what it reaches outside is read where it is declared. It names a declared secret, the server gives it, and a call does not pass it: `charge(total)` for `charge(db: secret, total: Int)`.
- A secret is used in two ways only: to reach the system it opens, `db.query("select ...", x)` or `bank.get("/rate")`, and by `verify`: `pin.verify(text)` compares a text with the secret, and `hook.verify(body, code, "hmac_sha256")` says whether a code was made of a message with it ([Hashes and signatures](#hashes-and-signatures)), both in a time that does not depend on how much of it matches. A secret is not stored, compared, combined, put in a text, or read by a screen.

## Types

| Type | Meaning |
| --- | --- |
| `Int` | Signed 64-bit integer. A result outside the range ends the effect with nothing written, as a division by zero does |
| `i8` `i16` `i32` `i128` `u8` `u16` `u32` `u64` `u128` | A whole number of that many bits, an `i` kind with its sign and a `u` kind zero or more. There is no `i64`: it is `Int` |
| `Decimal` | An exact decimal number of up to 38 digits, all of which may be after the point. `1.50` is `1.5`: one number has one form |
| `Float` | A 64-bit binary number of IEEE 754, always finite: there is no infinity, no value that is not a number, and one zero |
| `Text` | Text |
| `Id` | A stable identity, 128 random bits, written as 32 hex digits. `Id.new()` exists inside an effect, and gives one that cannot be guessed from another; the log keeps it. `id.short()` is a `Text` of eight letters to read, `7KQH-3MZP`, which does not name a row: two identities may share it |
| `Bool` | `true` or `false` |
| `Money[eur]` | Integer minor units. `120 eur` is 1.20 EUR, and `120 jpy`, of a currency with no smaller unit, 120 yen. A `Money` always names its currency, three letters on the line where the amount ends, and two currencies never meet. A kind takes what it holds in brackets, `List[Order]` |
| `Time` | An instant, to the millisecond. In an effect `now` is the time of the event it makes, from the server's clock, and a replay reads the same one; the events of one millisecond are of the same time, so the time of a server is its clock's however many events a second it commits. A `Time` moves by a `Duration`, `h.made + 10.min`, and two are a `Duration` apart ([Time and the calendar](#time-and-the-calendar)). A pure and a page have no clock: a pure is given the time, `at: Time`, and a page shows one that the program keeps, `every 1.min { tick() }` writing it |
| `Duration` | A length of time, to the millisecond, before zero or after it: `10.min`, `5.s`, `1.day`, `250.ms` |
| `Date` | A day of the calendar, from the year 1 to the year 9999, with no hour and no zone |
| `TimeOfDay` | What a clock on a wall shows, `"09:30"`, to the millisecond, of no day and no zone |
| `Zone` | A time zone, `"Europe/Rome"`, or an offset, `"+01:00"` |
| `Zoned` | An instant and the zone it is read in, nine in the morning in Rome |
| `Bytes` | Bytes, any number of them ([Bytes](#bytes)) |
| `List` | A list. The rows of a `shared` one are read by their `Id`, `orders[id]`, and those of any other by their position too, `steps[0]`, an `Option`, as nobody else writes it |
| `(Int, Text)` | A tuple: two values or more, each of its kind, in order ([Tuples, maps, and sets](#tuples-maps-and-sets)) |
| `Map[Text, Int]` | A value for each key, in the order of the keys |
| `Set[Int]` | Values, each once, in their order |
| `Option[Int]` | A value, or `none` ([What may be missing](#what-may-be-missing-and-what-may-fail)) |
| `Result[Int, Reason]` | `ok` of what was asked for, or `err` of why there is none ([What may fail](#what-may-be-missing-and-what-may-fail)) |
| `Json` | JSON of any form ([JSON](#json)) |
| `pure(Int) -> Bool` | A function that is given an `Int` and gives a `Bool`, the kind of a parameter of a pure and of what a pure gives, and of nothing that is kept ([Functions](#functions)) |
| `Replica[Int]` | A copy that may be old, as what is read of a `replica`. An effect's or a pure's parameter is declared so to take one |
| `Personal[Text]` | A person's value, as a `personal` field and what is made from it. A pure's parameter may be declared so; a field and an effect's parameter say whose it is, `personal name of id: Text` |

Every parameter declares its type: `effect buy(id: Id)`. A missing type does not compile. The call site does not repeat it: `buy(order)`.

An enum, a record, or a message name is a type too: `state: State`, `owner: Customer`, `credit: Credit`. The tags of an enum may hold values, `enum Shape { Circle(Float), Dot }` ([Tags that hold values](#tags-that-hold-values)), and a record or an enum may take kinds, `Page[Item]` of `record Page[T] { rows: List[T] }` ([Kinds that are taken](#kinds-that-are-taken)). The name of a view is the kind of its rows, for what a window works out with them ([The rows of a view](#the-rows-of-a-view)). None of these takes the name of a kind of the language, `Text`, `Date`, `Map`, or `u8`. `List[Item]` and `Option[Int]` say what a list or an Option holds, `Map[Text, Int]` the kind of the keys and that of the values, and `Result[Int, Text]` the kind of an `ok` and that of an `err`. A `shared` may say its type too, `shared items: List[Item] = []`, and then the compiler holds every write and every read of it to that. Without it the kind is what its start and the writes of its effects and tests show, `shared labels = []` and `labels <- labels + [label]`, `shared orders = []` and `orders[id] <- Order { ... }`; one that nothing writes and that does not say its kind does not compile. `List`, `Option`, `Result`, `Map`, `Set`, `Personal`, and `Replica` say what they hold: `List` alone does not compile, and `check --fix` writes the kind of the result of an effect or a pure that its body gives. The start of a `shared` is worked out when the program starts, before there is any state: it reads no other shared, and calls only pures that read nothing but their arguments, `shared limit: Int = doubled(50)`. A type that is none of these does not compile.

### Numbers

Each kind of number is its own ([design](design/numbers.md)): `Int` counts, `Decimal` holds a rate or a quantity exactly, `Float` holds a measure, or what a function gives of one, to the nearest number it has, and the fixed sizes hold what a device, a protocol, or a hash says in bits. An amount is a `Money`. Each gives the same result on every machine, and a `Decimal` is never rounded but where the program says how.

```sky
record Reading {
  id: Id
  level: Float
  rate: Decimal
  flags: u8
}

shared readings: List[Reading] = []
shared limit: Float = 0.5

pure alarm(flags: u8) -> Bool { flags & 0b0000_0100 != 0 }
pure vat(price: Money[eur], rate: Decimal) -> Money[eur] { price.times(rate, "half_even") }
pure distance(x: Float, y: Float) -> Float { (x * x + y * y).sqrt() }

effect read(level: Float, rate: Decimal, flags: u8) {
  allow anyone
  let id = Id.new()
  readings[id] <- Reading { id: id, level: level, rate: rate, flags: flags }
}

test "each number is of its kind" {
  read(1, 0.10, 0xff) as operator
  read(2.5, 0.2, 1) as operator
  expect readings.sum(|r| r.rate) == 0.3
  expect readings.mean(|r| r.level) is some(m) and m == 1.75
  expect alarm(4) and not alarm(3)
  expect vat(1050 eur, 0.22) == 231 eur
  expect distance(3, 4) == 5
  expect u8.wrap(300) == 44 and not u8.holds(300)
}
```

**A number written in the program.** `1_000_000`, `0xff`, and `0b1010` are whole numbers, and `_` may stand between two digits. `1.5` is a `Decimal`, and `1e9` and `1.5e3` are `Float`s. A number written takes the kind of its place: the kind a `shared`, a field, a parameter, or a result says, the kind of the other side of an operator, or of the other items of a list. So `shared limit: Float = 0.5` is a `Float`, `rate * 2` is a `Decimal` when `rate` is one, and `alarm(4)` gives a `u8`. A sign, `some`, a list, an `if`, and an operator between two numbers written pass the kind on. With no kind to take, as in a `let` or a `local`, a whole number is an `Int`; there, `u8.of(4)` says another. A number the kind does not hold does not compile, `256` in a `u8` or `1.5` in an `Int` ([number](errors.md#number)). Only a number written changes kind so: a value is of the kind it is.

**From one kind to another.** For each kind `K` of a number:

| Form | Gives |
| --- | --- |
| `K.of(x)` | `x` in the kind `K`; it stops the effect when `K` does not hold it, `u8.of(n)` of 300, `Int.of(rate)` of 2.5. `Float.of` gives the nearest `Float`, and `Decimal.of` a `Float` the number it is shown as |
| `K.holds(x)` | A `Bool`: whether `K.of(x)` gives a value |
| `K.parse(t)` | An `Option[K]` of the number the text `t` writes, digits with a minus before them and nothing else; `K.parse(t, 16)` of a whole one in another base, from 2 to 36, whose letters may be small or capital; a `Decimal` and a `Float` may have a point with digits on both sides, and a `Float` an exponent, `1.5e-3`. `none` for anything else, `_` and `0x` among it, and for a number `K` does not hold |
| `K.wrap(x)` | Of a whole `x`, the bits that fit: `u8.wrap(300)` is 44. `Int` and the fixed sizes have it |

**Operators.** Both sides are of one kind, and two kinds do not compile together.

| | `Int` and the fixed sizes | `Decimal` | `Float` |
| --- | --- | --- | --- |
| `+` `-` `*` | exact | exact | the nearest `Float` |
| `/` | toward zero | does not compile: `a.divide(b, 4, "half_even")` | the nearest `Float` |
| `%` | the remainder, with the sign of the left side | does not compile | the remainder, with the sign of the left side |
| `<` `>` `<=` `>=` `==` `!=` | yes | yes | yes |
| `-a` | not of a `u` kind | yes | yes |
| `&` `\|` `^` `~` `<<` `>>` | and, or, exclusive or, and not of the bits, and a shift | do not compile | do not compile |

The count of a shift is an `Int`, from 0 to one less than the bits of the kind. `<<` lets go of the bits past the end, and `>>` keeps the sign. The operators bind from the tightest: `-`, below zero, and `~`; `*`, `/`, and `%`; `+` and `-`; `<<` and `>>`; `&`; `^`; `|`; the comparisons, with `is` and `in` among them; `not`; `and`; `or`; and `..`, of a range. So `flags & 1 == 1` is `(flags & 1) == 1`, `1 + 1 << 2` is 8, and `not place is Start` is the opposite of the whole question, as `not a == b` is; `(not a) == b` compares what `not a` gives.

**What stops the effect**, with nothing written, as `failure unavailable`: a result its kind does not hold, a whole number out of its range, a `Decimal` of more than 38 digits, or a `Float` too large; a division or a remainder by zero, `divide` among them; the square root of a number below zero or the logarithm of zero, as any function whose result is not a finite number; the count of a shift, or of the digits after a point, out of its range; and `K.of` of a number `K` does not hold.

**The methods** of each kind are in [the library](#forms). The functions of a `Float`, `sin` or `pow`, are computed by code of Skelpy's own and not by the machine's library, so each gives the same bits on every system, in a window as on the server, and a replay gives what the first run gave.

A number is shown by its digits, `{rate}` as `0.22`; a `Float` as its shortest digits that read back to it, `1000` and `0.1`, with an exponent from `1e+21` up and from `1e-7` down. `fixed(2)` shows as many digits after the point as it says, `2.50`; `grouped` parts the digits in threes, with the signs the program gives it, `1234567.grouped(",")` as `1,234,567` and `9876.5.grouped(2, ".", ",")` as `9.876,50`; and `in_base(16)` writes a whole number in another base, from 2 to 36, `255.in_base(16)` as `ff`.

### Texts

A `Text` is characters of Unicode one after another: letters of every language, signs, spaces, and ends of lines. Its places are counted in characters, from 0.

It is written between `"`, on one line. `\n` is the end of a line, `\t` a tab, and `\r` the character that Windows writes before the end of a line; `\\`, `\"`, `\{`, and `\}` stand for themselves; and `\u{e9}` is the character of that number in Unicode, one to six digits of base 16, `é`. Any other letter after `\` is a mistake ([text](errors.md#text)).

`{...}` is a hole, in any text that is a value, and shows the value of an expression: `{n} left` in a template, `reject "only {left} left"` in an effect, or `let line = "{qty} x {name}"`. What is in a hole is written as it is anywhere, a text in it too: `"{names.join(", ")}."`. A hole shows a number, a text, a `Bool`, an amount, by its currency and its units, `EUR 1.20` and `-EUR 1.20`, a kind of time, `Bytes`, a tag, or an `Id`. The others are not shown whole: a value that may be missing is tested with `is some(name)` first, a record is shown by its fields, a list by one text of its items, `names.join(", ")`, a tuple by its places, a `Result` by what a `match` finds in it, and a secret never. A refusal does not show a personal value, since whoever called reads it. A brace that is not a hole is written `\{` or `\}`; one that is not closed, or that closes nothing, is a mistake. A text that is a name and not a value, as the name of a test, an input's hint, or a file to download, has no holes.

A text of several lines, or one with quotes and braces of its own, is written between `"""`. All of it is as it is written, a `"`, a `\`, and a brace too, and a hole has two braces, `{{name}}`:

```sky
pure level(name: Text, wide: Int) -> Text {
  """
  {
    "name": "{{name}}",
    "size": [{{wide}}, 5]
  }
  """
}

test "a level as an editor writes it" {
  expect level("Cave", 8).lines() == ["\{", "  \"name\": \"Cave\",", "  \"size\": [8, 5]", "\}"]
  expect """the "low" road""" == "the \"low\" road"
  expect """C:\maps\{old}""" == "C:\\maps\\\{old\}"
}
```

It is the lines between the one that ends with `"""` and the one that starts with it. What is before that last `"""` is taken away from each line, so the text stands as far in as the lines around it, and the end of its own last line is not of it. On one line it is what is between the two, `"""the "low" road"""`. Of more quotes together the last three close it, `"""say "hi""""`, and of more braces the last two open a hole, `{{{n}}}`; two braces that are of the text are shown by a hole, `{{"\{\{"}}`. A template has none: a view names it in its setup.

| Method | Gives |
| --- | --- |
| `length()` | How many characters it has, an `Int` |
| `take(n)`, `skip(n)`, `slice(from, to)` | Its first `n` characters; those after them; and those from a place up to another: `"harbour".slice(1, 4)` is `"arb"`. What is outside a text is not there: `"tea".take(9)` is `"tea"`, and a count below zero is none |
| `chars()`, `lines()` | A list of its characters, each a `Text`; and of its lines, without the `\n` or the `\r\n` that ends each |
| `codes()`, `Text.of_codes(list)` | The numbers of its characters in Unicode, a `List[Int]`; and the text of such a list, an `Option`, `none` when one of them is the number of no character |
| `contains(t)`, `starts_with(t)`, `ends_with(t)` | A `Bool` |
| `index_of(t)` | The place where `t` is first, an `Option[Int]` |
| `split(t)` | A list of what is between one `t` and the next: `"a,,b".split(",")` is `["a", "", "b"]`, and `split("")` is its characters |
| `split_once(t)` | What is before the first `t` and what is after it, an `Option[(Text, Text)]`: `"size=30".split_once("=")` is `some(("size", "30"))` |
| `replace(t, with)` | The text with `with` in place of each `t` |
| `repeat(n)` | The text `n` times over |
| `pad_start(to)`, `pad_end(to)` | The text with spaces before it, or after it, up to `to` characters; `pad_start(to, "0")` with another text |
| `trim()`, `lower()`, `upper()` | The text without the spaces at its ends, in small letters, in capital ones |
| `plain()` | Its letters without their accents, in small letters, `"Città".plain()` is `"citta"`, as the `sort` of a [flow](#views) reads them. A letter that is one of its own and not another with a mark on it stays, `ł`, `ß`, `ø`, `đ`, `ﬁ` |
| `bytes()` | Its [bytes](#bytes), in UTF-8 |

`xs.join(", ")` makes one text of a [list](#lists).

### Patterns

A pattern says what a text looks like, a regular expression: `r"\d{4}-\d\d"` is four digits, a dash, and two digits. What is between its quotes is as it is written, a `\` and a brace too; a quote is written `\"`. A pattern is read with the program, so a mistake in one is told with the others, at its place ([pattern](errors.md#pattern)). It is no value: a method of a text is given one, or a [match](#match) asks it.

```sky
enum Token { Number(Int), Word(Text), Sign(Text) }

pure token(text: Text) -> Token {
  match text {
    r"\d+" -> Number(Int.parse(text).default(0))
    r"\p{L}+" -> Word(text)
    _ -> Sign(text)
  }
}

pure settings(line: Text) -> Map[Text, Text] {
  Map.of(line.find_all(r"(\w+)=(\S+)"))
}

test "texts are read by their patterns" {
  expect "width x 2".split(r"\s+").map(token) == [Word("width"), Word("x"), Number(2)]
  expect settings("width=30 color=red") == ["width": "30", "color": "red"]
  expect "2 cups, 10 spoons".replace_by(r"\d+", |n| "{Int.parse(n).default(0) * 2}") == "4 cups, 20 spoons"
}
```

| Method | Gives |
| --- | --- |
| `matches(p)` | A `Bool`: whether the whole text is of the pattern |
| `contains(p)` | A `Bool`: whether any part of it is |
| `find(p)`, `find_all(p)` | The first match, an `Option`; and a list of every match, each looked for from where the one before ends |
| `index_of(p)`, `split(p)`, `split_once(p)`, `replace(p, with)` | What they give of a text, of what the pattern finds |
| `replace_by(p, f)` | The text with, in place of each match, what the function `f` gives of it |

**What is found** is the text of the match, when the pattern has no group; what its group takes, when it has one; and when it has more, a tuple of what each takes: `for (name, size) in line.find_all(r"(\w+)=(\d+)")`. A group that a match may go past, `r"(-)?\d+"`, or one of two sides, is an `Option`. So the kind of what is found is known before the program runs, and a tuple of three names given to a pattern of two groups does not compile.

**As a shape** in a [match](#match), or inside another shape, `some(r"\d+")`, a pattern is of the whole text, as with `matches`. A case names no part of it: `find` does.

| In a pattern | Is |
| --- | --- |
| `a`, `é`, `\.` | That character. One of <code>\ . + * ? ( ) [ ] { } ^ $ &#124;</code> has a `\` before it |
| `.` | Any character but the end of a line |
| `[abc]`, `[a-z_]`, `[^a-z]` | One of these; one of a range; any that is none of them |
| `\d`, `\w`, `\s` | A digit, from `0` to `9`; a letter or a digit of any language, or `_`; a space, or any other that `trim` takes away. `\D`, `\W`, and `\S` are any but these |
| `\p{L}` | A letter; `\p{Lu}` a capital one, `\p{Ll}` a small one, `\p{M}` a mark on one, `\p{N}` a number, `\p{Nd}` a digit of any language, `\p{P}` punctuation, `\p{S}` a sign. `\P{L}` is any but these |
| `\n`, `\t`, `\r`, `\u{e9}` | The character they are in a text |
| `a*`, `a+`, `a?`, `a{3}`, `a{2,}`, `a{2,5}` | Any number of them, one or more, one or none, three, two or more, two to five: as many as there are, or with a `?` after, `a*?`, as few as will do |
| <code>ab&#124;cd</code> | One or the other, the first when both are |
| `(ab)`, `(?:ab)` | A group, whose text is given; and one that only holds together what is in it |
| `^`, `$`, `\b`, `\B` | The start of the text, its end, the edge of a word, and where there is none |
| `(?i)`, `(?m)`, `(?s)` | First in the pattern, one or more, `(?im)`: letters in any case; `^` and `$` at each line; a `.` for the end of a line too |

**A text is cut into its parts** by one pattern that takes any of them, the longest first where two start alike: `"n>=10".find_all(r"\d+|\w+|>=|\S")` is `["n", ">=", "10"]`, and a `match` says what each is, as `token` does above.

**The time it takes** grows with the text alone, whatever the pattern and whatever the text, so nobody can write a text that holds a server. For that a pattern does not look ahead or behind, and does not ask again for what a group took, `\1`. It is of 2,000 parts at most, each counted for every time it is repeated, and a count written in it, `a{2,5}`, goes up to 1,000. No pattern can tell whether an address of mail is anyone's: `r"[^@\s]+@[^@\s]+"` says as much as is known before a letter is sent.

### Time and the calendar

Each kind of time is its own ([design](design/data.md)): a `Time` is an instant, the same everywhere; a `Duration` is what lies between two; a `Date` is a day of the calendar, the day a book is due or a comet comes back; a `TimeOfDay` is an hour of any day, when a library opens; a `Zone` says whose clocks; and a `Zoned` is an instant as the clocks of one zone show it. None is a number, and none becomes another without a word.

```sky
record Loan {
  id: Id
  made: Time
  due: Date
  returned: Option[Time]
}

shared loans: List[Loan] = []

pure hours(from: Time, to: Time) -> Int { (to - from) / 1.hour }
pure opens(day: Date) -> Zoned { day.at("09:30", "Europe/Rome") }
pure within(at: Time, start: TimeOfDay, end: TimeOfDay, place: Zone) -> Bool {
  let there = at.in_zone(place).time_of_day()
  start <= there and there < end
}
pure late(loan: Loan) -> Bool {
  loan.returned is some(at) and at.in_zone("Europe/Rome").date() > loan.due
}

effect lend(length: Duration) -> Id {
  allow anyone
  if length > 30.days {
    reject "thirty days at most"
  }
  let id = Id.new()
  let due = (now + length).in_zone("Europe/Rome").date()
  loans[id] <- Loan { id: id, made: now, due: due, returned: none }
  id
}

effect give_back(id: Id) {
  allow anyone
  loans[id].returned <- some(now)
}

test "a loan is given back a day late" {
  let id = lend(2.days) as anna
  at 72.hours {
    give_back(id) as anna
    expect loans[id] is some(loan) and late(loan)
    expect loans[id] is some(loan) and loan.returned is some(at) and hours(loan.made, at) == 72
  }
  lend(31.days) as anna
  expect reject "thirty days at most"
}

test "a day, an hour of it in a zone, and a length of time" {
  let day = Date.of(2026, 3, 28)
  expect "{day + 7}" == "2026-04-04" and Date.of(2026, 12, 25) - day == 272
  expect Date.of(2026, 1, 31).plus_months(1) == Date.of(2026, 2, 28)
  let opening = opens(day)
  expect "{opening}" == "2026-03-28T09:30:00+01:00 Europe/Rome"
  expect "{opening.time()}" == "2026-03-28T08:30:00.000Z"
  expect opening.plus_days(1).hour() == 9 and opening.plus_days(1) - opening == 23.hours
  expect (opening + 1.day).hour() == 10
  expect "{95.min}" == "1h 35min" and 95.min / 1.hour == 1 and 95.min % 1.hour == 35.min
  expect Duration.parse("1h 35min") is some(length) and length == 95.min
  expect (Time.epoch + 1500 * 1.ms - Time.epoch) / 1.ms == 1500
}

test "an hour of any day, and a zone" {
  let noon = Date.of(2026, 7, 1).at("12:00", "Europe/Rome").time()
  expect within(noon, "09:30", "18:00", "Europe/Rome") and not within(noon, "09:30", "18:00", "Asia/Tokyo")
  expect TimeOfDay.parse("9:30") == none and TimeOfDay.of_parts(9, 30) == "09:30"
  expect Zone.parse("europe/rome") == "Europe/Rome" and Zone.parse("Atlantis/Centre") == none
  expect Date.of_parts(2026, 2, 29) == none and Date.of_parts(2028, 2, 29) == Date.of(2028, 2, 29)
}
```

**A time of day and a zone written in the program** are texts, `"09:30"`, `"09:30:15"`, or `"09:30:15.250"`, with two digits for each part, and `"Europe/Rome"`: a text that is written where a `TimeOfDay` or a `Zone` is asked for is read by the compiler, as a number that is written takes the kind of its place, and one that is none does not compile ([calendar](errors.md#calendar)). A text that is worked out, or comes from outside, is a `Text` there too, and becomes one by `TimeOfDay.parse(t)` or `Zone.parse(t)`, an `Option`. So a value of these kinds is always one that is there, and what takes it does not fail.

**A length of time written in the program** is a whole number and a unit: `ms`, `s`, `min`, `hour` or `hours`, `day` or `days`, and `year` or `years`. A day of a `Duration` is 24 hours, and a year 365 days. A number that is not written takes its unit by a multiplication, `minutes * 1.min`.

**Operators.** A form that is not here does not compile ([time](errors.md#time)).

| Form | Gives |
| --- | --- |
| `time + d`, `d + time`, `time - d` | A `Time` |
| `time - time` | A `Duration`, below zero when the right one is later |
| `d + d`, `d - d`, `-d` | A `Duration` |
| `d * n`, `n * d`, `d / n`, with `n` an `Int` | A `Duration`; a division goes toward zero, to the millisecond |
| `d / d` | An `Int`, how many whole times: `(now - made) / 1.min` is the minutes |
| `d % d` | A `Duration`, what is left |
| `date + n`, `n + date`, `date - n`, with `n` an `Int` | A `Date`, so many days away |
| `date - date` | An `Int` of days |
| `opens - closes`, of two `TimeOfDay`s | A `Duration`, below zero when the right one is later |
| `zoned + d`, `d + zoned`, `zoned - d` | A `Zoned` of the same zone, so much time away |
| `zoned - zoned` | A `Duration` |
| `<` `>` `<=` `>=` `==` `!=` | A `Bool`, of two of one kind; two `Zone`s have no order, and are equal when they have one name: `Asia/Calcutta` is not `Asia/Kolkata`, though the clocks of both show the same |

**Steps of time.** `floor(step)` is the last step that is not after a `Time`, a `TimeOfDay`, or a `Duration`, and `ceil(step)`, of the first and the last, the first that is not before: `length.ceil(15.min)` is what a car park charges for, and `time.floor(5.min)` one bar of a chart. The steps of a `Time` start with 1970 in UTC, so those of an hour of a place are of its clocks, `time.in_zone(place).time_of_day().floor(15.min)`. A step is above zero.

**A `Time` and a number.** `Time.epoch` is the start of 1970 in UTC, so the milliseconds of a `Time`, as another system may count them, are `(t - Time.epoch) / 1.ms`, and `Time.epoch + n * 1.ms` is the `Time` of a number of them. Most systems count the seconds: `t.unix()` are those of a `Time`, the ones that are whole, and `Time.of_unix(n)` is the `Time` of a number of them.

**The calendar.** `Date.of(2026, 12, 25)` writes a day in numbers, and one that is no day does not compile ([calendar](errors.md#calendar)). `Date.of_parts(year, month, day)` makes one of numbers that are worked out, an `Option`, as `TimeOfDay.of_parts(hour, minute)` does, with a second or without. A `Date` moves by days, and `plus_months(n)` and `plus_years(n)` keep the day of the month, or take the last day of a month that is shorter; `n` may be below zero. `weekday()` is 1 for Monday to 7 for Sunday.

**Zones.** The day and the hour of an instant are those of a place, so `now.in_zone("Europe/Rome")` says which: its `date()`, its `time_of_day()`, `hour()`, `minute()`, and `second()` are what the clocks there show, and `offset()` is how far they are ahead of UTC. `day.at("09:30", "Europe/Rome")` is that hour of a day there: an hour the clocks skip is the one after the gap, 03:00 for 02:30, and one they show twice is the first. `day.start("Europe/Rome")` is the first instant of the day there. A `Zoned` moved by a `Duration` is so much time later, and one moved by `plus_days(1)` is at the same hour the day after, 23 or 25 hours later when the clocks change between the two. Two are ordered by their instant, and equal when they are the same instant in the same zone. A `TimeOfDay` by itself does not move, since how long is left of a day is of its day and its zone: `day.at(opens, place) + 90.min`. A zone is a name of the time-zone database, `Europe/Rome`, read without regard to case, or an offset, `+01:00`. The zones are in the binary, of the version 2026f of the database, with their offsets from 1970 to 2100, so a program gives the same hour on every machine, in a window as on the server, and on a replay.

**What a text shows, and what is read back.** A `Time` is shown in UTC to the millisecond, `2026-12-23T11:12:00.000Z`; a `Duration` by its units, the longest first, `1d 2h 30min`, `-5s`, `250ms`, and none of it `0s`; a `Date` as `2026-12-25`; a `TimeOfDay` as `09:30`, with its seconds, `09:30:15`, and its milliseconds, `09:30:15.250`, when it has some; a `Zone` by its name; and a `Zoned` with its offset and its zone, `2026-12-25T09:30:00+01:00 Europe/Rome`. `Time.parse(t)` reads an instant with its zone, `Z` or an offset, to the second or without, and `none` for one that says no zone; `Duration.parse(t)` the units a text shows, `90min` or `1h 30min`, the longest first and each once, with a space between two; `Date.parse(t)` ten characters, `2026-12-25`; `TimeOfDay.parse(t)` a time as a text shows it; `Zone.parse(t)` the name of a zone or an offset; and `Zoned.parse(t)` an instant with its offset and its zone, as a text shows it, or with its offset alone, which is then its zone. Each gives an `Option`.

**What stops the effect**, with nothing written, is what stops arithmetic: a day moved outside the years 1 to 9999, a time past 64 bits of milliseconds, and a division by a `Duration` of zero.

### Tuples, maps, and sets

A tuple holds two values or more, each of its own kind, for what a pure gives back together or a key made of two parts. A map has a value for each key, and a set holds each value once. Each is a value, as a number is: what changes one gives another.

```sky
record Sale {
  id: Id
  product: Text
  day: Date
  price: Money[eur]
}

shared sales: List[Sale] = []
shared prices: Map[Text, Money[eur]] = ["tea": 250 eur, "cocoa": 400 eur]
shared greeted: Set[Id] = Set.of([])

pure price_of(product: Text) -> Option[Money[eur]] { prices[product] }
pure clock_parts(length: Duration) -> (Int, Int) { (length / 1.hour, length % 1.hour / 1.min) }
pure taken(all: List[Sale]) -> Map[(Text, Date), Money[eur]] {
  all.fold([:], |sums, s|
    sums.with((s.product, s.day), s.price + (if sums[(s.product, s.day)] is some(before) { before } else { 0 eur }))
  )
}

effect set_price(product: Text, price: Money[eur]) {
  allow caller == operator
  prices <- prices.with(product, price)
}

effect sell(product: Text, day: Date) {
  allow anyone
  let some(price) = price_of(product) else { reject "{product} has no price" }
  let id = Id.new()
  sales[id] <- Sale { id: id, product: product, day: day, price: price }
}

effect greet() {
  allow anyone
  if greeted.has(caller) {
    reject "welcome back"
  }
  greeted <- greeted.with(caller)
}

test "a table of prices, and what each day took" {
  let day = Date.of(2026, 12, 25)
  set_price("water", 100 eur) as operator
  sell("water", day) as anna
  sell("water", day) as anna
  sell("milk", day) as anna
  expect reject "milk has no price"
  expect taken(sales)[("water", day)] is some(sum_of_day) and sum_of_day == 200 eur
  expect prices.keys() == ["cocoa", "tea", "water"] and prices.without("tea").length() == 2
  greet() as anna
  greet() as anna
  expect reject "welcome back"
}

test "what a tuple, a map, and a set give" {
  let (hours, minutes) = clock_parts(95.min)
  expect hours == 1 and minutes == 35 and clock_parts(95.min).1 == 35
  expect ["a": 1] + ["b": 2, "a": 3] == ["b": 2, "a": 3]
  expect Map.of([("a", 1), ("b", 2), ("a", 3)]).entries() == [("a", 3), ("b", 2)]
  expect Set.of([3, 1, 3]).list() == [1, 3]
  expect Set.of([1, 2]) | Set.of([3]) == Set.of([1, 2, 3])
  expect Set.of([1, 2]) & Set.of([2, 3]) == Set.of([2]) and Set.of([1, 2]) - Set.of([2]) == Set.of([1])
  expect Set.of([1]).within(Set.of([1, 2]))
}
```

**A tuple** is written `(1, "tea")`, of the kind `(Int, Text)`. `pair.0` is what it holds first, and `pair.1` what it holds second. `let (count, name) = pair` names each ([Shapes](#shapes)). What is kept for long is better a record, whose fields have names.

**A map** is written `["tea": 250, "cocoa": 400]`, and `[:]` is an empty one; a key written twice does not compile. `Map.of(pairs)` makes one of a list of tuples of two, and keeps the last of a key given twice. `prices["tea"]` is an `Option`, `none` for a key that is not there. `with(key, value)` gives the map with that key added or changed, and `without(key)` the map without it. `a + b` is both, with the right one's value where a key is in both.

**A set** is made by `Set.of(list)`, `Set.of([])` when it is empty. `a | b` is what is in either, `a & b` what is in both, and `a - b` what is in the left one alone; `a.within(b)` says whether all of `a` is in `b`.

**A key**, and what a set holds, is a number, a `Text`, a `Bool`, an `Id`, a `Time`, a `Duration`, a `Date`, a `TimeOfDay`, a `Zone`, an amount, `Bytes`, or a tuple or a tag of these ([map-key](errors.md#map-key)). They are kept in their order: a number, a time, and a day by its value, a `Text` by its characters, a zone by its name, a tag by its name and then by what it holds, a tuple by its first part and then the next. So two maps with the same entries are equal, whatever the order they were made in, and `keys()`, `values()`, `entries()`, and the `list()` of a set give that order.

**What each shows.** A tuple, a map, and a set are not shown whole in a text, as a list is not: a text shows what they hold, `{pair.0}`. What an effect gives back is printed by `skelpy call` as `(1, tea)`, `[cocoa: 400, tea: 250]`, and `{1, 2}`.

**A map of the state** is one value, and an effect writes an entry of it: `prices[product] <- price`, which is `prices <- prices.with(product, price)`, and `drop prices[product]`, which is `prices <- prices.without(product)`; of a set, `open <- open.with(product)` and `drop open[product]`. However it is written, the log keeps the entries that changed and a window that reads it is sent them, so a change of a table of 50,000 entries costs what one of 500 does; a window is sent all of it once, when it opens a screen that reads it, and shows it by `s-for="e in prices.entries()"`.

**A map is not a collection.** The calls that write a map run one after another, and it holds no record: rows that many people change are a `List` of records with an `Id`, each of them locked by itself, sorted and filtered by a flow, and shown a page at a time.

### Bytes

`Bytes` is what a device, a file, or a protocol gives that is not a text.

```sky
pure sealed(body: Bytes) -> Bytes { Bytes.of([0x02]) + body + Bytes.of([0x03]) }

test "bytes" {
  let frame = sealed("hi".bytes())
  expect frame.hex() == "02686903" and "{frame}" == "02686903" and frame.length() == 4
  expect frame[0] is some(first_byte) and first_byte == 2 and frame[9] is none
  expect frame.slice(1, 3).text() is some(said) and said == "hi"
  expect Bytes.of_base64("aGk=") is some(read) and read == "hi".bytes() and read.base64() == "aGk="
  expect Bytes.of_hex("0g") is none and Bytes.of([0xff]).text() is none
  expect "è".length() == 1 and "è".bytes().list() == [0xc3, 0xa8]
}
```

`Bytes.of(list)` takes a `List[u8]`, and `text.bytes()` gives the bytes of a text in UTF-8. `Bytes.of_hex(t)`, `Bytes.of_base64(t)`, and `Bytes.of_base64_url(t)` read a text and give an `Option`: base64 with its padding, and the base64 of tokens and addresses, with `-` and `_`, without. `b[i]` is the byte at a position, from 0, an `Option[u8]`; `b.slice(from, to)` the bytes from one position to before another, as many of them as there are; and `a + b` one after the other. `b.text()` is an `Option[Text]`, `none` when the bytes are not UTF-8. A text shows bytes in hex.

### What may be missing, and what may fail

`Option[T]` is `none`, or `some(value)`. `Result[T, E]` is `ok(value)`, or `err(why)`, where `why` is of the kind `E`: a tag of an enum of the program's, most often, so whoever reads it knows each way it fails ([design](design/results.md)).

```sky
enum Size { Small, Large }
enum Reason { Unknown, SoldOut }

record Slot {
  id: Id
  size: Size
  left: Int
}

shared slots: List[Slot] = []
shared taken = 0

pure seats_of(text: Text) -> Option[Int] {
  match Int.parse(text)? {
    0 -> none
    n if n < 0 -> none
    n -> n
  }
}

pure room(slot: Slot, seats: Int) -> Result[Int, Reason] {
  match slot {
    Slot { left: 0 } -> err(SoldOut)
    Slot { left } if left < seats -> err(SoldOut)
    _ -> ok(slot.left - seats)
  }
}

pure price(size: Size, seats: Int) -> Money[eur] {
  match (size, seats) {
    (Small, _) -> 900 eur
    (Large, 1 | 2) -> 1500 eur
    (Large, _) -> 1200 eur
  }
}

effect open(size: Size, left: Int) -> Id {
  allow anyone
  let id = Id.new()
  slots[id] <- Slot { id: id, size: size, left: left }
  id
}

effect take(slot: Id, seats: Int) -> Result[Money[eur], Reason] {
  allow anyone
  let found = slots[slot].or_err(Unknown)?
  let left = room(found, seats)?
  slots[slot].left <- left
  ok(price(found.size, seats))
}

effect take_two(slot: Id) {
  allow anyone
  let paid = take(slot, 2)
  match paid {
    ok(_) -> taken <- taken + 2
    err(SoldOut) -> reject "sold out"
    err(why) -> reject "not taken: {why}"
  }
}

test "a slot is taken while it has room" {
  session anna
  let slot = open(Large, 3) as operator
  take_two(slot) as operator
  expect taken == 2
  take_two(slot) as operator
  expect reject "sold out"
  let paid = take(slot, 1) as anna
  expect paid is ok(sum_paid) and sum_paid == 1500 eur
  expect seats_of("4") is some(n) and n == 4
  expect seats_of("x").default(1) == 1
}
```

**An `Option`.** A value written where an `Option` of it is asked for, a field, an argument, a result, a branch of an `if` or a `match`, an item of a list, is put there as `some(value)`, so `returned: now` and `returned: some(now)` say the same. A field of what may be missing may be missing too, `orders[id].total` an `Option[Int]`, and a field that is an `Option` already stays one. `is some` asks whether it is there, `is none` whether it is not, `is some(found)` names what it holds, and `is Paid` whether it is there and is that tag. Two are not compared, since `none == none` would hold for two values that are missing, unless one side says what is there, `order.table == some(3)`, or the line is an `expect`.

**A `Result`** is written `ok(value)` or `err(why)`, and never a value alone. `is ok` and `is err` ask which it is, and `is ok(paid)` and `is err(why)` name what it holds. It is a result, a parameter, a field, or an item of a list, as any kind is; it is no key of a map or of a set, no column of a database, and nothing to sort by, and a text does not show it until it is one or the other.

A page that calls an effect is told the `err` it gives, and says it in its own words: `refusal take` is an `Option[Reason]` there ([Views](#views)).

A condition is a `Bool`: `if`, `where`, `allow`, `not`, `and`, and `or` take neither, since `some(false)` is there and says no, and the mistake says the two tests, `admins[caller] is some`, and `admins[caller] is some(held) and held` ([option-not-tested](errors.md#option-not-tested)).

| Form | Gives |
| --- | --- |
| `x.default(v)` | What `x` holds, or `v` when it is `none` or an `err`; `v` is read only then |
| `x.or_err(why)` | Of an `Option`, a `Result`: `ok` of what it holds, or `err(why)`; `why` is read only then |
| `x?` | What `x` holds. When it is `none` or an `err`, the pure or the effect ends there, and gives it; a test stops there, and does not hold |
| `x?.name`, `x?[i]`, `x?.f()` | A field, a place, or a method of what `x` holds |

**`?`** stands on the line of what it follows, and ends the pure or the effect it is written in, from inside a `match`, an `if`, or a `for` too; in a function it ends the function, `rows.filter_map(|row| some(row.price? * 2))`, and not the pure around it: a `sum` of a price that may be missing is `sum(|row| row.price.default(0))`, and one that a missing price ends is of `rows.try_map(price_of)?`. That one gives an `Option` when `x` is one, and when `x` is a `Result`, a `Result` whose `err` is of the same kind ([question-mark](errors.md#question-mark)): `or_err` makes the one from the other. What it gives in the end it writes, `ok(price)`. There is nothing to end in a screen or an `allow`, which take `default` or a `match`. In a test, which reads what it says is there, `let shelf = shelves[id]?`, it stops the test ([Tests](#tests)). In an effect a `?` stands before the first change: what the effect wrote is kept when it ends so, where `reject` keeps nothing.

### A record from another

`Order { ..order, total: 3 }` is a record with the fields of `order`, but for those said after it. `order` stays as it is: a record is a value, and this one is another.

```sky
record Order {
  id: Id
  owner: Id
  total: Int
  note: Option[Text]
}

shared orders: List[Order] = []

pure noted(rows: List[Order], note: Text) -> List[Order] {
  rows.map(|order| Order { ..order, note: note })
}

effect raise(id: Id, by: Int) {
  allow orders[id].owner == some(caller)
  let some(held) = orders[id] else { reject "that order is gone" }
  orders[id] <- Order { ..held, total: held.total + by }
}
```

- What it is written from comes first and once, after two dots, and is any value of that record, `..blank(id)`, `..rows[0].order`, worked out once. An `Option` of one may hold none, so it is read first, `if orders[id] is some(held) { ... }`.
- At least one field is said, and at least one is not: with none said it is the record itself, and with all of them it takes nothing from the other.
- It is what the fields written one by one would be, `id: held.id, owner: held.owner`, and each rule of a field holds of one that is copied: a personal field goes to a record of the same person only, and the field that names a row's root or its organisation is filled as in any row.
- A record that takes a kind may be written from one of another, when every field of that kind is said: `Page { ..page, rows: page.rows.map(|n| "{n}") }` of a `Page[Int]` is a `Page[Text]`.
- In a pure it costs what is changed when nothing else holds the record, `order = Order { ..order, total: order.total + 1 }` in a loop.

### Shapes

A shape says what a value holds, and names it. It is written the same wherever a value is taken apart, one shape in another, `some((Order { total }, _))`:

| A shape | Takes |
| --- | --- |
| `Paid`, `orders.Paid`, `Status.Paid` | That tag, whatever it holds |
| `Circle(radius)`, `Rect(_, 1.0)` | That tag, by a shape of each value it holds ([Tags that hold values](#tags-that-hold-values)) |
| `none`, `some`, `ok`, `err` | What an `Option` or a `Result` is |
| `some(...)`, `ok(...)`, `err(...)` | That, by a shape of what it holds |
| `3`, `-3`, `1.5`, `"tea"`, `true`, `5 eur`, `10.min` | That value |
| `r"\d+"` | A text that is all of that [pattern](#patterns) |
| `(Large, 1)` | A tuple, by a shape of each value |
| `Slot { left: 0, size }` | A record, by the fields it names; `size` alone names the field as it is |
| `found` | Anything, and names it |
| `_` | Anything |
| <code>Open &#124; Late</code> | Either; it names nothing, since only one of them holds |

A name starts with a small letter and a tag with a capital one, so `Payed` for `Paid` is a tag that is not there, and never a name that takes everything. A shape that does not fit where it is does not compile, nor does one that says a name twice ([shape](errors.md#shape)).

```sky
enum State { Open, Paid, Sent(Text) }

record Order {
  id: Int
  total: Int
  state: State
}

pure note(order: Order) -> Text {
  if order is (Order { state: Sent(to), total }) and total > 100 { "to {to}" } else { "" }
}

pure waiting(orders: List[Order]) -> (Int, Int) {
  orders.fold((0, 0), |(count, sum), Order { total, state }|
    if state is Open | Paid { (count + 1, sum + total) } else { (count, sum) }
  )
}

test "what waits is counted" {
  let orders = [Order { id: 1, total: 3, state: Paid }, Order { id: 2, total: 200, state: Sent("Turin") }]
  let (count, sum) = waiting(orders)
  expect count == 1 and sum == 3
  expect orders.map(|order| note(order)) == ["", "to Turin"]
}
```

- **A case of a `match`** is any shape, and the cases together take every value ([Match](#match)).
- **`is`** asks whether a value has a shape, and what the shape names is read where the condition holds: in the rest of an `and`, and in the block it guards. It is one that may not hold, so `n == 3` asks for a value, and `let` gives a name. A `|` between two shapes stands on their line, and a record is between parentheses, since a brace after `is` opens a block. What it asks is worked out once.
- **`let`, `for`, the `s-for` of a view, and a function** give names to what is always there: a tuple or a record of names, one in another, `for (Order { id }, count) in counts`, `s-for="Order { id, total } in open key id"`. A shape that may not hold is asked for with `is` or `match`, or stands in a `let` with an `else` ([below](#a-shape-that-may-not-hold)). A name it gives hides none that is there, as a name given alone does not, but for one that a `let` takes again.

#### A shape that may not hold

`let some(order) = orders[id] else { ... }` names what a shape holds for the lines after it, and says what is done when it does not hold. The lines of the `else` leave those around them, on each way through them: they end with a `return`, in an effect with a `reject` too, and inside a loop of a pure with a `continue` or a `break`. So what the shape names is there in every line after it, and a line that needs three things says them one under the other, and not each inside the one before ([let-else](errors.md#let-else)):

```sky
enum State { Open, Paid(Int) }

record Order {
  id: Id
  owner: Id
  state: State
  total: Int
}

shared orders: List[Order] = []

effect pay(id: Id, chosen: Option[Text]) {
  allow anyone
  let some(order) = orders[id] else { reject "there is no order" }
  let some(how) = chosen else { reject "choose how to pay {order.total}" }
  if order.owner != caller { reject "it is another's" }
  orders[id].state <- Paid(order.total)
}

pure paid(states: List[State]) -> Int {
  var sum = 0
  for state in states {
    let Paid(amount) = state else { continue }
    sum = sum + amount
  }
  sum
}
```

The shape is one that may not hold, and any of those a case takes but a value or a tag alone, which name nothing: `some(Order { owner, total })`, `ok(price)`, `Paid(amount)`, `(3, left)`. It stands between the braces of an effect, a pure, a function, or a branch, and not in a test, which goes through all of its lines and says `expect orders[id] is some(order) and order.total == 3`.

### Match

`match value { ... }` holds a value against its cases, from the first, and gives, or does, what the first that takes it says. A case is a [shape](#shapes), `->`, and a value; in an effect or a test it is a statement, or more between braces. A line or a comma stands between two. `n if n < 0 -> ...` takes the value when the condition holds as well.

A `match` that does not take every value of the kind does not compile, and the mistake names one it leaves out, `(Large, _)`; nor does a case that no value reaches ([missing-case](errors.md#missing-case)). So a tag added to an enum is a mistake at each `match` that says nothing of it. A case with an `if` does not count, as it may not hold.

What is matched is worked out once. In a pure, a `match` is an expression, as an `if` is, and all its cases are of one kind; before the last line of a block it is a line, as an `if` is, whose cases hold lines, and one that has nothing to do is `Late -> {}`. What is said of an `if` holds of a `match`: what a case does or gives tells what was matched, so a `match` of a person's value may do what an `if` on it may. A forgotten value that has no empty value is taken by no case but a name or `_`: the expression is then as unknown as the value, and the statement refuses the call.

### Tags that hold values

A tag of an enum may hold values, one of each kind it says between parentheses ([design](design/generics.md)):

```sky
enum Shape {
  Circle(Float)
  Rect(Float, Float)
  Dot
}

record Plan {
  id: Id
  shape: Shape
}

shared plans: List[Plan] = []
shared drawn: Map[Shape, Int] = [:]

pure area(shape: Shape) -> Float {
  match shape {
    Circle(radius) -> 3.14 * radius * radius
    Rect(width, height) -> width * height
    Dot -> 0
  }
}

effect draw(shape: Shape) {
  allow anyone
  let id = Id.new()
  plans[id] <- Plan { id: id, shape: shape }
  drawn[shape] <- drawn[shape].default(0) + 1
}

test "a shape is drawn" {
  session anna
  draw(Rect(3, 4.5)) as anna
  draw(Rect(3, 4.5)) as anna
  draw(Dot) as anna
  expect plans.sum(|plan| area(plan.shape)) == 27
  expect drawn[Rect(3, 4.5)].default(0) == 2
  expect plans.count(|plan| plan.shape is Rect(width, _) and width > 2) == 2
}

enum Tree { Leaf, Node(Tree, Int, Tree) }

pure size(tree: Tree) -> Int {
  match tree { Leaf -> 0, Node(left, _, right) -> size(left) + 1 + size(right) }
}
```

- **It is made** by its name and a value for each place, `Rect(3, 4.5)`, and one that holds nothing is written alone, `Dot`. One with too few or too many does not compile ([tag-values](errors.md#tag-values)). What a value of many parts holds is better a record, whose fields have names, `Paid(Receipt)`.
- **What it holds is read** by a [shape](#shapes) for each place, `Rect(width, _)`, in a case of a `match` or after `is`. `Rect` alone asks which tag it is.
- **An enum may hold itself,** as `Tree` does, when one of its tags can be made without another of it ([endless](errors.md#endless)).
- **It is a value** as a record is: of the state, a field, a parameter, what an effect gives back, what a service answers. Two are equal when they are the same tag and hold the same, and it is a key of a map when all its enum holds are keys. What it holds of a person's stays that person's, and a case that names it reads what is theirs.
- **In [JSON](#json)** it is an object of its name: `{"Circle": 2}` with the one value it holds, `{"Rect": [3, 4.5]}` with a list of them when they are more, and `"Dot"` of one that holds nothing.
- **Where one value alone goes** an enum is of tags that hold nothing: a hole of a text, a screen's address, an input of a view, the `role` of a relation, the `sort` of a flow, and a column or a value of a database.

### Kinds that are taken

A record, an enum, and a pure may take kinds, each a name between brackets, and hold what it is of ([design](design/generics.md#kinds-that-are-taken)):

```sky
record Page[T] {
  id: Id
  rows: List[T]
  best: Option[T]
}

enum Tree[T] {
  Leaf
  Node(Tree[T], T, Tree[T])
}

record Item {
  id: Id
  price: Int
}

shared pages: List[Page[Item]] = []

pure best[T](rows: List[T], by: pure(T) -> Int) -> Option[T] {
  var found = none
  for row in rows {
    if found is some(held) {
      if by(row) > by(held) { found = some(row) }
    } else {
      found = some(row)
    }
  }
  found
}

pure size[T](tree: Tree[T]) -> Int {
  match tree { Leaf -> 0, Node(left, _, right) -> size(left) + 1 + size(right) }
}

effect keep(id: Id, rows: List[Item]) {
  allow anyone
  pages[id] <- Page { id: id, rows: rows, best: best(rows, |row| row.price) }
}

view PageView(Page[Item]) {
  allow anyone
  id
  best
}

test "one pure for every kind" {
  expect best(["a", "bcd", "ef"], |word| word.length()).default("") == "bcd"
  expect best([3, 9, 4], |n| 0 - n).default(0) == 3
  expect size(Node(Leaf, 1.5, Leaf)) == 1
}
```

- **A use says a kind for each,** `Page[Item]`, `Map[Text, Tree[Int]]`, wherever a kind is written: a `shared`, a field, a parameter, what a pure or an effect gives, the record of a view or of a message ([kind-unknown](errors.md#kind-unknown)). The name of a kind taken is no other kind's, of the language or of the program.
- **A value does not say them.** `Page { id: id, rows: rows, best: none }`, `Node(Leaf, 1, Leaf)`, and `best(rows, by)` are written as those of a kind of the program's are, and what they are given says the kinds, with what is asked for where they stand. `size(Leaf)` is a tree of no kind in particular, and is right.
- **In a pure that takes `T`** a value of `T` is any value: it is kept, given, put in what holds values, and compared with `==`. It has no field, no method, no order, and is not shown in a text or a key of a map: what only some kinds do is taken as a function, `by: pure(T) -> Int`, or asked of the kind, `T: Ordered` ([Interfaces](#interfaces), [any-kind](errors.md#any-kind)). `T` never stands for a function or for a secret.
- **A person's value stays theirs.** What a pure of any kind makes from one is that person's, as through any pure, and `Page[Person]` carries a person's data where `Page[Int]` carries none, so every rule asks of it what it asks of the kinds it holds.
- **It is kept and sent as what it is,** a record or a tag: a value holds no trace of the kinds, in the log, in JSON, or in a window. A record that takes kinds has one version and one `migrate` for all of them, whose fields say them by the names the record gives, `migrate Page 1 -> 2 (rows: List[T]) { ... }`.
- **An effect takes none,** nor does a view, a message, a flow, or a screen: what they are given comes from outside, and is read by the kind it says.

### Interfaces

An `interface` says what a kind can do, as the pures its values are given to, and `implement` how one kind does it. A declaration that takes a kind asks for it, `T: Shape`, and what it is used with has it ([design](design/generics.md#interfaces)):

```sky
interface Shape {
  pure area(self) -> Float
  pure scaled(self, by: Float) -> Self
}

record Circle { radius: Float }

record Group[T] { items: List[T] }

implement Shape for Circle {
  pure area(self) -> Float { self.radius * self.radius * 3.14159 }
  pure scaled(self, by: Float) -> Self { Circle { radius: self.radius * by } }
}

implement Shape for Group[T: Shape] {
  pure area(self) -> Float { total(self.items) }
  pure scaled(self, by: Float) -> Self { Group { items: self.items.map(|item| item.scaled(by)) } }
}

pure total[T: Shape](shapes: List[T]) -> Float {
  shapes.sum(|shape| shape.area())
}

pure largest[T: Ordered](all: List[T]) -> Option[T] {
  var found: Option[T] = none
  for one in all {
    if found is some(held) {
      if one > held { found = some(one) }
    } else {
      found = some(one)
    }
  }
  found
}

test "what each kind does" {
  let small = Circle { radius: 1 }
  expect small.scaled(2).area() == 12.56636
  expect total([small, small]) == 6.28318
  expect Group { items: [small] }.area() == Shape.area(small)
  expect largest(["pear", "apple"]).default("") == "pear"
}
```

- **An interface asks for pures,** each with `self`, the value it is asked of, as its first parameter, and no body. `Self` is the kind that has the interface. It is exported and imported as a record is ([interface](errors.md#interface)).
- **An implementation gives each of them once,** as the interface asks for it, with `Self` or the kind itself where the interface says `Self`. It is for a record, an enum, a number, a `Text`, a `Bool`, an `Id`, a kind of time, `Bytes`, an amount of one currency, `Money[eur]`, a `List`, a `Map`, or a `Set`. What takes kinds has it whatever they are, `implement Shape for Group[T]`, or when they have what is asked of them, `Group[T: Shape]`; what a `Set` holds and the keys of a `Map` are asked to be keys, `Set[T: Key]` and `Map[K: Key, V]`. A kind has an interface in one way in the whole program, whichever module says it, and importing that module is a use of it. A package says it of an interface or of a kind of its own.
- **It is asked for** by a pure, a record, or an enum that takes a kind, `T: Shape`, and `T: Shape + Named` asks for two. A use whose kind has it not does not compile, and says what to write ([lacks-interface](errors.md#lacks-interface)).
- **A pure of it is called** on a value, `circle.area()`, in a file that has the interface, its own or one that it imports, by its name or with its module; so what another file declares never changes what a line calls. Or it is called by the interface, `Shape.area(circle)`, which tells apart two that ask for one name. `Shape.area` alone is a function, where one is wanted. No kind has a pure of an interface that is named as a method of its own is.
- **The language has four,** which its own kinds have, and no kind of the program:

| Asked for | What a value of `T` does | Who has it |
| --- | --- | --- |
| `T: Ordered` | `<`, `>`, `<=`, `>=`, `min`, `max`, `sort` | Numbers, amounts, kinds of time, `Text`, `Bool`, and tuples of these |
| `T: Key` | Is a key of a `Map`, and what a `Set` holds | What is a key ([Tuples, maps, and sets](#tuples-maps-and-sets)) |
| `T: Shown` | Is shown in a text, `"{value}"` | Numbers, `Text`, `Bool`, `Id`, kinds of time, amounts, `Bytes`, and tags that hold nothing |
| `T: Number` | `+`, `-`, `*`, `sum`, and all that the other three say; a whole number from 0 to 127 is written where a `T` goes | `Int`, `Decimal`, `Float`, and the fixed sizes |

- **An interface is no kind of its own:** a list holds values of one kind, `List[T]` and not `List[Shape]`, and values of several are the tags of an enum, `enum Figure { Round(Circle), Square(Float) }`, which may have the interface itself.
- **What it costs** is what a call of a pure costs. Which pure a call is of is known when the program compiles: a pure that asks for something is one pure for each kind it is used with, so what is said of a person's data and of what an effect reads is said of that kind, and not of every kind that has the interface. What is wrong for one kind alone, as a note of one person put in the record of another, is said where that kind is given, `in card of Note, line 4: ...`. A program has 10,000 of these pures at most, each for kinds made of 256 at most.

### Lists

What is asked of a list is a method, and what it asks of each item a function, written there, `|word| word.length()`, or a pure by its name ([design](design/library.md)):

```sky
record Planet {
  name: Text
  moons: Int
  day: Duration
}

pure names(all: List[Planet]) -> List[Text] {
  all.filter(|planet| planet.moons > 0).map(|planet| planet.name)
}

pure slowest(all: List[Planet]) -> Option[Planet] { all.max_by(|planet| planet.day) }

pure longest(words: List[Text]) -> Int {
  words.fold(0, |most, word| max(most, word.length()))
}

pure most_used(words: List[Text], many: Int) -> List[(Text, Int)] {
  words.group_by(|word| word).map_values(|all| all.length())
    .entries().sort_by(|(word, times)| (-times, word)).take(many)
}

pure is_rising(levels: List[Int]) -> Bool { levels.zip(levels.skip(1)).all(|(level, next)| level < next) }

test "three planets" {
  let all = [
    Planet { name: "Venus", moons: 0, day: 5832.hours },
    Planet { name: "Earth", moons: 1, day: 24.hours },
    Planet { name: "Mars", moons: 2, day: 1477.min }
  ]
  expect names(all) == ["Earth", "Mars"]
  expect all.sum(|planet| planet.moons) == 3 and all.count(|planet| planet.moons == 0) == 1
  expect slowest(all) is some(planet) and planet.name == "Venus"
  expect longest(names(all)) == 5
}

test "words and levels" {
  expect most_used(["to", "be", "or", "not", "to", "be", "that"], 2) == [("be", 2), ("to", 2)]
  expect is_rising([3, 5, 8]) and not is_rising([3, 5, 5])
}
```

A list of others, in their order:

| Of a `List[T]` | Gives |
| --- | --- |
| `filter(f)` | The items for which `f` is true, a `List[T]` |
| `map(f)` | What `f` gives for each, a `List` of it |
| `filter_map(f)` | What the `Option`s hold that `f` gives, without those that are `none` |
| `flat_map(f)` | The items of the lists that `f` gives, one list after another; `rows.flat_map(\|row\| row)` makes one list of a list of lists |
| `try_map(f)` | What `f` gives for each, a `Result`: `ok` of the list of what they hold, or the first `err` |
| `take(n)`, `skip(n)` | The first `n`, and all after them |
| `take_while(f)`, `skip_while(f)` | Those before the first for which `f` is false, and that one with all after it |
| `slice(from, to)` | Those from the place `from` up to the place `to`, without it; the first is at 0 |
| `chunks(n)`, `windows(n)` | A `List[List[T]]`: parts of `n` one after another, the last with what is left; and each `n` that stand together, from every place that has as many |
| `enumerate()` | Each with its place before it, `(0, x)`, a `List[(Int, T)]` |
| `zip(other)` | Each with the item of the other list at the same place, a `List[(T, U)]` as long as the shorter |
| `with(i, x)` | The list with `x` in place of the item at `i`; a place it does not have stops the effect |

One put in order, or apart:

| Of a `List[T]` | Gives |
| --- | --- |
| `reverse()` | The items from the last |
| `sort()`, `sort_by(f)` | The items from the least, or from the one for which `f` gives the least; those that tie stay in their order |
| `unique()`, `unique_by(f)` | The first of each that are equal, or for which `f` gives the same |
| `group_by(f)` | A `Map` from each value that `f` gives to the list of the items it is given for |
| `partition(f)` | `(List[T], List[T])`: those for which `f` is true, and the others |

One value:

| Of a `List[T]` | Gives |
| --- | --- |
| `length()`, `first()`, `last()` | How many there are; an `Option[T]` |
| `find(f)`, `find_index(f)` | The first for which `f` is true, an `Option[T]`; its place, an `Option[Int]` |
| `has(x)`, `index_of(x)` | Whether an item is equal to `x`; the place of the first that is, an `Option[Int]` |
| `any(f)`, `all(f)` | Whether `f` is true of one, and of each: of an empty list `false`, and `true` |
| `count(f)` | For how many `f` is true, an `Int`; how many there are is `length()` |
| `sum()`, `sum(f)` | The items added, or what `f` gives for each: numbers of any one kind, `Duration`s, or amounts of one currency, in the order of the list; of none, the zero of that kind |
| `mean()`, `mean(f)` | Their mean, an `Option`, `none` of an empty list: of whole numbers, amounts, or `Duration`s to the nearest unit, a half going up, and of `Float`s |
| `fold(start, f)` | What `f` makes, `\|sum, x\| ...`, of what it made last, `start` at first, and of each item in turn |
| `min()`, `max()`, `min_by(f)`, `max_by(f)` | The least and the greatest item, or the one for which `f` gives the least and the most, an `Option[T]`: of those that tie the first for the least, and the last for the most |
| `join(between)` | The items as a text shows them, with a text between each two, a `Text` |

- **What is put in order** is a number of any kind, an amount, a `Time`, a `Duration`, a `Date`, a `TimeOfDay`, a `Zoned`, a `Text`, by its characters, a `Bool`, `false` first, or a tuple of these, by what it holds first and then by what is next: `cards.sort_by(|card| (card.suit, card.rank))`. From the greatest is `sort_by(|card| -card.rank)`, or `sort().reverse()`.
- **By two things, one of them from the greatest,** a `sort_by` gives a tuple with the minus of the number, `scores.sort_by(|one| (-one.points, one.name))`; a day has no minus, and `-(one.day - Date.of(2000, 1, 1))` is one, as `-(one.at - Time.epoch)` is of a `Time`. For a text, sort twice, by what counts least first, since those that tie stay in their order: `books.sort_by(|book| book.year).sort_by(|book| book.author)`.
- **What tells one item from another is a key,** of `unique`, `unique_by`, and `group_by`: a value that a map takes as one ([Tuples, maps, and sets](#tuples-maps-and-sets)), a `Text`, a number, a tag, an `Id`, a day, or a tuple of these. A list of records is `unique_by(|line| line.id)`.
- **What a list does not have is not there.** `take(9)` of three items is the three, `slice(2, 9)` those from the third, `take(-1)` none; parts of less than one item, `chunks(0)`, stop the effect. A place that may not be there is read by `xs[i]`, an `Option`.
- **An item goes in or out at a place** by the parts around it: `xs.slice(0, i) + [x] + xs.skip(i)`, and `xs.slice(0, i) + xs.skip(i + 1)`.
- **A list made from another shares what it did not change.** `with`, `take`, `skip`, `slice`, and `+` cost the way to what they change and not the list: a `+` puts an item at either end, puts the parts of a list together again, `tides.slice(0, at) + tides.skip(at + 1)`, and puts an item between them, `tides.slice(0, at) + [said] + tides.skip(at)`, without a copy of either part. A write of such a list over the one it was made from, `tides <- tides + [said]`, costs what it changed, in the time of the call and in the log, with ten items or with a hundred thousand ([what a write costs](design/writes.md)). Of two long lists made apart, `+` copies the shorter. `map`, `filter`, and `sort` make a list again, item by item.
- **What `forget` cleared** comes last in a sort and before no other in a `min_by`, is in no group, and is equal to nothing.
- **A chain goes over its list once.** Each item goes through every function of the chain before the next one does, and no list is made between two of them; `take`, `take_while`, `find`, `any`, `all`, `try_map`, and `first()` after another end the walk at the item that answers, so `(0..n).map(f).take(3)` calls `f` three times. A function changes nothing, so the order is seen only in how many [steps](#steps) a chain takes, and in a mistake of arithmetic that an item not reached does not make.
- **A `for` over a chain** takes its items one at a time as well: `for planet in all.filter(|planet| planet.moons > 0) { ... }`.
- **The rows a field says are found, and the others not gone over.** `loans.filter(|one| one.reader == reader)`, and a `count`, an `any`, or a `find` of a list by such a condition, read the rows whose field holds that value through an index the list keeps, with a thousand rows or a hundred thousand ([one walk](design/library.md#one-walk)). The condition says `field == value`, alone or joined to others by `and`, and the value is a constant, a name, or a field of a name. The index is made the second time a list is asked by the field and follows each write, so it serves a collection of the state; a list made on the way, and one of fewer than 32 rows, is gone over. Nothing is written for it, and a chain gives what it gives without it.
- **`?` and `return` in a function end that function,** and not the pure around it ([what may fail](#what-may-be-missing-and-what-may-fail)).
- **A map is walked by its `entries()`,** `stock.entries().sum(|(product, left)| left)`, whose names between parentheses are what each tuple holds ([Shapes](#shapes)), and a set by its `list()`.
- **A mean of `Decimal`s does not compile,** since a division says its digits: `rows.sum(|row| row.rate).divide(Decimal.of(rows.length()), 4, "half_even")`.
- **Of a flow, on a screen,** `count()`, `count(f)`, `sum`, and `mean` are worked out on the server over all the rows the window may see, beyond the `limit` of the flow, and the window receives the number alone ([Views](#views)).
- **Over a shared collection, in an effect,** they read all of it, so the effect `locks` it: `queue.filter(|ticket| ticket.state == Waiting).min_by(|ticket| ticket.turn)` is the first that waits.

### Pures that compute

The braces of a pure hold lines, and the last is the value it gives ([design](design/computing.md)):

```sky
record Item {
  id: Id
  price: Int
  count: Int
}

pure total(items: List[Item], most: Int) -> Int {
  var sum = 0
  for item in items {
    let part = item.price * item.count
    if part == 0 { continue }
    sum = sum + part
    if sum > most { return most }
  }
  sum
}

pure halvings(n: Int) -> Int {
  var left = n
  var turns = 0
  while left > 1 {
    left = left / 2
    turns = turns + 1
  }
  turns
}

pure gcd(a: Int, b: Int) -> Int { if b == 0 { a } else { gcd(b, a % b) } }

pure dear(items: List[Item], least: Int) -> List[Item] { items.filter(|item| item.price >= least) }
```

| A line | Does |
| --- | --- |
| `let part = x` | Names a value, as in an effect |
| `let some(part) = x else { return 0 }` | Names what may not be there, for the lines after it, which its `else` leaves ([a shape that may not hold](#a-shape-that-may-not-hold)) |
| `var sum = 0`, `var sum: Int = 0` | Names a value that the lines after it change |
| `sum = sum + part` | Changes a `var`, whole |
| `if a { ... } else { ... }`, `match x { ... }` | The lines of the branch or of the case that holds |
| `for item in items { ... }` | Its lines for each item of a list, `for (key, value) in map.entries()`, `for Order { id, total } in orders`, `for n in 0..10` |
| `while a { ... }` | Its lines as long as `a` holds; `while left.first() is some(next) { ... }` names what it holds |
| `break`, `continue` | Ends the loop, or the turn of it |
| `return x` | Ends the pure with `x` |
| a value | What the block gives, on its last line |

A branch of an `if`, a case, and a function hold lines too, wherever they give a value, in an effect, a flow, or a screen as in a pure: `let fee = if member { 0 } else { let base = total / 10  base + 50 }`. `return`, `break`, and `continue` leave from inside a value as well, `let price = if held is some(found) { found.price } else { return 0 }`.

A `var` belongs to its lines. It is changed by the lines of the same block and by those of the branches and the loops in it, and not inside a value, which would change something out of sight as it is worked out: not in what a function gives, or in an `if` that is a part of an expression. A record and a map are values, so a part of one is changed by giving the name another, `counts = counts.with(word, n + 1)`, `order = Order { ..order, total: 3 }`; when nothing else holds the value it is changed where it is, so a list, a map, or a text built in a loop costs what is added and not the square of it. What a `var` starts as says its kind, with what is put in it later, `var found = none` and then `found = item`; `var names: List[Text] = []` says it.

A line that does nothing does not compile, nor does a `let` that ends the lines of a loop, which nothing reads, nor a line that nothing reaches, nor a `while true` with no way out ([pure-lines](errors.md#pure-lines)).

**Constants.** A pure that takes nothing, and reads nothing of the state, gives one value. It is worked out once, as the program is compiled, and each call of it is that value: `pure ways() -> Map[Int, Int] { ... }` is a table that a loop reads at no [step](#steps), however long it took to make, and a constant is made of others wherever they are declared, `pure throws() -> Int { faces() * faces() }`. One that gives a function is run where it is called.

- **One that reads the state** is worked out where it is called, as a pure that takes something is: `pure rolled_twice() -> Int { rolled * 2 }` follows `rolled`. So is one that makes a record the program migrates ([A record that changes](#a-record-that-changes)), which a step makes at its own version, and one that takes more than the 10,000,000 steps of a reading.
- **One that stops as it is worked out,** at a division by zero or at a call of itself that nothing ends, would stop wherever it is called, and does not compile: the mistake says where it stopped ([pure-lines](errors.md#pure-lines)).

`_` stands where a name goes and none is wanted, as many times as that is: `for _ in 0..3`, `|_, count| count`, `for (_, price) in prices.entries()`. It names nothing, so nothing reads it.

**Ranges.** `a..b` is the `List[Int]` from `a` up to `b`, and without `b`: `0..3` is `[0, 1, 2]`, and `5..1` is empty. It binds after every operator, so `0..n + 1` holds `n`, and a method of one is written `(0..n).filter(even)`. A `for` over it makes no list.

**A pure may call itself**, directly or through others, with at most 100,000 calls inside one another, whose names and unfinished values are at most 1,048,576 between them. A value holds others at most 448 deep, each list, map, tuple, record, and tag that holds something being one: a value made deeper stops the call, as a chain of records does, each of which holds the next.

### Functions

`|item| item.price >= least` is a function: what it is given, between bars, and what it gives. It is written where one is asked for, or named, and called as a pure is:

```sky
enum Rule {
  Cheap
  Dear
}

pure keep(rule: Rule, limit: Int) -> pure(Int) -> Bool {
  match rule {
    Cheap -> |price| price < limit
    Dear -> |price| price >= limit
  }
}

pure kept(prices: List[Int], wanted: pure(Int) -> Bool) -> Int {
  var sum = 0
  for price in prices {
    if wanted(price) { sum = sum + price }
  }
  sum
}

pure cheap(prices: List[Int]) -> Int { kept(prices, keep(Cheap, 100)) }
pure even(n: Int) -> Bool { n % 2 == 0 }
pure evens(prices: List[Int]) -> List[Int] { prices.filter(even) }
```

- **Its kind** is `pure(Int) -> Bool`, the kind of a parameter of a pure and of what a pure gives. The place it stands in says what it is given; where none does, as in a `let`, it says it: `let near = |n: Int| n < 10`. Its braces hold lines, `|n| { let half = n / 2  half * half }`, and a `?` or a `return` in it ends the function.
- **The name of a pure** is a function where one is asked for, `prices.filter(even)`.
- **It holds what the lines around it named** as it was when the function was made, and reads a shared value when it is called, as a pure does. In an effect it reads `caller`, `operator`, and `clock` too, as the lines around it do; it reads no secret, publishes nothing with `declassify`, and makes no `Id.new()`.
- **It is not kept, sent, or shown.** It is named by a `let` or a `var`, called, given to a pure or to a method, and given back by a pure; a view names one with `derived`. It is in no state, no record, no list, no message, and no text, and is not compared ([function-value](errors.md#function-value)). An effect may name one and give it to a pure, and takes none.
- **It holds to the rules of the pure or the effect it is written in.** What a person's value goes through a function into is that person's, as through a pure, and a function that a condition on a person's value chooses says as much as the condition does.

What is asked of a list, `filter`, `map`, `sum`, and the others, takes one ([Lists](#lists)).

### JSON

JSON is the text in which programs of most languages give each other values ([design](design/library.md#json)). `Json.read[Cave](text)` reads one as a kind, and `Json.write(cave)` writes a value as one:

```sky
enum Tile { Wall, Door(Text), Water(Int, Float) }

record Cave {
  name: Text
  size: (Int, Int)
  tiles: List[Tile]
  best: Option[Duration]
}

pure title(text: Text) -> Text {
  match Json.read[Cave](text) {
    ok(cave) -> "{cave.name}, of {cave.tiles.length()} tiles"
    err(why) -> why
  }
}

pure names(json: Json) -> List[Text] {
  match json {
    Json.Object(fields) -> fields.entries().flat_map(|field| [field.0] + names(field.1))
    Json.List(items) -> items.flat_map(|item| names(item))
    _ -> []
  }
}

test "a cave is JSON" {
  let cave = Cave { name: "Deep", size: (8, 5), tiles: [Wall, Water(2, 0.5)], best: some(90.s) }
  let text = Json.write(cave)
  expect text == """{"best":"PT1M30S","name":"Deep","size":[8,5],"tiles":["Wall",{"Water":[2,0.5]}]}"""
  expect Json.read[Cave](text) == ok(cave)
  expect title(text) == "Deep, of 2 tiles"
  expect title("""{"name": "Deep", "size": [8, 5], "tiles": ["Lava"]}""") == "item 1 of tiles of the JSON is \"Lava\", which is not a tag of Tile"
  expect Json.read[Json](text) is ok(json) and names(json) == ["best", "name", "size", "tiles", "Water"]
}
```

- **What is read is checked,** so what a text says enters the program only as a value of a kind it declares. `Json.read` gives a `Result`: `ok` of the value, or `err` of a text that says what is wrong, and where. The kind stands between brackets, and is any that a value has, `Json.read[List[Cave]](text)`, but a function, a secret, and one that a pure takes, `T` ([json](errors.md#json)). What is wrong is a text for whoever wrote the JSON: a page that says it in its own words says one thing of every `err`.
- **A record takes the names it has.** The fields come in any order, a name that is no field is passed by, a field of an `Option` may be missing or null, and of a name given twice the last counts, each of them being of its kind.
- **A part whose kind another part says** is a `Json` until it is known, and is read from there: `record Sent { kind: Text, data: Json }`, and then, for a `kind` of `"move"`, `Json.read[Move](sent.data)`.
- **How deep it goes.** A list or an object of a `Json` is two of the 448 values that [may be inside one another](#pures-that-compute), its tag and what it holds, so one is read up to 223 deep. A letter past `\uffff` is a pair of numbers in JSON, `"\ud83d\ude00"`, and half a pair, which who cuts a text in the middle of a letter leaves, is read as `\u{fffd}`, the character that stands for one that is not there.
- **What is written is read back** as the same value, but what JSON has one form for: a `some(some(x))`, written as `x` is, and a `some(none)`, or a `some(Json.Null)` of an `Option[Json]`, written null, which is read as `none`.
- **JSON of any form** is `Json`, an enum of the language: `enum Json { Null, Bool(Bool), Number(Decimal), Text(Text), List(List[Json]), Object(Map[Text, Json]) }`. Its tags are written with its name, `Json.Text("a")`, and no other kind takes it. A number is a `Decimal`, so one of more than 38 digits, or past what a `Decimal` holds, `1e400`, is an `err`. It is a value as another is: matched, kept in the state, and a part of a record, for the part of a text whose form is not known. A name that no field can have, `"first-name"`, is a key of a `Map[Text, Json]`.
- **Whose it is.** The JSON of a person's value is that person's, and so is what is read of a text of theirs, and the mistake, which says a part of it. What was forgotten is written as null.

Each kind has one form in JSON, wherever a value goes as JSON: here, to a [service or a model](#models-and-services), to a widget, and in what `skelpy person` prints.

| Kind | As it is written | Read too |
| --- | --- | --- |
| `Text`, `Bool` | `"a"`, `true` | |
| `Int`, a fixed size | `7`, and past 9007199254740991 its digits in a text, `"9007199254740993"`, which who reads numbers as doubles would change | The other of the two; `7.0`, `7e2` |
| `Decimal` | Its digits in a text, `"0.22"`, for the same reason | A number, by the digits it is written in and not through a double |
| `Float` | `0.5`, `1e+21`, in the fewest digits that read back to it | The nearest to any number, and to the digits in a text |
| `Money[eur]` | `{"amount": "-12.50", "currency": "EUR"}` | |
| `Id` | Its 32 hex digits | A uuid |
| `Time` | `"2026-12-25T09:30:00.000Z"` | One with an offset, `"2026-12-25T09:30:00+01:00"`; one with neither is no instant |
| `Duration` | `"PT1H30M"`, as ISO 8601 writes it | `"1h 30min"` |
| `Date`, `TimeOfDay`, `Zone`, `Zoned` | As a text shows it, `"2026-12-25"`, `"09:30"`, `"Europe/Rome"` | |
| `Bytes` | base64, with its padding | |
| `List`, `Set`, a tuple | `[1, 2]` | |
| `Map` | `{"tea": 250}`; a key that is no text by its own JSON, `"2"`, `"[\"a\",1]"` | |
| A record | `{"name": "Deep"}`, its fields by their names, in the order of the alphabet | |
| An enum | `"Wall"`; `{"Door": "red"}` with the one value it holds; `{"Water": [2, 0.5]}` with more | |
| `Option` | null, or what it holds | A field that is missing |
| `Result` | `{"ok": 3}` or `{"err": "SoldOut"}` | |

A `Time` that another system counts in seconds or in milliseconds since 1970 is a number, and is read as an `Int`: `Time.of_unix(seconds)` is the `Time`. A column of JSON in a database is a text, `Json.read[Cave](row.cave)` of a `select cave::text`.

### Hashes and signatures

A hash is a short value that stands for a long one: the same bytes always have the same, and no one can make others that have it. A signature says who wrote a message, and that not a bit of it changed since ([design](design/library.md#hashes-and-signatures)).

```sky
secret hook = env("HOOK")

shared tides: List[Text] = []

pure read(hex: Text) -> Bytes { Bytes.of_hex(hex).default(Bytes.of([])) }

// The public key of the station that measures the sea.
pure station() -> Bytes { read("62dead747fac9560656ba09958eaa4c30faf3c67f02c2046ec7a090a81807d77") }

effect measured(said: Text, seal: Text) locks tides {
  allow station().verify(said.bytes(), read(seal), "ed25519")
  tides <- tides + [said]
}

effect told(hook: secret, said: Text, code: Text) locks tides {
  allow hook.verify(said.bytes(), read(code), "hmac_sha256")
  tides <- tides + [said]
}

test "a message is taken when it is signed" {
  hook = "low tide"
  let said = "the tide turns at 6:42"
  let seal = "17ab367b3dbd0158c66c8069d6ecebe65235c47b882e86df11cda6e63350c376a120964c8f047ac0c1a96d8572801a3b650cb5bacb90a0838218e52072a7ef0f"
  measured(said, seal)
  measured("the tide turns at 7:42", seal)
  expect failure forbidden
  told(said, "669bb5b54598a0ab7bb0acc56d9377df8aba96e63e72c24c037c8a57c658b13b")
  expect tides == [said, said]
  expect said.bytes().sha256().slice(0, 4).hex() == "0204a5d8"
}
```

- **A hash** is `bytes.sha256()`, of 32 bytes, or `bytes.sha512()`, of 64, in an effect, a pure, or a window. Of a text it is that of its bytes, `said.bytes().sha256()`, and of any value that of its JSON, `Json.write(level).bytes().sha256()`, whose names are in one order. MD5 and SHA-1 are not here, since two contents are made with the same one.
- **A code under a key**, HMAC, is `bytes.hmac_sha256(key)` or `bytes.hmac_sha512(key)`: only one who has the key makes it, and who checks it has the same key.
- **A check** is `key.verify(message, signature, how)`, a `Bool`, with the key, the message, and the signature as `Bytes`. How it is signed is one of the words of the table, which the program writes, and which the message is never asked: one that chose it could choose a way it can forge.
- **A secret checks a code too**, `hook.verify(message, code, "hmac_sha256")`, or `"hmac_sha512"`, and the key stays a secret. One whose variable is not set verifies nothing.
- **What is wrong is `false`**: another key, another message, a signature cut short, bytes that are no key. Nothing says which, as it would help only who tries.
- **Only an effect checks a signature**, in its `allow` or its lines, and the pures it calls; a test does too. A window is in the hands of who is checked, so there, in a flow, and in what a `shared` starts as, `verify` does not compile ([signature](errors.md#signature)): let the effect write what it found.
- **Whose it is.** The hash of a person's value is that person's, as a short text is found again by hashing all there are, and so is what a check says of it.
- **A password is not kept by its hash**: a machine tries a thousand million of them in a second.

| How | The signature | The key |
| --- | --- | --- |
| `"ed25519"` | 64 bytes. `EdDSA` in a token | 32 bytes |
| `"ecdsa_p256_sha256"` | The two numbers one after the other, 64 bytes, or as ASN.1 writes them. `ES256` | The point, 65 bytes, the first of them 4 |
| `"ecdsa_p384_sha384"` | The same, of 96 bytes. `ES384` | The point, 97 bytes |
| `"rsa_pkcs1_sha256"` | As many bytes as the key has. `RS256` | From 2048 to 8192 bits, an `RSAPublicKey` of PKCS #1 |
| `"rsa_pss_sha256"` | The same. `PS256` | The same |
| `"hmac_sha256"`, `"hmac_sha512"` | 32 bytes, or 64. `HS256`, `HS512` | Any bytes, the same that made it |

A public key is also read as X.509 writes it, which says its algorithm: that is what a file that begins with `-----BEGIN PUBLIC KEY-----` holds, in base64. Its lines but the first and the last, one after the other, are read by `Bytes.of_base64`. One that says another algorithm than the check asks for verifies nothing.

### Steps

The runtime counts the steps of what it works out, so that a loop that does not end stops, and holds no other call for longer than a bound. A step is at most about a tenth of a microsecond of work, and most often a quarter of that:

| What | Steps |
| --- | --- |
| A turn of a loop, a call of a pure or of a function | One, and one more for each 16 small operations of its lines after the first 16, on the longest way through them. A name or a test is one of them, an operator or a field two, `some(x)` or `rows[0]` four, a record or a list eight |
| A text with holes; a method of a text, an amount, a `Decimal`, a day or an instant, a map, a set, or bytes; an operator between two `Decimal`s | One, besides what it reads and makes |
| What an operation reads or makes | One for each item of a list, a tuple, a record, a map, or a set, for each 64 bytes of a text or of bytes, for each 16 of a number or a day written out and of [JSON](#json) written, and for each 8 of JSON read. A [pattern](#patterns) reads 8 characters of a text in one, and takes a few more where it matches, by its size. A [hash](#hashes-and-signatures) reads 16 bytes in one, and a code under a key too. Of two values compared, eight of what they hold are one. A key looked for among a thousand, `prices["tea"]`, is ten, the times they are halved |
| A check of a signature | 500 of Ed25519, 600 of P-256, 5,200 of P-384, and of RSA 300 for a key of 2048 bits to 3,300 for one of 8192, besides the hash of the message |

The lines of a loop inside another are counted at its own turns, and a small pure, which the compiler writes in the place of its call, counts as the operations it is. A call of a [constant](#pures-that-compute) is its value, and counts as a name does.

- **A call of an effect** takes at most 10,000,000 steps, or as many as its header says, `effect close_month() steps 50_000_000 { ... }`, from 1_000 to 100_000_000. In them no other call runs: 10,000,000 take a tenth of a second when each is a turn that adds, a quarter to a half as most programs are written, and up to about one when each writes out a `Float`, and 100,000,000 ten times that. Its `allow`, its lines, and the effects it calls take them from the same count.
- **What a window reads** has as many as a call: each flow with all its rows, each total, each paint and each gesture of the window. So has what a `shared` starts as, which the compiler works out, and an invariant.
- **One that takes more** stops, `failure unavailable`, with nothing written, and the server's log says which effect it is, how many it had, and the pure and the line it was at when it took the last, `spin took the 1_000 steps a call of it takes at most, in turns at line 26`. A slower machine counts the same, where a clock would not. A value that two names share may count less than one that the server has read back from its log, as two lists that are one are equal without a look inside.

A value that a call writes, gives back, sends, or gives another system is at most 16 MiB, and so is any text or value of `Bytes` that it works out; of a list, a map, or a set written over the one there, what is counted is the rows and the entries that are not those of the one there, so shared state may hold more than a call may give; a commit is at most what its effect `commits`, and calls may be 100,000 deep; past one of them the call stops the same way. A pure whose names, and the items of whose tuples and calls, are more than 30,000 at one time does not compile.

### What the compiler checks

The program is checked before it starts. A value is written where its kind is asked for: a `Text` into an `Int` shared, a `Money[usd]` into a `Money[eur]` field, a record with a field missing or one it does not have. An operator gets the kinds it works on: `+` on two numbers of one kind, two `Text`s, two lists of one kind, two `Bytes`, two maps of one kind, or two `Money` of one currency; `-` on two numbers of one kind, two sets of one kind, or two `Money` of one currency; `*` on two numbers of one kind, or a `Money` and an `Int`, either first; `/` and `%` on two whole numbers of one kind or two `Float`s, and no division of `Money` or of a `Decimal`, which `split` and `divide` do; `&`, `|`, `^`, and `~` on whole numbers of one kind, `&` and `|` on two sets of one kind, and `<<` and `>>` on a whole number and an `Int`; `<`, `>`, `<=`, and `>=` on two numbers of one kind, two `Time`s, two `Duration`s, two `Date`s, two `Zoned`s, two `Money` of one currency, or two `Text`s, by their characters, so `"Z" < "a"`, where the `sort` of a flow puts them as a person reads them; `==` and `!=` on two values of one kind. How a `Time`, a `Duration`, a `Date`, and a `Zoned` are added, taken away, and divided is in [Time and the calendar](#time-and-the-calendar). An amount times a `Decimal` is `price.times(rate, "half_even")`, which says how it rounds, and an amount never meets a `Float`. What stops the effect when it runs is said in [Numbers](#numbers) and in [Time and the calendar](#time-and-the-calendar). `if a { } else if b { } else { }` chains conditions, in an effect, a screen, and an expression, and `match` holds a value against its cases ([Match](#match)). A condition is a `Bool`. A call has the arguments its effect or pure declares, in number and in kind. A tag belongs to the enum of what it is compared with. A message is made of one row of its record, and has only the fields it lists. A `pure` returns what it says. A name is declared.

The compiler reports the mistakes of a program together, in every file of it, each with its place, the line, a mark under the word, and a suggestion when a name is one slip away from a declared one. It reads the syntax first, where a mistake hides what is after it in its own declaration, line of a view's setup, or element of a template, and no other; then how the program is made, its records, relations, domains, and tenants; and then what every import, effect, pure, flow, view, and page says. Each of the three reads what the one before accepted, so fixing a mistake of an earlier one can show more. A mistake that only follows from another on its line is not said beside it. A mistake in an item is placed at its name, and one in a hole of a text at its place in the text:

```
error: Item has no field lable
 --> shop.sky:6:39
  |
6 |   items[caller] <- Item { id: caller, lable: text_label }
  |                                       ^^^^^
  = help: did you mean `label`?
```

An expression, a block, or a chain of operators is nested at most 200 deep; deeper is a mistake at its place, which a `let` or a `pure` splits. So is a text in the hole of another at most 50 deep.

Every kind is known before the program runs, from what the program writes and what it declares, and a value whose kind nothing says is a mistake (`kind-unknown`). A shared value takes its kind from its start and from every write of its effects and of the first lines of its tests, `xs = ["a"]`, followed to the end of a chain of values written from each other; what an effect gives, the kind that its header says, is known to every body that calls it, wherever it is declared. A query names the kind of its rows, `db.query[Item](...)`: the columns its select names are the fields of that record, each one, except an `Option` it may leave out; and `check --fix` writes the record whose fields are the columns it selects. In a screen, `presence.count` is an `Int`, the windows on the same screen with the same arguments, and `presence.cursor` is a `List` of what the other windows there put in `presence cursor`; a presence declared with `across` after its start value, `presence online = false across`, is shared on the whole screen whatever its arguments. In a `test`, `history` and `presence` are known: `history.empty`, `history.last.name`, `history.last.who`, `history.names`, `history.of(effect)`, and `presence.count`, which there counts the windows the test has open; each line of a test reads them, and the name of an effect, `buy`, is the `Text` of its name, so `history.last.name == buy`. An effect, a pure, or a view reads neither. A collection of records is read by the `Id` of a row, `orders[id]`; a list of anything else by a position, `xs[0]`, and a shared one never by a position, which moves when someone else writes it; a map is read by a key, `prices["tea"]`. A record cannot hold itself, directly or through other records, except through an `Option`, a `List`, or a `Map`. In the condition of an `if`, `Name {` opens the block, so a record there is written in parentheses: `if found == (Point { x: 1 }) {`. A window is never sent a collection, so a screen reads rows through a flow, `s-for="row in mine"`, and not `rows[id]`, `rows.length()`, or a pure that reads the collection; each of those does not compile. Whether the caller has a row is a flow whose `where` is `id == caller`. A program with tests and no screen runs its tests. A step of a `migrate` reads the fields the record had, which the program no longer declares. The first step says them with their kinds, `migrate Order 1 -> 2 (id: Id, price: Int)`, as the log's rows hold them: a name it reads that it does not say does not compile, and a log whose rows hold another kind, or no such field, is refused when it opens, as `check --log` says first; a record changed without a step is told the step to write, with the fields the log holds. The first step says each field once. A later step reads what the step before it wrote, `cents` and `n` below, says nothing of it, and a name that step did not write does not compile; a log whose rows are at that step's version is held to what it reads, and is refused when they have no such field or hold it as another kind. The last step is held to the record, and the earlier ones are a record literal held to their own expressions and not to the record, because the record they make is not the one the program declares. A record a row holds, `lines: List[Line]`, goes through its own steps first, so a step of the row reads it, and says its kind, as the program declares it now. A step that stops on a row, as a division by zero, refuses the log, and so does a row a step does not make whole, a row without a field a step reads, and a row the last step makes that is not the record. A kind the header wrote is read as the program reads it now: `Money[eur]` is `Money[EUR]`, and a record or an enum renamed with `was` is the one it became. `orders[id]` is an Option, and so is a field of it, `orders[id].total`. An Option is not added, ordered, or compared: it is tested with `is some` or `is none`, or named with `is some(held)`. An `expect` reads `orders[id].total` as the field, because a row that is not there fails the line, whatever the line does with the field, and the failure names the row; `is some` and `is none` of it ask whether it is there, as anywhere.

`x is some(found)`, as any [shape](#shapes) that names, names what `x` holds for the rest of an `and` and for the block it guards, so `allow orders[id] is some(held) and held.owner == caller` is false, and not a failure, when there is no row. `and` and `or` stop at the side that decides, so the other side is not read.

### A record that changes

The log keeps rows as they were written. A program whose record has other fields says in a `migrate` how a row of the one before becomes one of now, and says what changed; the other fields are as they were:

```sky
record Job {
  id: Id
  title: Text
  length: Duration
  urgent: Bool
}

migrate Job 1 -> 2 (hours: Int) { urgent: false }
migrate Job 2 -> 3 { length: hours * 1.hour }

shared jobs: List[Job] = []
```

A `Job` had an `id`, a `title`, and its `hours`. Version 2 gave it `urgent`, and version 3 a `length` in the place of `hours`, which goes.

- **A step says each field that is new or of another kind,** from the fields of the row as it was. One the record no longer has goes, so a step that only takes fields away is `{ }`.
- **The first step says the fields it reads that the record no longer has, or has as another kind,** with their kinds as the log holds them, `(hours: Int)`: the program does not declare the record they were of. It says too those that a later step reads. A later step reads what the one before it made.
- **It is in the file of the record.** One in another file says every field.
- **A step may say the whole record,** `migrate Order 1 -> 2 (id: Id, price: Int) { Order { id: id, total: price eur } }`, and the first then says each field it reads. The two are one, whatever order the fields are in: a log written by a program with one is opened by a program with the other. The last step may be any value of the record, as an `if` between two.
- **What a step says stays.** The rows of a log were made by it, so a program whose steps up to that version say something else does not open it, and says which step is to be put back.

An enum that gives a tag up, while rows hold it, is given another name, and the one of before stays for the step that reads it, `migrate Order 1 -> 2 (state: State) { state: match state { State.Open -> Stage.Open, ... } }`, which says what each tag becomes. One that is only given more tags needs no step.

A field of the rows as they were that is a person's is read as one, `migrate Note 1 -> 2 (id: Id, author: Id, personal body of author: Text)`, and what a step makes from it is written into a personal field of the same person, as in an effect. It stays theirs, is kept until the day it was kept until, and is cleared by their `forget`. One that a step leaves as it was needs no word.

A log that holds rows of another version is refused when it is opened, by `skelpy dev`, by a built server, and by `skelpy check --log`, with the `migrate` to write, and its file. A record that no shared value is made of and no effect takes, as the parts a `pure` works a price out from, is in no log: its fields change, and it goes, without a step.

A package writes the steps of its own records: `skelpy publish` refuses a version whose record changed without one, or that says something else in a step it published, since the programs that use it keep rows of the one before.

## Declarations

```sky
shared stock = 5
shared orders: List[Order] = []

pure after_buy() -> Int { stock - 1 }

effect buy() {
  allow anyone
  stock <- stock - 1
}

effect place(total: Money[eur]) -> Id {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, total: total }
  id
}

record Order {
  id: Id
  total: Money[eur]
}

view Register(Order) {
  allow anyone
  id
  total
}

flow rows(orders) as Register limit 8 sort total

test "name" {
  session anna
  expect stock == 5
}
```

`let` binds a name that is not reassigned, on a line of an effect, a test, or a pure. It says the kind of what it holds when the value does not, or to have it checked, `let none_yet: List[Order] = []`, as a `var`, a `local`, a `presence`, an `own`, and a `derived` do. A `var` is of a pure, and its lines change it ([Pures that compute](#pures-that-compute)).

`invariant slots.count(|s| s.seats_left < 0) == 0` is a rule of the state: a `Bool` that reads the shared state and the pures, and not `caller`, `now`, or an effect. Every test checks each invariant after each of its lines, and says which one broke after which line; `skelpy test --simulate` checks them after each step. A server does not check them. `invariant` is a word only where an item starts.

`purpose support "Answering a person's questions about their order"` declares what a person's data may be kept for, with the sentence the record of processing says ([design](design/personal.md)). A personal field says the purposes it is kept for after its kind, `personal note of owner: Text for support`, or `for support, billing`; a comma followed by the next field, `for support, title: Text`, is the record's. Then every effect, pure, view, and message that uses the field says `for` one of them: an effect and a pure after their parameters and the kind of their result, a view and a message after their record, `view Mine(Ticket) for support`. Reading the field, writing it in a record or a row, and a view or a message that lists it are uses; a declaration that says none of its purposes, or another, does not compile, and each answers for its own uses, so a pure that reads the field says it, and an effect that calls the pure does not. A purpose that no field is kept for does not compile, a purpose on a field that is no person's does not, and a field without one is free. `forget`, a test, a migration, and an invariant are not uses. `purpose` is a word only where an item starts, and a module exports a purpose as it exports a record. A purpose's name is read only after `for`, so it is apart from the names of values: `purpose notes` and `shared notes` are two names, and a parameter may be called `support`. `keep 2.years` after a personal field's kind, on its line, before or after its purposes, says how long a value of it is kept after it is written, in `day`s, `days`, `year`s, or `years`: the server clears it at the end of that day, in the state, which a window shows forgotten, and in the log, by an event of the clock, `keep`; and it deletes that day's key of the person, kept beside their key, which sealed the value, so a copy or a backup of the log made before cannot open it either. A row written again keeps the day its value is cleared after, and a value copied from it keeps it too. `forget` deletes a person's keys for each day with their key. A field without `keep` is kept until `forget`, and `keep` on a field that is no person's does not compile. A person's data goes to another system, a model, a service, or a database a query asks, only by a call that says one of these purposes, as [Models and services](#models-and-services) says.

A `flow` names a collection, the view it sends, and how many rows a window holds at most, `limit 20`, from 1 to 1000, or 100 when it says none; then `where`, the rows it keeps, and `sort`, a field of the view, from the smallest or with `desc` from the largest, in either order and each once (numbers by their value, a `Time`, a `Date`, and a `Zoned` from the earliest, a `Duration` from the shortest, an amount by its currency and then its value, `false` before `true`, a tag in the order its enum declares it, of an enum whose tags hold nothing, `none` first, and a text by its letters without regard to case or accents, `apple`, `Banana`, `Éclair`, and then as it is written, the same on every system): `flow class(enrolments) as ClassRow limit 100 where teacher == caller sort turn`. Rows of the same value keep the collection's order. A view reads the rows of a flow in an `s-for` and in any value, by its name, `all.length()`, or, of one that takes arguments, by a call, `<p s-if="named(search).length() == 0">Nothing found</p>`: those the window holds, up to its `limit`. A flow may take arguments after its collection, which its `where` reads, `flow by_day(rows, on: Text) as Shown limit 100 where day == on`, and has rows of its own for each set of them the screen writes, `by_day('mon')` and `by_day('tue')`, and may be given what a row it is read inside says, `s-for="line in lines_of(order.id) key line.id"` or `{lines_of(order.id).length()}` inside the `s-for` of `order`: the window is sent the rows of each, those of one argument once however many places ask for them, and they go with the last that asks. What it is read inside has a bound, the rows of a flow or a list the view writes, `['mon', 'tue']`, and a window holds at most 10,000 rows read inside others; an argument is what the server has, and neither an `own` value nor a name that the expression makes, as the row of a `map` (`skelpy explain flow-rows`). `limit 50 from end` shows the last 50 rows of that order, as a chat shows its last messages, and goes on showing the last as rows come, until the window scrolls; without it, a window shows the first. `where` and `sort` read a personal field only when every row the flow keeps is the window's own person's, `where owner == caller and amount > 3 sort amount`: of anyone else's, which rows a window gets, and their order, would tell it something of a value that is sealed for it. A pure they call is held to the same. `locks rows` is written in an effect's header, `effect promote(id: Id) locks rows {`.

An effect's header says too how much one commit of it writes at most, `commits 256.kib`, in `kib` or `mib`, from 1.kib to 1.mib, 64.kib when it says none, which is the most its event keeps of what other systems answered it as well: a commit over it fails with `unavailable`, and the server log says so, `patch is 70000 bytes, above 65536, as promote commits`. What a commit writes of a list, a map, or a set is what it changed of it, the rows, items, or entries it took away with those it put there, so a list emptied or put in another order counts its items twice, and one item more counts once. It says how long a call of it waits behind another for what the effect holds, `waits 5.s`, from 1.ms to 10.s, a second when it says none, before it fails with `busy`: counted from when it began to wait, however often it is run again meanwhile, as a call that gives back what it held runs the calls that wait, and one that still finds what it needs held waits on. And it says how many steps what a call of it computes takes at most, `steps 50_000_000`, from 1_000 to 100_000_000, 10_000_000 when it says none ([Steps](#steps)). The clauses of a header, `locks`, `reads`, `for`, `outside tenant` or `across tenants`, `commits`, `waits`, and `steps`, come in any order, each once: `effect close_month() locks invoices commits 1.mib waits 5.s {`. A number out of its range does not compile ([bound](errors.md#bound)), and `skelpy map` says the bounds of each effect.

A program does not set the bounds that keep the server for every program and every caller, each in step with those it sets, and each a number of `crates/skelpy-core/src/bounds.rs`: a caller makes at most 10,000 calls an hour and sends at most 16.mib of arguments an hour, sixteen of the largest commit, and has at most 100 jobs of `after` waiting, where those the clock and the gates send are not counted, as the program's own schedule bounds them; a window sends at most 2.mib in one frame and a gate is sent at most 2.mib in one message, the largest commit and room for the JSON around it, so a call that writes `commits 1.mib` is one a window or another system can make; an answer of a model or a service is at most 1.mib, the most an event keeps of it; a query of a database gives at most 1000 rows, a statement runs at most 5 s there, and a database is waited for 5 s to connect and 60 s for each answer; a model or a service is asked three times at most for one answer, after 0.5 s and 1 s; a call is run again with at most 32 answers and has at most 8 asks with other systems at once, all calls 128 while one of them has more than one, a caller has at most 8 calls waiting for other systems and all callers 256; a value a call works out and gives back, writes, or sends is at most 16.mib; what a window reads, and what no effect works out, takes at most 10,000,000 steps, and calls of pures are at most 100,000 deep; and a collection is released by a `declassify` at most once a minute.

A sum, a count, or a mean of a flow on a screen is a total: `{open.count()} open, {open.filter(|o| o.paid).sum(|o| o.total)} paid` is worked out on the server over every row of the flow that the window may see, past its `limit`, and the window receives the one value and none of the rows, unless it walks the flow too. It is sent again when a row changes or a name it reads does. It reads the fields its flow's view shows and nothing personal, since the rows it counts are not all the window's own, and the screen sees the view; besides the row, and in the arguments of the flow, `{named(search).length()} of {named(search).count()}`, it reads what the window holds, its parameters, its locals, the shared values, and `caller`, and not a row of a `for` around it (`skelpy explain screen-total`). A `fold`, a `map`, a `first`, and a `last` of a flow read the rows in the window.

A record in the files here is one field per line, and its closing `}` is alone on the following line. The compiler follows the braces, so the same record on a single line is the same program.

### The rows of a view

A window has of a record what a view shows of it, and the compiler reads every line that a window runs with that in mind:

```sky
record Order {
  id: Id
  customer: Id
  total: Int
  note: Text
}

view Card(Order) {
  allow anyone
  id
  total
  note to customer
}

shared orders: List[Order] = []

flow recent(orders) as Card limit 20

pure large(order: Order) -> Bool { order.total > 100 }

pure largest(all: List[Order]) -> Option[Order] {
  all.filter(|order| large(order)).max_by(|one| one.total)
}

pure said(card: Card) -> Text { card.note.default("for {card.total}") }
```

- **A pure that takes an `Order` takes a row of `Card`** as long as `Card` shows what it reads, itself and through the pures, the functions, and the interfaces it calls. `large(o)`, for an `o` of `recent`, reads `total`; were it to read `customer`, the page would not compile, and the mistake says which pure reads the field and which view does not show it ([not-in-view](errors.md#not-in-view)). What it gives of the rows is a row of the view too: `largest(cards)` gives a card, whose `customer` is not there to read.
- **The name of a view is the kind of its rows,** in a pure, a prop of a component, and an `own` value: `card: Card`, `List[Card]`. It has the fields the view lists, what it reads from a replica or a lookup among them, each as the view shows it, so a field shown `to` a person or a relation is an `Option`. A [shape](#shapes) names either: `Order { id, total }` or `Card { id, total }`.
- **A row of a view is not kept or sent:** a shared value, a field, a `local`, a presence, and what an effect takes hold an id, and the effect reads the row, whole and as it is by then ([view-rows](errors.md#view-rows)).

## Organisations

`tenant Company members Member` keeps the organisations of a program apart ([design](design/tenants.md)). `Company` is the record of the organisations, kept in one collection, and `Member` the record of who belongs to one, kept in one collection, with `person: Id`; a person may be in several. Each row of every other collection, and of a replica of one, belongs to one company: the compiler adds a field named after the tenant, `company: Id`, to each of their records, which the program reads and does not write. A replica of the companies is kept as the companies are, each row the company of its Id.

Each effect runs in one of three places, which its header says after the kind of its result:

- inside a company, the default. `tenant` is the company of the call, and a record of a company's rows made here is filled with `company: tenant`. The effect reads the rows of its company only: `projects.length()` counts this company's projects, and `projects[id]` is none for a row of another. It writes its company's rows and its company, and no value of the whole program. A person calls it in a company they are a member of, and the clock, the operator, and a gate in any.
- `outside tenant`, in no company: it reads no company's rows, and may make a company, with its first rows, its first member among them: `companies[id] <- Company { ... }` with a new `Id`, and `members[m] <- Member { id: m, person: caller, company: id }` with another, each saying the company it made. They are one transaction, since nothing else reaches the new company before the call commits ([rule 1](design-limits.md#transactions)). A message it sends runs inside the company it made, and `tell go Projects() in id` moves the window into it.
- `across tenants`, in every company: it reads every row and writes any, and a record it makes says `company:`. Its `allow` names the operator, the clock, or a gate. A message it sends to an effect of a company names the company it runs in, `after 0.ms remind(o.name) in o.id`, as in a bounded `for` over the companies; one that names none does not compile. An effect inside a company, or outside any, names none: its messages run in its own company, or in the one it made.

A `migrate` of a record of a company's rows leaves the field out: each row keeps its company from the row before; a step may say it, `company: ...`, for rows written before the program had a tenant, and it is the one place a program writes it. An organisation is taken away by dropping its row, `drop companies[tenant]` from inside it or `drop companies[id]` across them, and its rows go with it: the clock clears them as events `close` of at most 500 rows each, one at each wake, so a commit stays bounded however many it had, and calls go on between them. A call in it is refused from then on, a message or a job for it with it, and a window in it goes to the first screen. A restart finds what is left and clears it. An effect calls only effects of its own place; one of another is sent a message. A message, and a job of `after`, runs in the company of the call that sent it, through a restart. The clock's `every` and a gate run effects outside any company or across them. A pure makes no company's rows. In a test, a call of an effect of a company says which: `let id = add_project("x") as anna in acme`.

A screen is of a company, the one the window is in, which its address names first: `/<company>/Projects`. A window opens it when its person is a member of that company, or a guest a relation across companies lets in ([Relations](#relations)), and the screen's `allow` reads `tenant` too. Its flows read the rows of that company only, and its `presence` counts and shows the windows of that company only, one that is `across` too; going from one of its screens to another keeps the company, and `back` goes back to the company it was in. A screen whose setup says `outside tenant` is in none: the home screen, where a window opens at `/`, is one, and so is one that lists the companies a person belongs to. There a flow of the members reads the rows that name the caller, and of every other company's collection none, and a `go` into a company names it: `<button type="button" @click="go Projects() in m.company">`. It calls no effect of a company, which would run in none. `skelpy map` says where each effect runs and what keeps the companies apart, and `skelpy surface` the company a screen's rows are read in.

## Relations

`relation members of Project in memberships by project` says who a row of `Project` lets in ([design](design/relations.md)): a row of `memberships` ties its `person: Id` to the `Project` its `project: Id` names, with its `role` when its record has one, a tag of an enum whose tags hold nothing. The collection is a `shared` list of records, not a replica, and a relation's name is a name of its module, as an effect's is. `relation` is a word only where an item starts.

`who in row.members` is a `Bool`: whether a row of the relation ties `who`, an `Id`, to the row, which is a `Project` or its `Id`, so `caller in project.members` reads the same where `project` is a field that names one and where it is a row. `as Owner` asks for the role too, and `as (Owner, Editor)` for one of several; `as` on a relation whose rows have no role does not compile. The server finds the rows of one project by an index of `project`, so the test reads that project's rows and not every row.

It is read where `allow` is read, and anywhere a `Bool` is:

- In an effect, `allow caller in project.members as Owner`. It reads the relation's rows whole, as a `count` reads a collection, so the effect `locks memberships`, and sees them as they are when it runs. An effect that makes a row writes its first ties with it, each with a new `Id` and naming it, `memberships[tie] <- Membership { id: tie, project: id, person: caller, role: Owner }`: they are one transaction, since nothing else reaches the new row before the call commits ([rule 1](design-limits.md#transactions)).
- In a view, `allow caller in project.members`: a flow of it sends a window the rows whose project its person is a member of, and only those, and sends them again when a row of the relation that ties that person comes, goes, or is written, though no row of the flow changed.
- In a screen's `allow`, which the server checks when a window opens the screen; what the screen shows after comes through its flows, whose views check theirs at each commit. A screen's markup does not read one, since a window is not sent the relation's rows.

A view shows a field `to` a relation of its row, `mark to course.teachers`: the windows of the people the relation ties to the course the row's `course` names receive it, the person whose it is too when it is a person's, and every other window receives it sealed. A person's value is shown so only in a view that says a purpose it is kept for, and a flow does not filter or sort by it. A window is sent the flow again when a row of the relation comes or goes.

In a program that keeps organisations apart, the rows of a relation are its organisation's, as every other row is, so `caller in project.members` reads the memberships of the organisation the call or the window is in: what a view's `allow`, a flow's `where`, or a screen's `allow` reads of a collection, a window in an organisation reads of its organisation alone, as an effect does, and a row another organisation wrote lets no one in. `relation guests of Project in shares by project across tenants` ties a person of any organisation, or of none, to a row of this one: a guest. A guest opens a screen of the organisation only when its `allow` reads a relation across organisations and holds, is sent the rows of a flow only when its view's `allow` reads one, and of every other flow none, with a total of none, and calls an effect only when its `allow` reads one and holds. Inside an organisation `anyone` is anyone who belongs to it, so a guest reads it false: `allow anyone or caller in project.guests` lets in the members and the guests of the project. A flow of a screen outside any organisation reads the rows of such a relation that name the caller, in every organisation, so a person's home lists what is shared with them, and `go Room(s.project) in s.company` opens one. The relation's rows are kept by an organisation, and the program says who writes them, as for any row. `skelpy map` says what each relation ties and which effects write its rows, `skelpy surface` which flows a relation sends again, and `skelpy why` through which relation a row reaches a window.

## What a line may do

Every line has a form that the program can carry out, and the compiler refuses the others where they are written. Nothing is skipped.

- `for item in list limit N { ... }` walks a list an effect holds, at most N items, N from 1 to 100; a longer list fails the call with `unavailable`. `for (product, price) in prices.entries() limit 100 { ... }` names what each tuple of the list holds. Its body holds `after`, `let`, `if`, `match`, `reject`, and writes whose row does not depend on the item; a message it sends with a key makes the key from the item, `key item.id`, which goes once for that item however often the `for` runs, or from an `Id` made in the `for`, `let sent = Id.new()` and `key sent`, which goes each time it runs, as what a job of `every` sends each of its rows does. A `for` is not in another `for`, in a test, or in a screen's statements; a `for` over a collection reads all of it, and the effect locks it. A key is a `Text`, an `Int`, or an `Id`, and a field of the item is one.
- A write is `name <- value`, `record.field <- value` for a shared record, `rows[id] <- row`, `rows[id].field <- value`, or `prices[key] <- value` for an entry of a map; `drop` takes away a row, `drop rows[id]`, or an entry of a map or of a set. A path is written only on `shared` state, and it goes one field deep.
- The record that a collection holds says `id: Id`, and the row written at `rows[key]` has that key as its id. A row written at another key is refused at compile time when both are names, and `unavailable` at run time otherwise.
- A button, an input, `after`, `stop`, an `else`, and `every` name an effect that the program has, `go` a screen, `tell focus` an input of some screen, and a button's `=` a `local` or `presence` of its screen, each with the nearest name offered when it is not one. A method is one of the library (below), `of`, `holds`, `parse`, or `wrap` of a kind of number, what another kind is asked of itself, `Date.of`, `Id.new`, `Id.parse`, or a secret's `query` and `verify`; one that is not does not compile, and the mistake lists the methods of that kind. A flow is read by a screen, and an effect reads its collection. `every` needs a time that is more than nothing.
- A value on a line of its own is what an effect gives back: its last line, or the last line of the branches of its last `if` or `match`. The kind of it is said in the header, `effect place(total: Int) -> Id`, and is given on every way through the effect that does not reject. `return left` gives it before the last line, and a `return` alone ends an effect that gives nothing; what it wrote until there is kept, where a `reject` keeps nothing. A line that a `return` or a `reject` leaves behind on every way does not compile. A call of an effect on that line, `place(total)`, gives what that one gave. Any expression can be that value: one that starts with a `(` or a `[` is a tuple, a list, or a map, and does not go on from the line before. A line that starts with a minus goes on from the line before, `- fee`, and one whose minus touches its number, `-3`, does not compile: a value below zero on a line of its own is `(-3)`. Anywhere else, and in a test, it does not compile: a test checks with `expect`.
- A field is written on a row that is there, `rows[id].field <- value`; on a key with no row the effect stops with `unavailable` and writes nothing. A row is made whole, `rows[id] <- Record { ... }`.
- The loop of an effect is its `for`, at most 100 items; what an effect has to work out, a pure does, with `var`, `while`, and as many turns as its steps allow, and the effect calls it. A pure writes nothing: `<-`, `reject`, and `after` are not lines of it.
- A pure reads its arguments and the shared state, wherever it is called, in an effect or in a screen, and so does a function written in one. `caller`, `operator`, `clock`, `tenant`, `anyone`, a gate, and a secret are not read in it: what it needs of them is given to it as an argument, `pure mine(who: Id)` called as `mine(caller)`.
- An effect is called on a line of its own, `buy(id)`, or as `let x = effect(...)`, which gives its result. One that gives a `Result` may not have done what was asked, so its `err` is read where it is called, by a `match`, a name, or a `?`, and `let _ = store(id)` lets it go; a line that reads nothing of it does not compile ([unread-err](errors.md#unread-err)). Inside an expression, and in a `pure`, a call does not compile. `let x = pure(...)` is a value like any other.
- `=` changes a `local` or a `presence` of a screen, and in an effect it changes the one of the caller's window, once the call commits: a call that refuses leaves what the person typed. `<-` is the only write of shared state, so `n = 5` on a shared `n` does not compile. In a pure it changes a `var`. A name that an effect made, a parameter or a `let`, is not changed, and a name that no screen has is an error with the nearest one offered.
- `drop rows[id]` drops a row of a collection.
- `allow` reads. It may call a `pure` and may not call an effect.
- An effect that calls an effect runs it in the same commit, so the calls cannot make a loop: `a` calling `b` calling `a` does not compile. `after 5.ms a()` runs it later and is not a call.
- `session`, `close`, `database`, `expect`, and what a system answers, `bank.get("/rate") -> 7`, are for [tests](#tests), and `local` and `presence` for screens.
- A screen says its `local`s, its `presence`, and its `allow`, once, in any order, before what it shows; one of them after what it shows does not compile.

## Outcomes

| Result | When |
| --- | --- |
| commit | The effect appended one event |
| `reject "..."` | The effect refused. The draft is dropped |
| `failure forbidden` | `allow` is false |
| `failure busy` | The effect waited longer than its `waits` says, a second when it says none, for the values it needs |
| `failure quota` | The caller is over a limit, which fills again with time: 10000 calls and 16 MiB of arguments an hour, 100 jobs of `after` waiting at once. The clock and the gates are not charged |
| `failure unavailable` | The effect does not exist, or an argument is not what the effect asks for; the effect stopped at a mistake as it ran, a division by zero, a number its kind does not hold, or more steps than its header says; its commit is above what it `commits`; the disk refused it; or it is a repeat the server cannot answer. The server's log says which |
| `failure too_few` | A total that the effect publishes with [`declassify`](#domains-of-several-rows) is of too few rows, or one of them makes most of it |

A `reject`, a `failure`, and a `live` call overtaken by a newer one append nothing.

## What a window sends

The frames of a window and of the server, the operator's route, a gate's, those between the nodes of a cluster, and MCP's, with their versions, are written in [their specification](spec/protocols.md).

A window sends whatever it likes, so the server checks it before the program reads it.

- **Arguments.** A call carries as many arguments as the effect has parameters, and each one is of the kind of its parameter: a number of that kind and no other, `Text`, `Bool`, an `Id` of sixteen bytes, `Money[eur]` with the currency in capitals as `1000 eur` is read, a `Time`, a `Duration`, a `Date`, a `TimeOfDay`, a `Zone`, a `Zoned`, or `Bytes`, each as its own kind and never as a number or a text, a tag of the enum with a value of each kind it holds, a `List[T]` of `T`, a tuple with as many values as its kind says, a `Map` and a `Set` whose keys and values are of theirs, an `Option[T]` as `none` or `some`, a `Result[T, E]` as `ok` or `err`, and a record or a message with fields that it has and of the kinds it says. A record has every field it is made of and no other, and names its own record when it names one. A `personal` mark and a `forgotten` value are made by the server and are refused from outside; a `personal` argument is a plain value, and the server decides whose it is. One that is not as asked is `failure unavailable`, nothing is written, and the server log says which argument was wrong.
- **What a window receives.** The flows its screen reads, the shared names that the screen and the pures it runs read, and of a shared record only the fields that it reads. A collection is never sent; its flows are.
- **Whose a value is.** A field a view lists `to` a person, `note to author`, reaches only the window of the person the row's `author` names, an `Id`, and every other window receives it empty, so a screen reads it as an `Option`; a flow does not filter or sort by it, and a total does not read it, unless its rows reach no other window: `allow caller == author` in the view, or `where author == caller and ...` in the flow (`skelpy explain owned-field`). A field a view lists `to` a relation of its row, `note to course.teachers`, reaches the windows of the people the relation ties to the row the field names ([Relations](#relations)). A `personal` value reaches the window of its subject, and, in a view that says a purpose it is kept for, the window of the person a field of its row names, `name to teacher`, or of the people a relation ties to the row, `name to course.teachers`; it stays the person's, with its kind, and `forget` clears it for all of them. Where the view lets those people alone see the row, `allow caller in course.teachers`, a flow of it sorts and searches by the name, `where name.contains(q) sort name`, and a total reads it: each window is told only of names it reads. `skelpy processing` lists them among who receives it. Any other window receives it sealed, shown as nothing, in a flow, a shared value, or a record inside one. It goes to another effect only as the same person's: a parameter `personal name of student` of an effect of the clock (or of the operator) takes it when the argument given for `student` is its subject, `caller` for what the caller sent, `held.student` for `held.name` of a row. A message holds it marked with that person, so `forget` clears it before it is delivered. A condition on the caller's own value, what they sent or a row that is theirs, `allow t.owner == caller`, may refuse, write, and give a result, since the caller learns nothing new of themselves. One on another person's decides only what is that person's: it writes a personal field of theirs, or sends it on as theirs, and does nothing another would learn it by, a field others see, a result, a `reject`, a row dropped, a database, in it and in each effect it calls or sends to ([design](design/personal.md#what-a-condition-tells)). None may `tell`.
- **What a window keeps.** A window sets only a `local` or a `presence` of the screen it is on, of the kind the compiler found for it, at most 64 KiB, and never a `personal` or `forgotten` value, which only the server makes. Anything else closes its socket and the server log says what was wrong; but what a window set at a place it was sent away from meanwhile is let go of. A window holds itself to the size: an input that holds more says `aria-invalid`, and a call whose arguments are more than a frame carries is refused there, `unavailable`. A `local` the server does not read is told it once, when the window connects again, for the window to go on from. An effect does not read what a window keeps, and a screen binds `caller` after it, so a window cannot be the operator, someone else, or a shared value. An effect's `=` changes the name on the caller's window when the screen it is on keeps it, and the value fits the kind that name has on every screen that keeps it.
- **Call ids.** A window gives each call an id of at most 64 characters, and sends the same id again when it does not hear the answer. A call that committed is answered again with what it gave and is not run again, also after the server restarted, because the id is in the event. Once the window hears the answer it says so, with the next thing it says or a second later, and the server lets go of the id: a server holds the ids of the calls whose answers are on their way, and not of every call it answered, in its memory and in each checkpoint. An id no window says it heard, as of a tab closed with the answer on its way, is kept thirty days: longer than a window stays away with a call it did not hear the answer of. After that it is let go of too, and the same id is a new call. The answer belongs to the person who made the call. The last 10000 answers are kept in memory; an older one is read from its event, since the log keeps the ids. A call that changed nothing has no event, so its answer is in memory only: once it has left, the same id runs the read again, which changes nothing. The answer to a call that wrote something of a person's is sealed as theirs in the log: once they are forgotten, the same id is answered that the call was done, with `forgotten` for what it gave.
- **Who is asking.** An address holds at most 200 sockets open and a person 16, and an address brings in at most 100 new people an hour; a socket over that is answered 429. These, a quota, and the limit on wrong codes are kept for the address of the socket, of IPv6 the network of 64 bits it is in, and so is the number of connections it holds, 512. A window that does not read what it is sent, or sends without end, costs the server no more than a bound, and one whose network is gone leaves its screen within a minute ([the protocol](spec/protocols.md#a-turn-and-what-a-window-may-cost)). Behind a proxy that you run, set `SKELPY_TRUST_PROXY=1` and the last address that the proxy wrote in `x-forwarded-for` is used instead. Without it that header is ignored, since anyone can send it.
- **Addresses.** Each screen has an address, which the browser shows and keeps: `go Seats(room)` is at `/Seats/<room>`, by the name of the screen's file wherever its folder is, and the home screen, when it takes nothing, at `/`. Each argument is one part of the path, by its kind: an `Id` as its 32 hex digits, as `skelpy call` prints it, a number of any kind by its digits, `1.5`, a `Money` in minor units, a `Time` in milliseconds since 1970, a `Duration` in milliseconds, a `Date` as `2026-12-25`, a `TimeOfDay` as `09:30`, a `Zone` by its name, a `Bool` as `true` or `false`, a tag by its name, and a `Text` with what a path cannot hold escaped, `.` and `..`, which a browser takes for folders, after a `~`. An address is at most 8 KiB, and a window does not go where it would be longer, which the server log says. A screen takes only these kinds, nothing personal and no secret; one that takes another does not compile. A screen's name starts with a capital letter and every path the server answers itself, `/live`, `/operator`, `/account`, `/screens`, `/styles`, `/assets`, `/app.css`, `/runtime.<hash>.js`, starts in lower case, so no address of a screen is one of them. A window says the address it is at when it connects, so a link, a reload, or a server that started again opens that screen, read back with the program's types and checked by the screen's `allow` as a `go` is. A window that lost the server and connects again says too what it held there, each `local` and `presence` that is no longer as the screen starts it, whether the person or an effect set it, and where it moved each flow, which the server takes, each value of its kind, when the window opens where it was, so a list a `local` filters stays as its input reads; and then where the person went meanwhile, by a `go` or `back`. An address that names no screen of the program, has an argument that is not of its kind, or that the screen does not allow, opens the first screen, and the address bar says so. A link to a part of the page, `href="#prices"`, goes there and asks the server nothing, so what the window holds stays. Each move to another place is an entry of the browser's history: `back` in a screen goes back in it too, and the browser's back and forward ask the server for the screen they come to, which checks it again; a back the server refuses leaves the window where it was, and the entry with it. The browser's back closes an open `layer` first, as `back` does. The same screen with other arguments is another place, so `go Seats(b)` from `Seats(a)` and then `back` comes back to `Seats(a)`. In a program with a tenant, a screen of an organisation is at the organisation's Id first, `/<company>/Seats/<room>`, and is opened only by a member of it; a screen outside any, `/` among them, has none ([Organisations](#organisations)). A window sends the addresses before the one it is at, at most 64 of 2048 bytes each, and the server keeps those that name a screen.
- **Frames and paths.** A frame that is not a value closes its socket, and so does one of more than 2 MiB, before it is read, and one nested more than 512 deep, which is not a value ([the bytes of a value](spec/values.md)). An argument nested more than 448 deep is not of its kind, and a call that would write a value of the state nested deeper is refused, `unavailable`, and said in the server's log, so the log and every window read what is written. A request's body is read up to what its route takes and refused past it, 413, before it is decoded: 1 MiB to `/operator`, 4 KiB to `/account`, and 256 MiB from another node of a cluster. A path or a cookie that is not text, and an `Origin` that is not a URL, are refused and do not stop the server. A screen that the program does not have is 404. The page, its runtime, its look, and its files are read only: a request with another method than `GET` or `HEAD` there is 405.
- **Refused calls.** A call that its effect's `allow` refused is said in the server's log, as an attempt to reach what the caller may not: the first of each effect in a minute at once, `refused add: its allow does not hold for MQE1-1B1J`, with the short form of who called, or its name for the operator, the clock, or a gate, and the others of that minute counted and said with the next one after it, so many refusals do not fill the log. A test says nothing of them.
- **Pages in frames.** A page of the program and `/account` say that no other site may draw them in a frame of its own (`frame-ancestors 'none'`, `X-Frame-Options: DENY`), where a click meant for that site could press a button of the program's.

## Databases

```sky fragment
record Product {
  id: Int
  name: Text
  price: Money[eur]
  note: Option[Text]
}
secret shop = postgres(env("SHOP_URL"))

effect find(shop: secret, id: Int) -> Option[Product] {
  allow anyone
  shop.one[Product]("select id, name, price_cents as price, note from products where id = $1", id)
}
```

### Reading a database

- `shop.query[Product]("select ...", a, b)` gives a `List[Product]`, and `shop.one[Product](...)` an `Option[Product]`: none for no row, and a failure for two. The SQL is a text literal without holes, and the values go in only as `$1`, `$2`, so no command is built from a value.
- Every row is checked against the record before the program sees it: each field from the column of its name, and no column that is not a field. A column that is NULL where the field is not an `Option`, a number the kind of the field does not hold, as 300 in a `u8` or a fraction in an `Int`, or a text that is not a tag of the enum fails the call, and the server log says which column of which row. A field that is an `Option` may be missing.
- The kinds of a column:

  | Kind | Read from |
  | --- | --- |
  | `Int` | An integer |
  | `i8` to `u128` | An integer, or a `numeric`, whose number is in the range of the kind; a `u64`, `i128`, or `u128` also from a `TEXT` column of SQLite, by its digits |
  | `Decimal` | A `numeric` of PostgreSQL, a `DECIMAL` of MySQL, or an integer. SQLite has no exact decimal, and makes a float of one in a `NUMERIC` column, so there it is kept in a `TEXT` column, by its digits |
  | `Float` | A `double precision` or a `real`, a `DOUBLE` or a `FLOAT` of MySQL, a `REAL` or a `NUMERIC` of SQLite, or an integer of at most 32 bits |
  | `Text` | Text |
  | `Bool` | A boolean |
  | `Money[eur]` | A whole number of cents, or of the smallest units of its currency |
  | `Id` | A `uuid` |
  | `Time` | A `timestamptz`, a `TIMESTAMP` of MySQL, or a whole number of milliseconds since 1970; in SQLite also its text with its zone, `2026-12-23T12:12:00+01:00`. A time kept without a zone, a `timestamp` or a `DATETIME`, is no instant, and is not read |
  | `Duration` | A whole number of milliseconds |
  | `Date` | A `date`; in SQLite, which has no kind for a day, a `TEXT` column that holds `2026-12-25` |
  | `TimeOfDay` | A `time`, of a time that a day has: a `time` of PostgreSQL may be `24:00`, and a `TIME` of MySQL a length of time, and neither is read; in SQLite, which has no kind for one, a `TIME` or a `TEXT` column that holds `09:30` |
  | `Zone` | Text, the name of one |
  | `Bytes` | A `bytea`, a `BLOB`, or a `VARBINARY` |
  | a tag | The text of its name |
  | `Option` | NULL, or the kind inside it |

  A record whose field is anything else, a list, a tuple, a map, a set, a `Zoned`, or another record, is not the kind of a row.
- A query gives at most 1000 rows; one that would give more fails, and is written with `limit`.
- A query of PostgreSQL is a `select` (or `with`), and its kind is named. The connections read only, so the database refuses a write whatever the text says, and a statement stops after 5 s. They are a pool of 10, made when the program first asks, and closed when the server stops; one the database closed while it was idle, as when it restarted, is made again, and what was asked on it asked again at once.
- A call that queries PostgreSQL waits for the rows: it is run again from its start once they are there, with every row it has read, until it ends, and it is answered then. Queries that do not read each other's rows go to the database at once, as what is asked of a model or a service does ([Asks that go together](#asks-that-go-together)). An effect that queries may write shared state after: the wait comes before its transaction, so every query comes before the first write, a write, a drop, or a call of another effect, on each way through the body, and a query after a write does not compile. While it waits the call holds no row and nothing of the queue; run again, it reads the state as it is then, and commits once, and the ids it makes and `now` are those of the run that commits. A window, `skelpy call`, `after`, and `every` run such an effect; another effect's `call`, a gate, an `else`, and the `then` of a write do not, since they could not wait for it.
- A statement is one statement: a `;` that is not inside quotes and not at its end starts another, and does not compile.
- `secret disk = sqlite("data/catalog.db")` is a database of SQLite, a file on the server's machine, and `sqlite(env("CATALOG_DB"))` reads its path from the environment. A relative path is read beside the program's log: beside the program in `dev`, beside a built server. The file is not made: its tables are its owner's. A query and a write of SQLite that take a moment, as most do, are done at once, inside the call, with no wait. Of a server, a statement that another writer of the file holds back, or that runs for more than 2 ms, is stopped and done again off the server's thread, as one of PostgreSQL is, so no other call waits for it, and so is each write after one that took more than 3 ms, as on a slow disk, until one is quick again; the call that asked waits, or its `then` runs when the write is done. The writes of a file are made in the order they were sent, either way, and a read made after a call was answered reads what that call wrote. Those that the calls of one turn of a server send to a file are made in one transaction, which waits for the disk once, and one that the file refuses is undone alone. A statement stops after 5 s. The rules of an effect that queries are the same as for PostgreSQL, so a program can move from one to the other. A `Bool` is kept as 0 or 1, a `Time` and a `Duration` as milliseconds, a `Date` as its text, `Bytes` as a `BLOB`, and an `Id` as its 16 bytes or its text. The file is opened twice: read-only for queries, so SQLite refuses a query that writes, and for writes, each in a transaction that takes the file's lock when it begins, with its key in `skelpy_done`. A file that another writer holds is waited for 5 s, then tried again as a database that cannot be reached is; so is one that cannot be opened, is full, or fails to write.
- `secret shop = mysql(env("SHOP_URL"))` is a MySQL database, read and written as PostgreSQL is, through a pool of its own for writes. A statement is written with `$1`, `$2` as for PostgreSQL, and given to MySQL with `?`, its values in the order it uses them. A read runs inside `select * from (...)`, where MySQL takes no statement that writes, and MySQL stops it after 5 s. A `Bool` is a `boolean`, kept as 0 or 1; an `Id` is given as 16 bytes, for a `binary(16)` column, and read from 16 bytes or the text of a uuid; a `Time` is read from a `TIMESTAMP`. The key's table has keys of at most 760 characters. The errors tried again are a lock waited for too long, a deadlock, too many connections, a server that is read-only or stopping, a statement stopped, and a connection lost; any other is the statement's own.
- An `Id` is given to SQLite as its 16 bytes too, and to PostgreSQL as a `uuid`.
- `connect("memory://name")` keeps its rows in memory until the server stops. Its queries answer at once and read, as a database's do, and its writes are sent by `exec`, as in tests.

### Writing to a database

A write to a database is a message, as a crossing is, and one that leaves the log: it is sent once the event that schedules it is on disk, and it runs once.

```sky fragment
effect place(shop: secret, total: Money[eur]) -> Id {
  allow anyone
  let order = Id.new()
  orders[order] <- Order { id: order, total: total, state: "placed" }
  after 0.ms shop.exec("insert into orders (id, total_cents) values ($1, $2)", order, total) key order then synced(order) else refused(order)
  order
}
effect synced(order: Id) {
  allow caller == clock
  orders[order].state <- "synced"
}
```

- `after 0.ms shop.exec("...", a, b) key k else refused(k)` names a connection the effect takes as a `secret`, a statement that is a literal, its values, a key, and the effect that runs if the database refuses it, or `else nothing`. `then` names the effect that records it was done, and may be left out. A key is what a crossing's key is: a literal, `caller`, a parameter, or a fresh `Id`. The statement does not write shared state and does not wait: the call commits, and the write is sent after.
- A value of a statement is a number, a `Text`, a `Bool`, an amount (its cents), an `Id` (a `uuid`), a `Time` or a `Duration` (its milliseconds), a `Date`, a `TimeOfDay`, a `Zone` (its name), `Bytes`, a tag (its name), or an `Option` of one (NULL when none). A `Decimal` is given as a `numeric`, a `Float` as a `double precision`, and a fixed size as a whole number. SQLite is given a `Decimal` as its digits, and so a whole number past 64 bits with a sign, a large `u64`, `i128`, or `u128`: keep each in a `TEXT` column: a write that an `INTEGER` or a `NUMERIC` one would keep as a float, which changes it, is refused, and goes to `else`. Anything else does not compile, in a write as in a query. A `personal` value is not written to a database, where `forget` could not clear it: a program writes the person's `Id`, and keeps what is personal in its state.
- It runs once. The key and the statement go into one transaction of the database, with the key in a table `skelpy_done (key, hash, done_at)` that the first write makes if it is not there. A key that is there already was done, by this server before it stopped or by another, and is not run again: `then` runs. The same key with another statement or other values is not run, and goes to `else`. The key the database keeps is the connection's name, `shop.exec|`, and the program's key. Two programs that write one database with keys that may meet, such as numbers, give their connections different names; an `Id` from `Id.new()` meets no other. A log remembers a key for a year from when its message was last sent or taken, as every message's ([the messages sent](spec/log.md#the-messages-sent)); a database keeps it in `skelpy_done` as long as the table does.
- A statement the database refuses, for a constraint, a type, or a mistake in it, goes to `else` and is not tried again; the server log says why, with the code of PostgreSQL. A database that cannot be reached, a transaction that lost a race, a server that is stopping, a statement stopped after 5 s, or a server that reads only, is tried again, after 2 s, then 4 s, up to an hour, and the server log says each time. A `then` that refuses is written in the server log, and the message is done, since the write is in the database.
- `then` and `else` are effects of the clock, `allow caller == clock`, each the event that marks the message done. Without `then`, an event of the clock says it was done. A message whose write was answered and not recorded when the server stopped is sent again when it starts, and the database's key answers it.
- A connection to PostgreSQL writes through a pool of its own, of 8, which is opened by the first write; the pool that reads stays read-only. The writes beyond 8 wait in the outbox in their order. A write is not an expression: `shop.exec(...)` alone does not compile, since what it returns would come before the database answered.
- `connect("memory://name")` takes a write as a database does, once by its key, and answers at once.
- TLS to PostgreSQL or MySQL is what the address asks with `sslmode`, in the modes of PostgreSQL's own client: `disable`, the default, speaks in clear; `allow` and `prefer` speak TLS when the server offers it; `require` speaks only TLS, with any certificate; `verify-ca` holds the server's certificate to an authority the system trusts; and `verify-full` to the name of the host too. `sslrootcert=/path/ca.pem` names the authority instead of the system's, and raises `require` to `verify-full`. `ssl-mode`, and MySQL's names of the modes, `REQUIRED` or `VERIFY_IDENTITY`, are read too; another mode fails the call, and `check --db` says so. A server that does not speak TLS to a connection that asks for it is said, `Server does not support SSL`, as a certificate not trusted is, `unable to verify the first certificate`, or `self signed certificate in certificate chain` when the server sent an authority of its own with it, or one of another host, `Hostname/IP does not match certificate's altnames`. The authority of `sslrootcert` holds MySQL as it holds PostgreSQL.

### Checking the statements

`skelpy check app.sky --db` asks each database of the program about each of its statements before the program runs, PostgreSQL, MySQL, or SQLite. The address is read from the environment, as the server reads it, so a CI job that has the database's address checks the program against it. PostgreSQL analyzes each statement without running it, in a transaction that reads only, and says the kind of each value and of each column, and whether a column of a table may be NULL. Each mistake is said where the statement is written, and the command exits 1:

- a statement the database does not take, with its code: a column or a table that is not there, a type that does not match;
- a column that the record asks for and the query does not give, or one the query gives and the record does not have;
- a column of another kind: a `numeric` read as an `Int`, a `Float` (but of SQLite, whose `NUMERIC` holds floats), or an amount, a `double precision` read as a `Decimal`, a `NUMERIC` of SQLite read as a `Decimal`, a `timestamp` without a zone or a `date` read as a `Time`, a column that is no day read as a `Date`, an enum of the database that holds a value that is not a tag of the program's enum;
- a column of a table that may be NULL, read as a field that is not an `Option`;
- a value of another kind than the database asks for, and a statement that asks for more values than it is given.

A connection whose address is not set, a file of SQLite that is not there, which a check does not make, and a database that cannot be reached are each said once, and count as a mistake, since none of their statements was checked. MySQL says the name, kind, and nullability of each column, and not the kind of each value. SQLite says less: the names of the columns, the kinds their table declares, and how many values a statement asks for.

## Models and services

A program asks a model, or a service over HTTP, as it queries a database: from an effect that waits, and may write shared state once it has asked ([design](design/outside.md)).

```sky
purpose support "Answering a person's questions about their order"

record Answer {
  id: Id
  owner: Id
  personal text of owner: Text for support
}

shared answers: List[Answer] = []
secret helper = model("memory://helper") keeps nothing
secret crm = http("memory://crm") keeps nothing

effect ask_help(helper: secret, personal question of caller: Text) for support {
  allow anyone
  let said = helper.ask("Answer in two lines: {question}") for support
  answers[caller] <- Answer { id: caller, owner: caller, text: said }
}

effect status(crm: secret) -> Text {
  allow anyone
  crm.get("/status")
}
```

- `secret helper = model("https://api.anthropic.com/v1/messages", "claude-haiku-5-5", env("HELPER_KEY"))` is a model asked through the Messages API, which Anthropic and DeepSeek speak, at that address, for that model, with the key read from the environment. `secret crm = http("https://crm.example.com/api", env("CRM_TOKEN"))` is a service, sent the key as `Authorization: Bearer`. The address is a literal of the program, `https` or `http` on this machine, without a password, `?`, or `#`, so the record of processing names who receives what is sent; the key is never in the program. `model("memory://helper")` and `http("memory://crm")` need no key and reach nothing, to try a program before it has a system to ask: a model answers the prompt it was asked, and a service keeps what is posted to a path, answers it as JSON, gives it back to a get of that path, and answers 404 to a path nothing was posted to. A test reaches no system, and says what each answers ([Tests](#tests)).
- `helper.ask(prompt)` gives the `Text` the model answers, of at most 2048 tokens. `crm.get(path)` and `crm.post(path, value)` give the `Text` of the service's answer; `post` sends the value as [JSON](#json). A path starts with `/` and stays under the service's address. What comes back is text, shown as text and never run.
- `crm.get[Order](path)`, `crm.post[Order](path, value)`, and `helper.ask[Order](prompt)` read the answer as [JSON](#json) of the kind they name, as `Json.read[Order](text)` reads a text. An answer that is not JSON, or not of the kind, fails the call with `unavailable`, and the server log says which field and what was asked for, without what the other system said. A program that is to go on asks for the `Text`, and reads it with `Json.read`.
- A call waits as a query does: it is run again from its start with the answer, and each is asked once for a run of the call. What it asks of systems that do not read each other's answers goes to them at once ([below](#asks-that-go-together)). As with a query, the effect may write shared state after: every ask comes before the first write, and an ask after a write does not compile, `effect late asks helper after it writes, and the wait comes before the transaction` ([effect-in-place](errors.md#effect-in-place)). What came back to a call is kept in its event when it has one, so with what the call writes it is at most what the effect `commits`, 64.kib when it says none, or the call fails with `unavailable` and the server log says so; the rows of a record with a person's field keep that field sealed with the person's key there, as a row written does, so `forget` clears it. A call run again with an answer is charged to the caller's quota once. It is run again with at most 32 answers, and one that asks once more fails with `busy`, once those before it have answered; a caller has at most 8 calls waiting for other systems at once, and all callers 256, and one more fails with `busy` too. A call sent again with its id while it waits is the same call: the other system is not asked twice, and the window that sent it last is answered. One that waits behind another call once it has its answers keeps them. What a call posted it posts once, whatever the state is when it is run again: the second post to a path has the answer of the second. A model asked and a path read are asked again when the other system answered 429 or 5xx, or could not be reached, twice more, after 0.5 s and 1 s, since asking again changes nothing there; a post is not, since it could be done twice, unless the service knows it by a key (`once by`, below). An answer over 1 MiB, the most any effect commits, a model or a service that does not answer in the time its secret says, a status of 400 or more after that, and a redirect, which is not followed and is not asked again, fail the call with `unavailable`, and the server log says why, without what the other system said, which may hold what it was sent. A key that is not set fails it too.
- A person's data goes to another system only by a call that says what for, after the call: `helper.ask(prompt) for support`. The purpose is one the effect says, and one of every field what is sent was made from, through every `let` and `pure`; a row sent whole is all of its person's fields. A call that sends nothing of a person's says no purpose. A query of a database is such a call too, `shop.one[Row]("select ... where email = $1", email) for support`; it only reads what it is sent.
- `forget` reaches every copy of a person's data, so a model or a service is sent a person's data only when the program says what becomes of it there, after its address. `keeps nothing` is the program's word that the system keeps nothing of what it is sent, which the record of processing says as such. `forget "/people/{id}"`, for a service, is the path where it deletes a person, the person's Id in its hole: when a person is forgotten, the server sends a `DELETE` there, once the forget is on disk, as a write to a database is sent, and asks again, longer each time, until the service answers it did, or that the person is not there (404). Until then the person is not forgotten, a window that asks says so, and `skelpy forget`, which waits five seconds for the services, says `forgotten here` and names the one that has not answered. What is still to be asked is in the log, so a server that opens it after a stop goes on asking. A model forgets nothing on request, so only `keeps nothing` is said of one.
- **What the clock runs is not lost.** A job of `after`, a message, or a run of `every` whose database, model, or service does not answer for now, since its key or its address is not set, it cannot be reached, it is late, or it answers 429 or 5xx, runs again from its start after 2 s, then 4 s, twice as long each time up to an hour, for as long as it takes, and at once when the server starts again; the server log says each time, `ship could not run (unavailable), and runs again in 2 s`. A run of `every` does while that is before the next. What the other system refuses, a status of 400 or more but these, fails it as `reject` does: a job is done, a message goes to its `else`. As many of the clock's calls ask one model or service at once as 32, one database 8, and all of them 128; the others begin as those end, in the order they are due, and hold no call of a window. One that finds what it locks held waits for it, as long as it takes.
- **A post is done once** when its service knows it by a key: `secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing once by "Idempotency-Key"` names the header of HTTP the service reads the key from, as most that take payments do. Each post then carries one, 32 hex digits, the same when it is sent again, by the call, the job, or the message that posts it, also after a restart, and of no other post; so it is asked again as a path read is, and a job whose answer was lost runs again. Without it, what the clock runs is not run again once it posted something that may have been done: it is refused, a message goes to its `else`, and the server log says why, `since what it posted may be posted twice`. A server that stops after a post is answered and before the call commits posts it again when it starts, which only the key tells the service: say `once by` of every service that has one. A stand-in, `http("memory://...")`, reads no key.
- A model or a service is waited for as long as its secret says after its address, and after `keeps nothing` or its forget path when it says one, `secret helper = model(...) keeps nothing waits 2.min`: a model up to 5.min, a minute when it says none, and a service up to 1.min, ten seconds when it says none. A number out of its range does not compile ([bound](errors.md#bound)); `skelpy map` says how long each is waited for, and the security report the longest.
- What a model answers about a person's data is that person's: the answer of a call is personal when what it was sent is, and is filed under its person as any personal value is, by the effect that asked, as `ask_help` above, or by an effect whose parameter is `personal ... of` that person. A `let` made from one person's values, as `said` above, is that person's.
- `skelpy map` lists what each effect sends to each system and what for, and its guarantees say which fields reach which system; `skelpy processing` names each system a purpose sends to, by which effect.

### Asks that go together

```sky
secret station = http("https://weather.example.com", env("STATION_KEY")) keeps nothing
secret probe = http("https://probe.example.com", env("PROBE_KEY")) keeps nothing
secret valve = http("https://valve.example.com", env("VALVE_KEY")) keeps nothing once by "Idempotency-Key"

shared watered = 0
shared soils = ""

effect tend(station: secret, probe: secret, valve: secret, bed: Text) locks watered {
  allow anyone
  let rain = station.get("/rain")
  let soil = probe.get("/soil/{bed}")
  if rain == "none" and soil == "dry" {
    let said = valve.post("/open", bed)
    watered <- watered + 1
  }
}

effect survey(probe: secret, beds: List[Text]) locks soils {
  allow anyone
  let read = beds.map(|bed| probe.get("/soil/{bed}"))
  soils <- read.join(" ")
}
```

What a call asks of other systems goes to them together when one ask does not read what another answers, so `tend` waits for the station and the probe as long as the slower of the two takes, and not one after the other ([design](design/outside.md#asks-that-go-together)). Nothing is written to say so, and the call gives what it gave asked one after another.

- **Lines.** An ask whose answer is not there goes, and the lines after it go on for what else the call asks. A `let` made from an answer still to come waits for it, and does not hold what comes after; the first line that chooses by one, an `if`, a `for`, a `?`, or a `return`, waits for it with everything after it, and so does the first that writes, sends, or calls. So the valve of `tend` is asked once the station and the probe have answered.
- **A list.** `beds.map(|bed| probe.get("/soil/{bed}"))` asks for every bed at once, and so do `filter`, `filter_map`, and `flat_map`, with the values it makes of each one, and what counts, totals, sorts, or groups what they give, when the function that asks is written there. A chain that may end before its last value, `find`, `any`, `all`, `first`, `fold`, `try_map`, or a `take`, `take_while`, `skip`, `enumerate`, or `zip` after the ask, asks one value at a time, since it asks nothing past the value it ends at.
- **A post goes alone.** It goes once everything asked before it has answered, and nothing after it is asked until it has: a call that a line before it stops posts nothing.
- **A person's data waits for the lines before it.** What is asked `for` a purpose goes once every line before its own has its answers, so none leaves for a call that a line before stops; the values of one line, as those of a `map`, go together.
- **A read may be asked for nothing.** What only reads, and sends nothing of a person's, goes as it is met, also when a system asked before it then fails the call. A line that must not be asked early reads what it waits for: `if plan.paid { helper.ask(...) }` asks the model once the plan is known.
- **The call ends as before.** It is run again as each answer comes, and fails, rejects, or gives by the first of its lines that does, whichever system answered first; what is still on its way for a call that ended is dropped when it comes. A message is taken again once everything its call asked has answered.
- **At most 8 at once.** A call has at most 8 asks with other systems at a time, and the next goes as one is answered; all the calls together have 128 while one of them has more than one, and past that a call that begins to wait asks one at a time.
- **`skelpy test --simulate` answers them in any order,** and says each in the steps of a test that breaks: `tend as anna asks station`, `tend as anna asks probe`, `probe answers tend as anna`.

## Modules

A program can be many files. The file given to `skelpy dev`, `test`, `check`, or `build` is the program's entry; each `.sky` file it imports, directly or through others, is a module of it. The design is in [modules](design/modules.md).

```sky fragment
import orders                                   // orders.place(3), orders.Order, go orders.Detail(id)
import orders as o                              // o.place(3)
import billing.invoices { Invoice, issue as bill }
export import billing.invoices { Invoice }      // in billing.sky: gives Invoice again
```

- A module's name is its path from the entry's folder, with `.` for `/`: `billing/invoices.sky` is `billing.invoices`. The file's name is in lower case, as the import writes it. There are no relative paths.
- `import m` reaches the exports of `m` through its last part, `m.name`, a flow a screen walks too, `for course in catalog.all_courses key course.id`; `as` names it otherwise. `import m { a, b as c }` brings those names into the file. A name brought in that is already a name of the file does not compile.
- A declaration is private to its file unless it is written with `export`. Any declaration with a name can be exported. A `relation` is exported and imported as well. `export import m { ... }` gives those names again, so a file beside a folder, `billing.sky` beside `billing/`, can be the front of the folder.
- A module under a folder named `internal` is imported only from the folder that holds `internal`, and from below it.
- Only the effects of a module write or drop the rows of a `shared` it declares. Another file reads it if it is exported, and changes it by calling an exported effect.
- Modules do not import each other in a cycle; the error names the cycle. Two modules that answer each other do it with `then`: the one that asks names what runs when the other took the message, and the other imports nothing of it (see [Crossing](#crossing)). A module does not import the entry. An import, or a name in an import, that the file does not use does not compile. A module that does something by being there, one that declares a `shared`, an effect, an `every`, a gate, an invariant, or an `implement`, is imported for that alone, `import reminders`.
- A mistake is reported in its file, `orders.sky:12:3`, and every mistake of every file together.
- What a module declares is named in the program by the module and the name: the effect `place` of `orders.sky` is `orders.place` in the log, in `skelpy call`, and in a window. What the entry declares keeps its name alone, so a program of one file is as it was.
- `was` names what the log knew when a `shared`, a `replica`, a record, an enum, or an effect moved to another file or was renamed: `export shared orders: List[Order] = [] was orders`, `replica listing of products = [] was catalog`, `export record Order was Order { ... }`, `export effect place(qty: Int) was buy { ... }`, `export enum Status was Status { Open, Paid }`, whose tags the log held as the old module's. The log is not rewritten: each time it is read, what it holds under the old name, events, rows, kinds of records, jobs waiting, and messages, is read under the new one, and what is written after uses the new name. A program that is served takes the rename when it reloads. A name in `was` is not a name of the program now, is given by one declaration, and is not the declaration's own; several are written with commas.
- `retired` names what the log knew and the program gave up on purpose, as the log names it: a stored name, `retired orders`, or a record that a name it still has holds rows of, `retired Order`; several are written with commas. The records of the rows go with the name. What the log holds under it is read by nothing, and its history stays in the log. A retired name is not a name of the program now, nor one a `was` reads, and is said once.
- `was` on a `secret`, a `gate`, and a `screen`: `secret store = postgres(env("SHOP_URL")) was shop`, `gate payments secret hook key event: Text was stripe { ... }`, `screen Start was Home { ... }`. A connection renamed keeps the writes waiting in the outbox, which go to it under its new name; each keeps the key it was sent with, `shop.exec|...`, since the database holds that key, and writes sent after the rename use the new one. A gate renamed keeps its identity, which a person's `allow` and the log hold, and the messages it took, so one sent again is not run again. A screen renamed keeps the windows that were on it when the server reloads. A message waiting for an effect that was renamed goes to it under its new name, and one it already took is not taken again.
- `skelpy move shop.sky orders.place billing` moves a declaration to another module, and `skelpy move shop.sky Order,orders,place orders` several of one file together. The file it goes to is made if it is not there. Every file that names what moved is rewritten: an import of its names takes them from the new module, a name reached through the old module, `shop.tax`, is reached through the new one, an import left with nothing is taken away, and the file it left imports what it still uses. What moved gets `export` when another file names it, and `was` with its old name when the log or a window holds it. What it names of the file it left is imported there, and must be exported; what that file imported for it, or used of a package, comes with it. Nothing is written unless the program as it would be compiles with its tests; otherwise the command says each mistake and exits 1. State and the effects that write it move together, since only a module's own effects write its state; and two declarations that name each other move together, as two files do not import each other: the command says which. A front that gave the name again, `export import`, gives it from its new module, and so does the front of a package that declared it. A file that nothing is left in is taken away. A module moves whole by its name, `skelpy move shop.sky seats rooms`, with its tests, its rules, and its jobs of `every`, which have no name to move by; when what moved works though no file names it, an effect that a window calls, the program's file imports it where it is now. Each file keeps its byte order mark and its line endings. It does not rename: a new name is written with `was`.
- An enum's tags are named by its module too, so two files may have a tag `Open` each. A file reaches another's as `orders.Open`, or `orders.Status.Open`, also in a test of its kind, `is orders.Open`, or brings it with its enum, `import orders { Status }`; brought next to another `Open`, it is `Status.Open`. A window shows a tag as its own name, `Open`, and the log writes it by its module, `orders.Open`, and not by its enum. So a tag of another enum named the same later changes nothing of what the log holds, and an enum that moves with `was` does not leave in its module another with a tag of a name they share.
- `use` brings a package in any file, in the forms of `import`; see [Files](#files).
- `skelpy graph` prints each file of a program and what it imports.
- A test file beside a module, `orders.test.sky` beside `orders.sky` (or beside the entry, or a file of a package), holds tests, benches, the pures they use, and what it brings with `import` and `use`. `skelpy test` reads it as part of that module, so its tests see the module's private names; it is not part of the program that runs, and not a program of its own. `skelpy test --only orders` runs the tests of that module alone, and those whose name says the word.
- `skelpy dev` runs the program as its files are written: within a third of a second of a change of what any of them holds, `sky.json`, a view's files, a package read by its path, and `app.css` among them, and not when a file is only written again as it was, the new program takes the place of the one that runs, in the same process, on the same log, as a new version does ([an update](#an-update)), and each window is drawn anew with what it held where it was. A mistake is said on the terminal and over the page of every window, with its line, until it is mended, and the program before goes on meanwhile; an import that nothing uses yet is said on the terminal alone, and the program runs with it. The log is opened by the new program as a server that starts opens it: a change it is not read with, as a record whose fields changed with no `migrate`, is refused so, the log untouched and the program before going on; one that comes with its `migrate` runs it then, once, and a program from before it does not open the log again. The log stays this process's between the two programs. A call that waits for another system, of a window, of the operator, of a gate, or of the clock, goes on in the new program: it is run again from its start with the answers it has, as it is when they come, so what it asked is not asked twice, unless the program now says that system otherwise, or asks something else; and one whose effect the new program no longer has, or that no longer takes what it was given, fails with `unavailable`. A node of a cluster is not reloaded. `skelpy build` carries every file. `skelpy test` on a folder runs each program in it once, and not its modules as programs of their own.

## Views

A screen or a component may be a `.skyview` file, as a Vue file is: `<skelpy setup>` holds its Skelpy, and `<template>` its markup, HTML with holes that any CSS styles, Tailwind included. The design, with what comes next, is in [views](design/views.md). The window draws a view's elements as they are written, with nothing of Skelpy's around them, a space between two elements of a line as one, and each space of a `<pre>`, and changes only what differs at each paint: an element in the same place, or in the row of the same key, is the same element, so the focus and what is being typed stay.

```html
<!-- ui/Card.skyview -->
<skelpy setup>
  props(title: Text, on_close: Action)
  own open = false
</skelpy>

<template>
  <article class="rounded-xl border p-4">
    <h3 @click="open = not open">{title}</h3>
    <div s-if="open"><slot>nothing more</slot></div>
    <button @click="on_close">Close</button>
  </article>
</template>
```

```html
<!-- Home.skyview -->
<skelpy setup screen>
  import app
  import ui.Card
  local name = ""
</skelpy>

<template>
  <main>
    <Card s-for="b in app.all key b.id" :title="b.name" @close="name = ''" class="mb-2">{b.seats} seats</Card>
  </main>
</template>
```

- A program with views is a folder with a `sky.json`. Its views are every `.skyview` under the folder, but in `packages/`, `dist/`, `node_modules/`, a folder whose name starts with a dot, and a folder of another program, one with a `sky.json` of its own. A `.skyview` in a folder without a `sky.json` does not compile.
- A page that shows a view is the program's to style, and the note of what each patch cost shows only under `--slow`.
- Under `skelpy dev` each patch says its cause, which the page writes in the browser's console, `skelpy: buy, called by another person: stock 6 -> 5; flows mine`, and in the note under `--slow`: the effect, who called it, the window itself as `you`, the clock, the operator, a gate by name, or `another person`, never who; each value of the server the window reads, from what it was to what it is, as the window may see it; and the flows that changed. A built server says no cause.

### The setup of a view

- A view is named by its file, which starts with a capital letter: `ui/Card.skyview` is `Card`, and `Home.skyview` the screen `Home`, at `/Home`. Two views of one name do not compile, nor a view named as a declaration of the entry. `<skelpy setup screen>` makes a screen, `<skelpy setup screen home>` the one at `/`; without one, the first screen of the entry is, or else the first screen of the views in the order of their paths.
- The setup of a component holds `props(...)`, `own` values, `derived` values, `pure`s, and `import`s; a screen's holds `params(...)`, `allow`, `local`, `presence`, `own`, `derived`, `pure`s, `import`s, and `was` with the names it had, `was Home`, so a window open on one of them stays on it when its file is renamed. Anything else is a module's, and does not compile there.
- `derived left = 20 - all.count()` names a value worked out from what it reads, as Vue's `computed` is: each read of `left` in the template is its expression, so it follows what it reads and keeps its marks, a person's or a copy that may be old, and a count of a flow in it is a total the server works out. A derived value may read the ones before it. It is read only: an action that sets it, or an input bound to it, does not compile, and its name is its own, as every name of the setup: a page or a component may name a prop, a `local`, or a row as the program's file names a value, `limit` beside `app.limit`, and each is what it says. A view's screen does not write `sees`: it sees the views of the flows its template reads, in a `for`, a total, or a name, since the template says what it reads and a view's `allow` says who may read it.
- A `local` and a `presence` start on the server when a window comes to the screen, from what that window may read by then: the arguments of the screen, `caller`, a shared value that is no collection, a pure of them, and the ones before it, `local note = ""`, `local seats = room.free`. A value of another person is sealed in it, as everywhere on the page. From then on it is the window's, and does not follow what it started from, which is what a `derived` is for. The server is told a `presence` as it changes, and a `local` that it reads, for the arguments of a flow, a total, the language of the texts, or the dialog that `back` closes; what is typed in any other goes only where a call takes it, and `skelpy surface` says which is which. It does not start from the rows of a flow, nor from what only the device knows, `offline` or `pending book` ([window-start](errors.md#window-start)); an `own` value, which starts in the window, does.
- An effect sends a window to a view's screen by its name, `tell go Detail`, without an import: the data says where a window goes, not how it is drawn.
- A view imports a module as a module does, the entry by the name `main` gives it in `sky.json`, and another view by its file, `import ui.Card`, used as `<Card>`, or `import ui.Card as Panel`. The views of one folder see each other without an import. A tag that names no view the file imports or its folder holds does not compile, and a `.sky` file does not import a view.
- A view imports the files of its page, each by its path from the program's folder: `asset logo = "img/logo.svg"` makes `logo` a `Text`, the file's address, `/assets/logo.3f2a9c0b1d4e.svg`, with a hash of its bytes in it; `style "home.css"` and `font "fonts/Inter.woff2"` are loaded by the page, the stylesheets after `app.css` in the order of the views' paths, the fonts first. A path outside the folder, an address on the network, a file that is not there or is larger than 8 MiB, a `style` that is not `.css`, and a `font` that is not `.woff2`, `.woff`, `.ttf`, or `.otf` do not compile. The server gives a file at its address only while the file has the bytes of its hash, which the browser keeps a year, and opened on its own a file runs nothing. `skelpy dev` takes one that changes at once, and `skelpy build` carries them; a built server sends one that packs smaller, a stylesheet, a drawing of SVG, a font that is not WOFF, compressed.
- A widget is code that Skelpy does not write, a chart, a map, or an editor, in a file of JavaScript of the program: `import widget Chart from "widgets/chart.js" { points: List[Point]  title: Option[Text]  on pick(day: Int) }` in a view's setup says its props, each a line `name: Kind`, and its events, each a line `on name(...)` whose parameters are of any kind that [JSON](#json) is read as. It is used as a tag, `<Chart :points="all_points" @pick="note(day)" class="chart" />`: each prop that is not an `Option` is given, of its kind, an event's action reads the names its parameters give, and the attributes are those of the frame it runs in, `class`, `style`, `id`, `title`, `role`, `aria-*`, and `data-*`; it is given nothing inside it, which it draws itself. The file exports a function, `export default function chart(root, props, emit)`, which draws into `root` with `props` as JSON, another person's value as `null`; gives an event with `emit("pick", 7)`, each value as its props give one of that kind, so a `Date` of JavaScript is a `Time`; and may return `{ update(props) }`, which is called with the props each time they change. It runs in an `<iframe sandbox="allow-scripts">` whose origin is no one's, under a policy that lets it load nothing and reach no address: it reads nothing of the page, its cookies, or its storage, and reaches no server. An event that is not its own, or whose values are not of their kinds, does nothing, and the console says so; the action of one that is runs as a button's does, and the server checks the call it makes as it checks a click's. The frame is as high as what the widget draws, and as wide as where it is. `skelpy map` says which screens run a widget, and by which file.
- `texts "i18n/it.json", "i18n/en.json"` gives a view the texts of each language: each file a map of keys to texts, named by its language, with holes, `{ "booked": "{count} tables booked by {who}" }`. The view reads one as `t.title`, or `t.booked(n, who)` with an argument for each hole in the order the first file writes them, each a value a hole can show; a text inside a template expression may be written between single quotes. Every key is in every file, with the same holes; a key or a hole that is not there does not compile (`skelpy explain view-texts`). A text that counts something is written in each form its language counts in, with the hole whose number chooses it: `"booked": { "by": "count", "one": "{count} table", "other": "{count} tables" }` in English, and `one`, `few`, `many`, and `other` in Polish, by the rules of the Unicode CLDR, which know the languages by their tags; the view reads it as any other, `t.booked(n)`, and a form the language counts whole numbers in, up to two hundred, that is missing does not compile, nor one it has not. A form of fractions or of millions alone, `many` in Italian, may be written, and is `other` when it is not. A window is sent the texts of one language only: the `local language` of its screen when it has one that says a language, else the first its browser prefers that a file gives, by its tag or its first part, `it` for `it-CH`, else the first file's; and again when that changes. A `local language = ""` starts as nothing chosen, and then holds the language that is in use, so a `<select s-model="language">` shows it, and changes it. Numbers, amounts, and days are shown as the program shows them, in every language ([limits](limits.md)). A brace in a text is a hole's.
- An icon is an `.svg` of the program, imported by its file as a view is, `import icons.Trash`, and used as a component with no props, `<Trash class="h-4 w-4" />`, whose attributes fall through to its `<svg>`. It is read as a template is, after an `<?xml ...?>`, a doctype, and comments: one `<svg>`, with no `<script>`, `<style>`, attribute `on...`, address that is code, or animation that sets an address. A template may hold `<svg>` too; its elements are drawn as SVG, and its attributes keep their case, `viewBox`.

### The template of a view

- `{expr}` is a hole in a text or an attribute, shown as text and never as markup. `:name="expr"` is an attribute whose value is the expression; `class` and `:class` are one class, as `style` and `:style` are. A text inside an attribute is written between single quotes, `'tea'`, and a pattern too, `r'\d+'`, and a character by its HTML name, `&amp;`, `&lt;`, `&lbrace;`, or its number.
- `@click`, `@submit`, `@input`, `@change`, `@enter`, and `@cancel`, Escape on a `<dialog>`, take an action: an effect called, `go Screen(...)`, `back`, `name = expr` on a `local` or an `own` value, or the name of an action a component was given, `on_close`, alone: it takes no value, and the page that gives it says what is done and with what. `when` after it is a `Bool` without which the event does nothing: `@enter="join(address) when has_at(address)"`.
- A `<dialog>` is shown as the page's dialog when it comes, the rest of the page out of reach and the focus in it, which Tab keeps inside it, and gives the focus back to what had it when it goes; Escape runs its `@cancel` and closes it only if the template stops showing it.
- `s-if`, `s-else-if`, and `s-else` on elements side by side are one condition. `s-for="b in flow key b.id"` repeats an element for each row of a flow, and `s-for="Booking { id, seats } in flow key id"` names the fields of each ([Shapes](#shapes)). It walks a list the window has, too: a list that is a field of a row, `s-for="tag in b.tags"`, or a `local`, and any list a value gives, `s-for="n in 0..5"`, `s-for="e in prices.entries()"` of a shared map, `s-for="tag in b.labels.list()"` of a set. `s-model="name"` binds an input, a textarea, or a select to a `local` or `own` value, or to a field of a record it holds, `s-model="draft.item"`, so a form of ten inputs is one value, given to its effect as one. What it is bound to is a `Text`, a number of any kind, an amount, a `Date`, a `TimeOfDay`, a `Duration`, a `Zone`, a `Bool`, an `Id`, a tag of an enum, or an `Option` of one: `local seats = 1` is an `Int`, `local rate = 0.22` a `Decimal`, `local mask = u8.of(1)` a `u8`, `local due = Date.of(2026, 12, 25)` a `Date`, which `<input type="date" s-model="due" />` shows and sets by the browser's calendar, `local opens: TimeOfDay = "09:30"` a `TimeOfDay`, of an `<input type="time">`, and `local length = 30.min` a `Duration`, typed by its units, `1h 30min`. An input whose `type` gives another kind, a time where a `Date` is held, does not compile. An amount, `local price = 0 eur`, is typed without its currency, `12.5`, with no more digits after the point than the currency has, and shown as `12.50`; with `type="number" step="0.01"` a browser takes the comma of its language too. An empty control gives `none` to an `Option`, which is how a choice not made yet is held, `local customer: Option[Id] = none`; a personal field is bound by no control, as what is typed is the window's and an effect takes it as a person's. A checkbox holds a `Bool`, ticked or not. A radio, `<input type="radio" value="Small" s-model="size" />`, and a select choose a value by the `value` they are given, or by an option's text: a tag by its own name, a row by its `Id`, `<option s-for="one in people key one.id" :value="one.id">{one.name}</option>`, and a choice that is no value of the kind does not compile, but the empty one, which stands for none yet; the radios bound to one value are one group, which the arrows go through. A control shows its value from the first paint and each time the program changes it, also while it has the focus: what a person is typing is theirs until then. A `<select multiple>` and an input of a file are not bound. `s-live="300.ms"` makes its `@input` wait, and it reads the window's values as they are when it runs. What a window sets is shown at once, and is the window's until the server has it: a patch that crosses a key typed since says the value before it, and the window keeps its own, so an `@input` always sends what the input holds. An `@input` call names its input, and one that a newer key of the same input overtakes before it commits appends nothing; a window that closes commits the last one it made. `s-scroll="flow"` makes an element the window of a flow, and `s-form` clears its inputs when a call of its buttons commits. `tell focus "draft.item"` names a control as `s-model` does.
- A component is used by its tag: `:title="..."` gives a prop, `title="..."` gives it a text, `@close="..."` gives the prop `on_close` an action, and what is between its tags goes to its `<slot>`, or to `<slot name="actions">` from `<template #actions>`. What it is given is of the kind of its prop, and a prop of the kind `Option[T]` that it is not given is `none`. `class`, `style`, `id`, `title`, `role`, `aria-*`, and `data-*` that it does not take as props fall through to its root: `class` and `style` are added to the root's, any other takes the place of the root's. A component reads its props, its `own` values, and the program's declarations, and nothing of the screen it is used in.
- The states of a window are names a view reads in any expression, an attribute or a hole as well as an `s-if`: `pending book`, true while this window's call of `book` is on its way; `refusal book`, why its last call was refused; both of any call of the effect, or, with what a call was given first, of those alone, `pending book(seat.id)` and `refusal book(seat.id)`, so each row of a list says what became of its own button; `forgotten caller`, the person at the window forgotten; and `offline`, true while the window has lost the server and shows what it was last sent. `<button :aria-busy="pending book">`, `<p s-if="refusal book is some(why)" role="alert">{why}</p>`, and `<div s-if="offline">` are all a view writes for them. A view does not give `offline` another meaning with a name of its own. A call that ends badly is never silent: when the page on the screen reads no `refusal` of its effect, the window says why itself, over the foot of the page, until the person presses it, calls again, or goes elsewhere, and so it does when a page is not open to the person. Of an effect that gives a `Result[Int, Reason]`, `refusal store` is the `err` it gave, an `Option[Reason]`, which the page says in its own words and in each language, `{match why { NoShelf -> t.gone, Full(free) -> t.only(free) }}`; a page that calls it and says it nowhere, or says one reason and leaves out another, does not compile ([unsaid-refusal](errors.md#unsaid-refusal)), but for an `err` that is a `Text`, and what else refuses its call, a `reject` or a failure, the window says. What a program says, `reject "sold out"`, is said as it is. A failure is said as a sentence, by the window and by `refusal` alike, `Busy right now. Try again in a moment.`, and never as the word a test reads, `busy`; it is in the language of the page, which `sky.json` or the texts of the window say, when that is English, Italian, French, German, Spanish, Portuguese, or Dutch, and in English when it is another.
- `own open = false` is a value of one instance of a component, or of a screen, on the device: its actions set it, its template reads it, and the server never receives it. Each place a component is used has its own, and each row of an `s-for` by its key; an instance that goes, as when its `s-if` becomes false, starts at its value when it comes again.
- A control the data says the state of, `<input type="checkbox" :checked="task.done" @change="toggle(task.id)" />`, shows what the data says, also after a person changed it: a tick stays while its call is on its way, and is taken back when the call is refused. An attribute bound to a `Bool` is set when it is true and taken away when it is false, `none` takes it away, and an address bound to a value whose scheme is not `http`, `https`, or `mailto` is not set. An attribute of ARIA bound to a `Bool` says `true` or `false`. A `<form>` is never sent by the browser: its `@submit` is its action. An input bound to a number, an amount, a `Date`, or a `Duration` that does not hold one of its kind has `aria-invalid="true"` and keeps nothing, and the browser says so in the language of the page when a call needs it, and so has one of more than the 64 KiB a window keeps in a `local`; its `@enter`, `@change`, and `@input` do nothing meanwhile, and a call made inside an element with `s-form` while one of its inputs is so is not sent, nor is an action elsewhere that reads the value of one that is so, and that input takes the focus. An element with `s-scroll` is reached by the keyboard, and the arrows, Page Up and Down, Home, and End move its flow's window by its rows, as the wheel and a drag do, which leave the page to move once the rows are at their end; a press on a button, an input, or a link in it is that control's. A window of a flow `from end` that was not moved, or was moved past the last row, goes on showing the last.
- A template holds one element at its root. `<script>`, `<style>`, `<iframe>`, an attribute `on...` or `v-...`, and an address in `href`, `src`, or `action` whose scheme is not `http`, `https`, or `mailto` do not compile (`skelpy explain view-markup`).

### What every person can reach

- The page of a screen is named by the `<title>` its template holds, `<title>{room.name}, rooms</title>`, wherever it stands and in whichever component, which follows what it reads; or else by the text of its first `<h1>`; and before the first paint, or with neither, by the `name` in `sky.json`. Its language, which a screen reader reads it in, is that of the texts the window is sent, and else the `"language": "it"` that `sky.json` says.
- A component is checked with the kinds its props say also when no screen draws it, as in a package that is published.
- What a screen reader says has to be there: an input bound by `s-model` has a label, a `<label>` around it, one whose `for` names its `id`, or an `aria-label`; a button has a text or an `aria-label`; an `<img>` has an `alt` (`skelpy explain screen-reader`).
- What the keyboard reaches has to be there too: `@click` is on an element Tab reaches and Enter presses, a `<button>`, an `<a>` with an `href`, an input, a `<select>`, a `<textarea>`, or a `<summary>`, and a `<div>` or a `<li>` with `@click` does not compile; a `tabindex` above 0 does not either, since the order Tab goes in is the page's (`skelpy explain keyboard`).
- A window that comes to another screen, by `go`, `back`, a link, or the browser's history, puts the focus on the screen's first `<h1>`, or else its first `<h2>` or `<main>`, or the screen, as a page that loads does, so a screen reader says where it is and Tab goes on from there; a `tell focus` in the same call puts it where it says, and a `<dialog>` that opened keeps it.
- Under `skelpy dev`, the window checks its page as the browser draws it, once it has been still for 0.4 s: each text against what is behind it, by the contrast WCAG AA asks, 4.5 to 1, or 3 to 1 for a text of 24 px or of 18.66 px and bold; and, when the keyboard gives an element the focus, that it looks other than it did without it. What fails is written in the server's log, once each, as `access: Home: <p.faint> in main: its text has a contrast of 2.32 to 1 with what is behind it, and WCAG AA asks 4.5 to 1`, and in the browser's console; it names the element and where it is, and never what the page showed, which may be a person's. A color of any space, `oklch(...)`, is read as the browser shows it. A disabled control, and a text over a picture or a gradient, are not checked. A built server checks nothing.

## Files

| File | Role |
| --- | --- |
| `*.sky` | A program, or a package |
| `*.sky.log` | The append-only log. Not source |
| `sky.json` | The manifest of a program or a package. JSON |
| `sky.lock.json` | The hash of an installed package, and where it came from: a URL, or a folder written from the program's folder, so the lock serves every checkout. Paths use `/` |
| `app.css` | A stylesheet next to the program. The compiler does not parse it |

A package is source for both sides. `skelpy add` copies it and records the hash. Installing a package does not run it.

A package required by its path, `"require": { "common": { "path": "../common" } }` in the program's `sky.json`, is read where it is, from a folder beside the program's written with `/`. It has no lock and no hash, since it is the program's own code, as its files are: two programs of one repository share it without publishing it. `skelpy dev` runs it as it is written, and `skelpy build` carries it under `packages/`.

`sky.json` is checked whole before any of it is used. `name` is a package name: lower-case letters, digits, and `_` in segments joined by dots, as in `shop.price`, whose first segment is not a name Windows keeps for a device (`con`, `nul`, `com1`). `version` is `major.minor.patch`. `files` lists 1 to 64 names, each a `.sky` or a `.skyview` file beside the manifest, and without it the package is every such file beside it, or `lib.sky` alone when it is fetched by a URL, which cannot be listed; a file of tests, `rounding.test.sky`, is run where the package is written and is none of it; two names that differ only in case, and a name Windows keeps for a device such as `con.sky`, are refused; `style` is one `.css` file beside it. `require` lists the packages it uses, each at a version, `"require": { "money": "1.2.0" }`, and never by a path; `internal` lists its own files (below). A package's manifest has no other field. A name with a path in it is refused, from a folder and from the network, so a package cannot write outside `packages/`. A file may be at most 1 MiB and a manifest 64 KiB, counted as they arrive.

`skelpy add` takes a folder, which is a path that starts with `.`, `/`, or a drive, or a folder that is there; a URL; or the name of a package in `SKELPY_REGISTRY`, a folder or a URL, `shop`, or `shop@1.2.0` for one version of it. A registry keeps each version of a package in a folder of its own, `shop/1.2.0`, and which it has in `shop/versions.json`, so it is a folder of files, or the same folder served at a URL; a package it keeps in one version may be in `shop` itself. A name is the newest version there, and what a package requires the newest that keeps its promise. A package is fetched over `https`, and over `http` only from this machine; a redirect is followed only to such an address, twenty at most, and a file that does not come in a minute fails the fetch. Before it writes anything, `add` compiles the package as a program will use it, its components too, refuses one that declares state, a screen, a secret, a flow, a gate, or a schedule, and makes the new `sky.json` and `sky.lock.json`. Then it writes the folder, the manifest, and the lock, each whole; if one of them fails, what was there is put back. A version in the lock is a promise: the same version with other files is refused, and new files need a new version. A package may move to another major, and `add` says what it was, and each thing the package promised that is another now.

The hash covers the manifest and every file of the package. A `.sky` file is read without a byte order mark and with `\n` line endings, so a file saved on Windows is the same package. A lock written by 0.2.0 has no `format` and is read as it was written; the next `add` rewrites it.

A package is made of modules, as a program is. Its front is `lib.sky`, or its one file, and is the module named as the package; each other file beside its `sky.json` is a module of it, `shop.rounding` for `rounding.sky`, which the package's own files import as `import rounding`. Its files do not import its front or each other in a cycle. `use` takes the same forms as `import`: `use shop { base as unit }` brings names of the front into one file, `use shop` and `use shop as s` reach them as `shop.base` and `s.base`, `use shop.rounding` reaches a module of the package, and `use shop.ui {}` takes a package for its style alone. A `use` or a name in it that the file does not use does not compile. What a package declares is named by the package, `shop.base`, so a private pure of a package serves its exports and does not meet a name of the program. A log written by 0.3, where the program took an effect or a record of a package under the name it used, is read under the package's name. A package exports a record, an enum, an interface, a view, a message, a pure, an effect, or a component, and its front gives again what another of its files exports, `export import tax { rate }`. A component of a package is a `.skyview` beside its manifest, `PriceTag.skyview`, which a view of the program takes with `use shop.PriceTag`, or `use shop.PriceTag as Tag` beside one of its own of that name, and which is named by its package, `shop.PriceTag`; the package's views import its files and each other by their names. It takes its look from the package's `style`, so it holds no `asset`, `style`, `font`, or `texts`, and a package has no screen. A component written with nodes in a package's `.sky` does not compile. Its manifest may list files as `internal`, `"internal": ["tax.sky"]`: the package's own files import them, and a program does not `use` them; `skelpy publish` does not sign what they export, so a change to them is a change to the package's promise only where a program meets it through another file. A package's files are beside its manifest and never in a folder, so this is how a package says what a program keeps under `internal/`. A mistake in a package is reported in its file, `packages/shop/lib.sky:2:3`. The style of a package is served only to a program that uses it, as it was when its hash was checked.

A package uses another as a program does, with `use money { euros }` in its files, and only what its manifest requires, which `skelpy add ../money`, run in its folder, writes there. `skelpy add shop` installs what shop requires too, from the registry by name, in `packages/` and in `sky.lock.json`, and not in the program's `sky.json`: the program uses what it asked for, and a package that is there only because another requires it is not the program's to use until it adds it. A requirement keeps its promise with a version of the same major that is not older, `1.2.0` for `1.0.0`; below 1.0.0 the minor must be the same too. The lock holds one version of each package: a package that requires another major of one the program has is refused, and says so. Packages do not require each other in a cycle.

`skelpy install` puts back in `packages/` every package of `sky.lock.json`, so a checkout need not hold `packages/`. Each is read from where the lock says it came from, or from the registry, at the version of the lock, when that place is gone, and is refused unless its files match the lock's hash; a folder that already matches is kept. Every package is read and checked before any folder is written.

`skelpy publish` compiles the package, with what it requires as `skelpy add` installed it in the package's folder, refuses one that does not compile, and writes what the package promises to `sky.published.json`: the signature of each export of its front and of every file a program may `use`, `rounding.round`; of each record and enum that these are written with, exported or not, as a program has values of it; and of how a kind has an interface, where a program has both, whichever file says it. A patch changes none, a minor adds, and anything else is a major: a pure more in an interface, a field more in a record, or a kind asked for more. A minor may say how a kind of the language has an interface of the package; a program that said so itself takes its own away, as the mistake tells it. With `SKELPY_REGISTRY` set to a folder it puts the version there, and refuses one that is there already. `skelpy package <name>` makes a package in a new or empty folder.

## Forms

Each form below is in this program, which compiles and passes its test.

```sky
record Order {
  id: Id
  owner: Id
  total: Money[eur]
  paid: Bool
}

shared orders: List[Order] = []
export shared ticks = 0
export shared settled = 0
shared expired = 0
export shared revenue = 0 eur

secret stripe_key = env("STRIPE_KEY")
secret db = connect("memory://shop")

gate stripe secret stripe_key key event: Text {
  paid(id: Id)
}

every 1.day { tick() }

pure total_of(xs: List[Order]) -> Money[eur] {
  xs.fold(0 eur, |sum, o| sum + o.total)
}

pure totals(xs: List[Order]) -> List[Money[eur]] {
  xs.map(|o| o.total)
}

export pure size(n: Int) -> Text {
  if n >= 100 { "large" } else if n > 10 { "medium" } else { "small" }
}

effect tick() {
  allow caller == clock
  ticks <- ticks + 1
}

effect order(total: Money[eur]) -> Id {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, owner: caller, total: total, paid: false }
  revenue <- revenue + total
  after 15.min expire(id)
  id
}

effect expire(id: Id) {
  allow caller == clock
  if orders[id] is some(held) and not held.paid {
    expired <- expired + 1
  }
}

effect paid(id: Id) {
  allow caller == stripe
  settled <- settled + 1
}

record Item {
  id: Id
}

effect lookup(db: secret, id: Id) -> List[Item] {
  allow anyone
  db.query[Item]("select id from item where id = $1", id)
}

export effect search(q: Text) {
  allow anyone
}

test "an order expires after fifteen minutes" {
  session anna
  order(5 eur) as anna
  at 16.min {
    expect ticks == 0
  }
  gate stripe key "evt_1" { paid(anna) }
  expect settled == 1
}
```

Its screen and a component are views beside it, `shop.sky` being the program's entry:

```skyview
<!-- Price.skyview -->
<skelpy setup>
  props(label: Text, amount: Money[eur])
</skelpy>

<template>
  <p class="price"><span class="label">{label}</span> {amount}</p>
</template>

<!-- Page.skyview -->
<skelpy setup screen>
  import shop { revenue, search, settled, size, ticks }
  local q = ""
  local open = false
</skelpy>

<template>
  <main>
    <label>Search <input s-model="q" placeholder="shoes" s-live="300.ms" @input="search(q) when q != ''" /></label>
    <Price label="total" :amount="revenue" class="total" />
    <button @click="open = true">about</button>
    <table>
      <tr><td>count</td><td>{ticks}</td></tr>
    </table>
    <dialog s-if="open" @cancel="open = false">
      <p>{size(ticks)} {settled - 1 * 2}</p>
      <button @click="open = false">close</button>
    </dialog>
  </main>
</template>
```

### What each form does

- **Lengths of time** are a whole number and a unit: `300.ms`, `5.s`, `15.min`, `2.hours`, `1.day`. They are written where a time is waited for, `after 15.min`, `every 1.day`, `at 16.min`, `s-live="300.ms"`, which take one that is written and not a value, `after` in parentheses apart; in an expression each is a `Duration` ([Time and the calendar](#time-and-the-calendar)).
- **Operators.** `+`, `-`, `*`, `/`, `%`; `&`, `|`, `^`, `~`, `<<`, `>>`, of the bits of whole numbers, with `|`, `&`, and `-` of sets too; `==`, `!=`, `<`, `>`, `<=`, `>=`; `and`, `or`, `not`. How tightly each binds is in [Numbers](#numbers). `if a { x } else if b { y } else { z }` and `match a { Open -> x, _ -> y }` are expressions too, and `a?` is what `a` holds or the end of the pure or the effect ([What may fail](#what-may-be-missing-and-what-may-fail)); `a..b` is a range, and `|x| x + 1` a function ([Pures that compute](#pures-that-compute)).
- **`every 1.day { tick() }`** calls an effect on a schedule, as `clock`. The effect allows `caller == clock`. **`every 1.day at "03:00" in "Europe/Rome"`** calls it at that time of day in that zone, `UTC` when no zone is given; a zone is a name of the time-zone database, read without regard to case and the same on every system, or an offset, `+01:00`, `-0530`, or `+01`; and follows the zone when its clocks change: a time that happens twice is the first, and one the clocks skip runs when the skip ends, at 03:00 for a job at 02:30 on the night the clocks go from 02:00 to 03:00. Each run is in the log, whether it commits or is refused. A time missed while the server was down, or while its machine slept, runs once when it runs again, and not once for each period or each day; a test that moves its clock with `at 3.day` runs each. A job is first due a period, or at its time of day, after a server first has it, and its periods go on from there over restarts, whatever else runs its effect. One whose arguments stop with a mistake is said in the server's log, and is tried at its next time.
- **`after 15.min expire(id)`** in an effect calls another later, as `clock`; with `key` and `else`, it is a [message](#messages). When it is due may be worked out, in parentheses: `after (booking.start - 1.day) remind(id)` is due at that `Time`, `after (day.at("09:00", "Europe/Rome")) open(id)` at that hour of a day, and `after (wait * 2) retry(id)` that `Duration` after the call. One due before the call is due at once. It is fixed when the effect commits, and what the state says later does not move it: `stop` takes the job away, and another `after` sets it again. It is no personal value, since the log keeps it as it is.
- **`secret stripe_key = env("STRIPE_KEY")`** reads a secret from the environment when the server starts; it is never sent to a window. A parameter of the kind `secret` is checked with `verify`, with a text or with the code of a message ([Hashes and signatures](#hashes-and-signatures)). **`secret shop = postgres(env("SHOP_URL"))`** is a PostgreSQL database, whose address, password included, is read from the environment and never from the program; **`secret db = connect("memory://shop")`** is the in-memory stand-in of tests. See [Databases](#databases).
- **`gate stripe secret stripe_key key event: Text { paid(id: Id) }`** is a door for another system: a request signed with the secret calls one of the effects it lists, as `stripe`, once per `key`. In a test, `gate stripe key "evt_1" { paid(anna) }` delivers one. The other system sends `POST /gates/stripe` with a body of JSON, `{ "key": "evt_1", "call": "paid", "args": ["<32 hex digits>"] }`, at most 2 MiB, each argument a text read by the kind of its parameter as `skelpy call` reads its words, and the header `x-skelpy-signature`, the HMAC-SHA256 of the whole body under the secret, in hex. The answer is JSON: 200 when the call ran, `{ "ok": true, "result": ... }`, when the key was taken before, `{ "ok": true, "duplicate": true }`, or when the effect refused it for good, `{ "ok": false, "reject": ... }`; 403, with nothing said, when it is not signed so; 400 when it names no call the gate lists or its arguments do not read, with why; and 503, with `retry-after`, when it may be sent again, as when the queue is held. A key whose call did not run may be sent again. A gate keeps the keys it took thirty days, or as long as it says after the kind of its key, `gate bank secret bank_key key transfer: Text keep 90.days { ... }`, a day at least, since another system sends a message again for hours or days, and a year at most, since a server holds each key as long as it is kept: a message sent again in that time is a duplicate, and one sent after it runs again. A key is kept by the hour it was taken in, and let go of with that hour, at most an hour after its time and never before, also after a restart, as each checkpoint keeps the keys with their hours. What a server holds of a gate's keys is so what came in that time, 16 bytes of a hash for each. A gate is not named `cross`, the name the log keeps the keys of messages between effects under. A gate does not wait in the queue behind a window: the other system sends its message again. On a node of a cluster, a message whose effect's domain another node holds is sent on to that node with its key, at `POST /cluster/gate`, and taken there once for it, whichever node it reached; when that node does not answer, the answer is 503. A gate has the same identity on every node and in every log, as the clock and the operator have.
- **What is asked of a list** is a method that takes a function, `orders.filter(|o| o.paid).sum(|o| o.total)`, in a pure, an effect, a flow, and a screen ([Lists](#lists)).
- **Screens and components** are `.skyview` files ([Views](#views)): `<Price label="total" :amount="revenue" />` uses a component, whose props are checked against their kinds, and whose `Action` props, `on_press`, it is given as `@press="..."`; an action it is given names the names of the template it is written in.
- **A form** is an element with `s-form`, `<form s-form @submit="open_room(title, seats)">`: its call is sent once a gesture, and a gesture while it is out sends nothing; Enter in one of its inputs submits it; an input bound to a number, an amount, a `Date`, or a `Duration` that does not hold one of its kind stops it. When the call commits, the `local` and `own` values its inputs are bound to, records whole, go back to what they start with; when it is refused, what was typed stays. A `<button type="reset">` in it puts them back the same way, with no call sent. `refusal open_room` is why the window's last call of that effect was refused, an `Option[Text]` that a new call of it clears, so `<p s-if="refusal open_room is some(why)">{why}</p>` says it in place; a page that has no such line leaves it to the window ([Views](#views)). A `refusal` is the window's, as `pending` is, and only a screen reads it; `refusal` is a word only before a name.
- **`use shop { base as unit }`**, `use shop`, `use shop as s`, and `use shop.rounding` bring what a package exports; see [Files](#files).

### The library

The library is closed: a method not on it does not compile.

| Of | Method | Gives |
| --- | --- | --- |
| a `Text` | what is in [Texts](#texts) and [Patterns](#patterns): `length()`, `trim()`, `split(t)`, `find(p)`, and the others | as each says |
| an `Option`, a `Result` | `default(v)`: what it holds, or `v` | what it holds |
| an `Option` | `or_err(why)`: `ok` of what it holds, or `err(why)` | a `Result` |
| a `List` | what is in [Lists](#lists): `length()`, `first()`, `filter(f)`, `sort_by(f)`, and the others | as each says |
| an amount | `abs()`; `clamp(least, most)`, the nearest from the least to the most | the amount |
| an amount | `percent(p, "half_even")`: `p` percent, an `Int` or a `Decimal`, rounded to the smallest unit as it says | the amount |
| an amount | `times(rate, "half_even")`: the amount times a `Decimal`, rounded once, to the smallest unit, as it says | the amount |
| an amount | `divide(n, "half_even")`: the amount over an `Int` or a `Decimal`, rounded once, to the smallest unit, as it says | the amount |
| an amount | `divide(b, places, "half_even")`: how many times the amount `b`, of its currency, goes in it, with at most `places` digits after the point | `Decimal` |
| an amount | `split(n)`: `n` parts, from 1 to 10000, which sum back to the amount; the units left over go one each to the first parts | a `List` of amounts |
| an amount | `grouped(by, point)`: written out with its digits in threes and those of its cents, `(1234567 eur).grouped(".", ",")` as `12.345,67` | `Text` |
| an `Id` | `short()`: eight letters to read | `Text` |
| `Int`, a fixed size | `abs()`; `pow(n)`, to a power from 0; `modulo(b)`, what is left over with the sign of `b`, `(-1).modulo(7) == 6`, where `-1 % 7` is `-1`; `clamp(least, most)`, the nearest from the least to the most | its kind |
| `Int`, a fixed size | `wrapping_add(b)`, `wrapping_sub(b)`, `wrapping_mul(b)`, which keep the bits that fit; `rotate_left(n)`, `rotate_right(n)` | its kind |
| `Int`, a fixed size | `count_ones()`, `leading_zeros()`, `trailing_zeros()`, of its bits | `Int` |
| `Int`, a fixed size | `grouped(by)`: with its digits in threes; `in_base(base)`: in a base from 2 to 36 | `Text` |
| `Decimal` | `abs()`; `pow(n)`, to a power from 0, every digit kept; `clamp(least, most)`; `divide(b, places, "half_even")`; `round(places, "half_even")`: with at most `places` digits after the point, rounded as it says | `Decimal` |
| `Float` | `abs()`; `modulo(b)`, `clamp(least, most)`; `floor()`, `ceil()`, `trunc()`; `round()`, to the nearest whole, the even one at a half; `sqrt()`, `cbrt()`, `pow(b)`, `hypot(b)`; `exp()`, `ln()`, `log2()`, `log10()`; `sin()`, `cos()`, `tan()`, `asin()`, `acos()`, `atan()`, `atan2(x)`, in radians; `sinh()`, `cosh()`, `tanh()` | `Float` |
| `Decimal`, `Float` | `fixed(places)`: exactly `places` digits after the point, rounded to the nearer and to the even one when halfway; `grouped(places, by, point)`: the same, with its digits in threes | `Text` |
| a kind of number | `K.of(x)`, `K.wrap(x)`; `K.holds(x)`; `K.parse(t)` ([Numbers](#numbers)) | its kind; `Bool`; an `Option` of its kind |
| `Id` | `Id.parse(t)`: the identity `t` writes in 32 hex digits, as a page shows `caller` and `skelpy call` prints one, with spaces around it | `Option[Id]`, `none` for anything else |
| `Time` | `in_zone(zone)`: the instant read in a zone | `Zoned` |
| `Time` | `unix()`: the whole seconds since the start of 1970 in UTC | `Int` |
| `Time` | `floor(step)`, `ceil(step)`: the step of a `Duration`, counted from 1970 in UTC, that is not after it, and the one not before | `Time` |
| `Duration` | `abs()`; `clamp(least, most)`; `floor(step)`, `ceil(step)`: the step that is not above it, and the one not below, `100.s.ceil(1.min)` is `2.min` | `Duration` |
| `Date` | `year()`, `month()`, `day()`; `weekday()`, 1 for Monday to 7 | `Int` |
| `Date` | `plus_months(n)`, `plus_years(n)`: the same day of the month, or the last of a shorter one | `Date` |
| `Date` | `at(time, zone)`: that `TimeOfDay` of the day in a zone; `start(zone)`: the first instant of the day there | `Zoned` |
| `TimeOfDay` | `hour()`, `minute()`, `second()` | `Int` |
| `TimeOfDay` | `floor(step)`: the step from midnight that is not after it | `TimeOfDay` |
| `Zoned` | `time()`; `date()`; `time_of_day()`; `zone()`; `offset()`, how far ahead of UTC | `Time`; `Date`; `TimeOfDay`; `Zone`; `Duration` |
| `Zoned` | `hour()`, `minute()`, `second()`; `weekday()`, 1 for Monday to 7 | `Int` |
| `Zoned` | `plus_days(n)`, `plus_months(n)`, `plus_years(n)`: the same hour of another day | `Zoned` |
| `Bytes` | `length()`; `slice(from, to)`; `list()` | `Int`; `Bytes`; `List[u8]` |
| `Bytes` | `hex()`, `base64()`, `base64_url()`; `text()`, of bytes that are UTF-8 | `Text`; `Option[Text]` |
| `Bytes` | `sha256()`, `sha512()`; `hmac_sha256(key)`, `hmac_sha512(key)` | `Bytes` |
| `Bytes`, a public key | `verify(message, signature, "ed25519")`, or another [way of signing](#hashes-and-signatures), in an effect | `Bool` |
| a `Map` | `length()`; `has(key)`; `with(key, value)`, `without(key)` | `Int`; `Bool`; the kind of the map |
| a `Map` | `first()`, `last()`: the entry of the least key, and of the most, a tuple of the key and its value | an `Option` |
| a `Map` | `keys()`; `values()`; `entries()`, each a tuple of a key and its value | a `List` of each, in the order of the keys |
| a `Map` | `map_values(f)`: the same keys, each with what `f` gives of its value | a `Map` |
| a `Set` | `first()`, `last()`: the least and the most of what it holds | an `Option` |
| a `Set` | `length()`; `has(x)`; `within(other)`; `with(x)`, `without(x)`; `list()` | `Int`; `Bool`; `Bool`; the kind of the set; a `List` |
| `Time`, `Duration`, `Date`, `TimeOfDay`, `Zone`, `Zoned` | `Time.parse(t)`, `Duration.parse(t)`, and so of each | an `Option` of its kind |
| `Date` | `Date.of(2026, 12, 25)`, of numbers that are written; `Date.of_parts(year, month, day)`, of any | `Date`; `Option[Date]` |
| `TimeOfDay` | `TimeOfDay.of_parts(hour, minute)`, `TimeOfDay.of_parts(hour, minute, second)` | `Option[TimeOfDay]` |
| `Time` | `Time.of_unix(seconds)`: the instant so many seconds after the start of 1970 in UTC | `Time` |
| `Bytes` | `Bytes.of(list)`, of a `List[u8]`; `Bytes.of_hex(t)`, `Bytes.of_base64(t)`, `Bytes.of_base64_url(t)` | `Bytes`; `Option[Bytes]` |
| `Map`, `Set` | `Map.of(pairs)`, of a list of tuples of two; `Set.of(list)` | a `Map`; a `Set` |
| `Json` | `Json.read[K](x)`, a text of [JSON](#json), or a `Json`, read as the kind `K`; `Json.write(x)`, a value as JSON | `Result[K, Text]`; `Text` |

A tuple has no methods. `places` is an `Int` from 0 to 38. `min(a, b)` and `max(a, b)` take two numbers of one kind, two amounts of one currency, two `Time`s, two `Duration`s, two `Date`s, two `TimeOfDay`s, two `Zoned`s, two `Text`s, two `Bool`s, or two tuples of these; neither a pure nor an effect takes their names. A rounding is `"half_even"`, to the nearer and to the even one when halfway; `"half_up"`, to the nearer and away from zero when halfway; `"down"`, toward zero; or `"up"`, away from zero. A minus reads after a method, as in arithmetic: `(-100 eur).split(3)`, since `-100 eur.split(3)` is the minus of a list. `-75 eur` is an amount below zero.

## Tests

```sky
secret bank = http("https://bank.example.com/api", env("BANK_KEY")) keeps nothing once by "Idempotency-Key"

record Charge {
  order: Id
  cents: Int
}

shared paid: List[Id] = []

effect pay(bank: secret, order: Id, cents: Int) locks paid {
  allow anyone
  if cents <= 0 { reject "nothing to pay" }
  let said = bank.post("/charges", Charge { order: order, cents: cents })
  if said == "taken" { paid <- paid + [order] }
}

test "an order is paid once the bank takes the money" {
  session anna
  bank.post("/charges", Charge { order: anna, cents: 500 }) -> "taken"
  pay(anna, 500) as anna
  expect paid == [anna]
}

test "a card that is refused, and a bank that is down" {
  session anna
  bank.post("/charges", _) -> status 402
  pay(anna, 500) as anna
  expect failure unavailable
  bank.post("/charges", _) -> nothing
  pay(anna, 500) as anna
  expect failure unavailable
  pay(anna, 0) as anna
  expect reject "nothing to pay"
  expect paid == []
}
```

A `test` runs on a world of its own, line after line, and after each line every `invariant` holds. `skelpy test` runs them, and `skelpy test --simulate` runs each many times as a server would ([Commands](#commands)).

- **What it starts from** is said on its first lines, before it calls an effect: `stock = 5` for a shared value, and `pin = "1234"` for what a secret of `env` holds, which a test reads from no environment. It is no event, and is there after a restart. A test does not write the state with `<-`, and a `stock =` after a call does not compile.
- **Who calls.** `session anna` opens a window and names its person's `Id`, and `close session anna` closes it. `buy(2) as anna` calls an effect as that person, `as operator` as the operator, and with no `as` as the person whose window opened last and is open. `buy(2) as who` calls as the person whose `Id` the test holds in `who`, one of [any](#a-test-for-all-the-values-of-a-kind), `for all (who: Id)`, or what a call gave. `in acme` says the organisation. `let id = orders.place(2) as anna` keeps what the effect gave back. `gate stripe key "evt_1" { paid(anna) }` delivers what another system sends, a call of an effect the gate names, once for its key, and `queue stock full { ... }` runs its block as if the queue of `stock` were full. `at once { ... }` makes [several calls at the same moment](#calls-made-at-the-same-moment).
- **How a call ended.** One that is refused or fails is said by the next line, `expect reject "sold out"` or `expect failure forbidden`; one that no line says stops the test, as an effect that did not run is not what the lines after it check. The text may show values, `expect reject "only {left} left"`, and `{_}` in it is any text, `expect reject "only {_} left"`, which says the refusal when the value is not known. A failure is one of the [outcomes](#outcomes). `expect done or reject "sold out"` holds of a call that ended either way, for calls [made at the same moment](#calls-made-at-the-same-moment). What a line names of a call that was not done, `let id = open()`, holds nothing, and a later line that reads it stops the test. So does a call on a line of its own whose `Result` is an `err`; one that should be is named, `let gave = store(id, 9)`, and `expect gave == err("only 3")`.
- **What is there** is read by a `?`, on any line: `let shelf = shelves[id]?` goes on with the row, `let left = store(id, 2)?` with what the `ok` holds, and `store(id, 2) as anna?` with a call that did what was asked. A `none` or an `err` there stops the test, which says it.
- **Several calls that are alike** are made by a `for`, `for size in [1, 4, 9] { buy(size) }`, whose lines are lines of the test and run for each item; what stops one says which, `with size = 4`. An `if` chooses between lines.
- **What is so** is `expect`, with any condition over the state, the pures, the names of the test, and `history`. A field of a row compares directly, `expect orders[id].total == 2`, and fails when the row is not there.
- **Time** is the same in every run: it starts at 22:13:20 UTC on the 14th of November 2023, the `Time` of 1,700,000,000 seconds, and moves a second with each call, and by what a line of `at` says. A test that asks of a day writes it, `Date.of(2026, 3, 1)`, and gives it to what it calls. `at 16.min { ... }` moves the clock and runs what is due, in the order it falls due and each at its time; a length that is worked out, or a time to go on to, is in parentheses, `at (wait + 1.min) { ... }`, `at (booking.start) { ... }`. So a job of `every 250.ms` runs four times in `at 1.s`. A job of `after` without a key runs then, and a message with a key once it is due, one sent with `0.ms` at once.
- **What a model or a service answers.** A test reaches no system, whatever keys the environment holds. `bank.get("/rate") -> 7` says what is answered when the program asks so, from that line on; the later of two lines that hold of one request is the one. `_` is any path, any prompt, or any value sent, and a value says the request whole, so `bank.post("/charges", Charge { ... }) -> "taken"` answers only that. The answer is a `Text`, or a value sent as JSON; `status 402`, from 400 to 599, which fails the call as that status does; or `nothing`, for one that is not reached. A request that no line holds of fails the call, and the test says which line to write. One at `memory://` that no line holds of answers what it is sent, as it does wherever the program runs.
- **A database** of PostgreSQL, MySQL, or SQLite is the one the test gives: `database shop "create table items (id blob primary key, name text)"` makes a new one by its statements, and `database shop from "shop.sql"` by those of a file, read beside the test's file when the program loads. It is a file of SQLite in a folder of its own, removed when the test ends, whatever the program's database is, so what only PostgreSQL or MySQL reads is checked by `skelpy check --db`. `connect("memory://...")` needs none. A connection given no database fails the call.
- **A test that does not hold** says its line, what was expected, what each value of the line was, how the call before it ended, and what the server's log would say. A line that stops at a mistake says it with the pure it was met in, its line, and the pures that called it, `expected spread(weights) == 0: division by zero, in mean at line 3, called by spread at line 7`. Of two long values that are not equal it says where they part, `they differ: at [7].piece, "rook" is not "pawn"`. Each value is written as a program writes it. `skelpy test --json` prints one document, `{ "ok": false, "tests": 9, "programs": 2, "failures": [{ "test", "file", "line", "col", "reason", "found" }], "narrow": [], "errors": [] }`, with the `seed` and the `steps` of a failure under `--simulate`, in `narrow` the tests whose `where` leaves out [most of the values](#a-test-for-all-the-values-of-a-kind), `chosen` and `kept`, and in `errors` the mistakes of the programs that do not compile.
- A test file, `orders.test.sky` beside `orders.sky`, holds tests, benches, and what they use ([Modules](#modules)). It may repeat what its module brings with `import` or `use`, which is brought once.

### A test for all the values of a kind

```sky
pure boxes(items: Int, size: Int) -> Int {
  (items + size - 1) / size
}

test "the boxes hold every item, and one fewer would not" for all (items in 0..1000, size in 1..50) {
  let many = boxes(items, size)
  expect many * size >= items
  expect many == 0 or (many - 1) * size < items
}

test "names that JSON writes are read back" for all (names: Map[Text, Option[Text]]) where names.length() > 1 {
  expect Json.read[Map[Text, Option[Text]]](Json.write(names)) == ok(names)
}
```

A test says what is right of one example. One `for all (...)` says what is right of every value, and is run with many ([design](design/tests.md)). With `items / size + 1` in place of the line above, it says:

```
error: "the boxes hold every item, and one fewer would not": expected many == 0 or (many - 1) * size < items
 --> boxes.sky:8:3
  |
8 |   expect many == 0 or (many - 1) * size < items
  |   ^^^^^^
  = with items = 0
  = with size = 1
  = many is 1
  = (many - 1) * size is 0
```

- **What it is for.** Each value has a name, and is one of a kind, `names: List[Text]`, one of a list, `suit in ["hearts", "spades"]`, or one from a first up to an end that is not among them, `size in 1..50`: of numbers of any kind, `rate in 0.0..1.0`, of amounts, `price in 1 eur..50000 eur`, of lengths of time, `wait in 0.min..3.hours`, of days, of `Time`s, and of hours of the day, `start in "09:00".."17:30"`. The kind is any that [JSON](#json) is read as: numbers, texts, amounts, days, lists, maps, and the records and enums of the program, one that holds itself too. A list may read the values before it, `(items in 0..100, taken in 0..items)`, and `where` says what else holds of them. On the lines of the test the names are read as those of parameters are.
- **They are chosen before the test starts,** so what chooses them reads values and pures, and no `shared` value, no secret, and no `now` ([test-values](errors.md#test-values)).
- **`skelpy test` runs it a hundred times,** with the same values each time, so a test that held holds until the program changes. A value is a small one most often, and now and then an empty one, one at the end of what its kind holds, or the same as another, a whole record too. A text has letters of more than one byte, ends of lines, and characters that show nothing; a day is often the last of a month. **`--simulate`** gives each of its runs other values, with what a server meets between the lines, on one node or on several.
- **What the program writes is tried, each in its turn:** every number, amount, length of time, day, and text of the lines that the test runs, in the effects and the pures they call too, and what is on each side of it. `if price > 500 eur` is tried at 499, at 500, and at 501, and a list and a text are as long as a number says. So a test of a program that writes many runs more times, up to a thousand, and `--runs 5000` says how many.
- **A kind is tried up to its ends,** so `a + b` of any two `Int`s is found to pass 64 bits. Where a value is never so large, the test says which are meant, `a in 0..1_000_000`.
- **What breaks it is said by the smallest that was found.** The values that broke it are made smaller, item by item and number by number, for as long as the same line stops for the same reason, and those left are said first, `with items = 0`, as a program writes them, so that they can be copied into a test of their own. `--simulate` says the seed too, and `--seed` replays it with the same values.
- **A `where` that few values are of** leaves the smallest of them, an empty list or one of one item, and the test says less than it seems to: `skelpy test` says so when it keeps fewer than one in ten, and the test does not hold when it keeps none. What a value can be is better said by what it is chosen from, `size in 1..50`, or made on the first line of the test, `let sorted = rows.sort()`, and the `where` left to what holds between two.

### A test for each of some values

```sky
pure number(roman: Text) -> Int {
  var sum = 0
  var before = 0
  for letter in roman.chars().reverse() {
    let value = match letter {
      "I" -> 1
      "V" -> 5
      "X" -> 10
      "L" -> 50
      "C" -> 100
      _ -> 0
    }
    sum = if value < before { sum - value } else { sum + value }
    before = value
  }
  sum
}

test "roman numbers are read" for each ((roman, value) in [("IV", 4), ("IX", 9), ("XLII", 42), ("XCIX", 99)]) {
  expect number(roman) == value
}

test "a letter stands at most three times" for each (letter in ["I", "X", "C"], times in 1..4) {
  expect number(letter.repeat(times)) == times * number(letter)
}
```

One `for each (...)` is run with every value of its lists, for the examples that are known: the table of a specification, the edges of a rule, each tag of an enum. One [`for all`](#a-test-for-all-the-values-of-a-kind) is run with values that are chosen, for what is right of all of them.

- **Each value is a run of its own,** from the start of the program, in the order they are written. Of several lists, each value of the first is tried with each of the second, and so on. A list may read the values before it, `(n in 1..5, m in [n, n * 2])`, and `where` leaves some out.
- **A value may be named by its parts,** `(roman, value)` or `Card { suit, rank }`, as in a `for` ([shapes](#shapes)).
- **The first that breaks it is said** before what was found, `with (roman, value) = ("XCIX", 99)`, and the others are not run.
- **At most 100000 are gone through,** with those that the `where` leaves out. A list that is empty stops the test, since nothing was tried.
- **`--simulate` takes them in turn,** the first value with the seed 1, so a thousand runs try each of ten values with a hundred seeds.

### What other systems are asked

```sky
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing once by "Idempotency-Key"

shared sold = 0

effect buy(bank: secret, cents: Int) locks sold {
  allow anyone
  let said = bank.post("/charges", cents)
  if said != "taken" { reject "the card was not taken" }
  sold <- sold + 1
}

test "a game is paid once" {
  bank.post("/charges", _) -> "taken"
  buy(40) as anna
  expect sold == 1
  expect history.of(bank.post("/charges", _)) == 1
}
```

- **`history.of(bank.post("/charges", _))`** is how many times a model or a service was asked so, written as the line that says its answer: `_` is anything, and a value says what was sent. One that failed with a status was asked, and one that was not reached was not. A post that came again with the key it is [done `once by`](#models-and-services) is one, since the service does it once.
- **`skelpy test` answers at once, and `--simulate` late.** What a call, a job, or a message asks of a model, a service, or a database, and what it writes to one, is on its way until the seed has it answered. Until then the program goes on, as on a server: its messages are delivered, its jobs run, the clock moves on, and the server may stop, whether the other system did what it was asked or never heard of it. A job or a message then asks again, and a call is sent again by the window that made it. The queue of a call is held until its answer is sent.
- **So a test finds what is done twice, or for nothing.** Without its `once by`, the test above breaks under `--simulate`: the bank took the money, the server stopped before the call was committed, and the call that came again paid again. What only reads may be asked again, and is no mistake, so count what changes something.
- **Nothing fails that the test does not say,** by `-> status 503` or `-> nothing`. The lines of a test run one after another, each once the one before has ended, but for the calls that are made [at once](#calls-made-at-the-same-moment).

### Calls made at the same moment

```sky
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing once by "Idempotency-Key"

record Game {
  id: Id
  copies: Int
}

shared games: List[Game] = []

effect stock(copies: Int) -> Id locks games {
  allow caller == operator
  let id = Id.new()
  games <- games + [Game { id: id, copies: copies }]
  id
}

effect buy(bank: secret, id: Id) locks games {
  allow anyone
  let some(game) = games[id] else { reject "no such game" }
  if game.copies < 1 { reject "sold out" }
  let said = bank.post("/charges", 40)
  games[id].copies <- game.copies - 1
}

test "the last copy is paid once" {
  bank.post("/charges", _) -> "taken"
  let chess = stock(1) as operator
  at once {
    buy(chess) as anna
    buy(chess) as bruno
  }
  expect reject "sold out"
  expect games[chess].copies == 0
  expect history.of(bank.post("/charges", _)) == 1
}
```

- **`at once { ... }`** holds two calls or more, or a `for` that makes one for each item, `for bid in [10, 20, 30] { offer(bid) as anna }`, made at the same moment ([design](design/tests.md#calls-made-at-the-same-moment)). Each says the window that makes it, `buy(chess) as anna`, or is what another system sends to a gate, `gate ring key "a" { rung(3) }`. One window may make two, as a button pressed twice does, and those come in the order they are written, as a server runs what one window sends.
- **What each is given is read before the first is made,** and what one gives, `let place = enter(race) as anna`, is named for the lines after the block.
- **`skelpy test` makes them in the order they are written, and `--simulate` in any,** the next while those before it wait: for another system, for their queue, or for their answer to be sent. With `--nodes` each window is at a node of its own. The clock moves a second with the first of them, and a millisecond with each of the others.
- **How they ended is said after the block,** by a line for each that was not done, `expect reject "sold out"` or `expect failure busy`, whichever it was. One that no line says stops the test. Where how many are refused depends on which came first, one line says it of all that no other line says so of, `expect done or reject "sold out"`, and a refusal that shows what it met says it with a `{_}`, `expect done or reject "bid over {_}"`. Which of them was first is not known, so what follows is what is so in every order.
- **So a test finds what two do to each other.** The one above holds as it is run, and breaks under `--simulate`: both see the last copy, both pay, and one is told that it is sold out. An effect that takes the copy first, and has a message ask for the money, `after 0.ms charge(sale) key sale else give_back(sale)`, holds in every order.

### How fast it is

```sky
record Card {
  suit: Text
  rank: Int
}

shared heaps: Map[Int, Int] = [:]

pure dealt(count: Int) -> List[Card] {
  (0..count).map(|at| Card { suit: "leaves", rank: (at * 7919) % 1000 })
}

pure start(count: Int) -> Map[Int, Int] {
  (0..count).fold([:], |all, heap| all.with(heap, 5))
}

effect take(heap: Int, stones: Int) {
  allow anyone
  let some(left) = heaps[heap] else { reject "there is no such heap" }
  if left < stones { reject "it has fewer stones" }
  heaps[heap] <- left - stones
}

bench "a hand is put in order" for each (cards in [5, 52, 1000]) {
  let hand = dealt(cards)
  measure { hand.sort_by(|card| card.rank) }
}

bench "stones are taken" for each (count in [10, 1000]) {
  heaps = start(count)
  measure { take(3, 2) as anna }
  expect heaps[3] == some(3)
}
```

A `bench` says how long some lines of the program take, and how that grows with what they are given ([design](design/tests.md#how-fast-it-is)). `skelpy bench board.sky` says:

```
board.sky: about 5 s
  a hand is put in order
    cards = 5       502 ns     496 to 505      9 steps
    cards = 52     5.10 µs   5.05 to 5.15    131 steps
    cards = 1000    107 µs     106 to 110   3501 steps
  stones are taken
    count = 10     3.68 µs   3.62 to 3.90   17 steps   300 bytes logged
    count = 1000   11.3 µs   11.2 to 11.9   29 steps   300 bytes logged
2 benches in 1 program
```

- **`measure { ... }`** holds the lines whose time is taken, once in each bench. They are what a program does: calls of effects, `at 5.min { ... }`, `at once { ... }`, a `let`, an `if`, and on the last line a value, which is worked out and let go. What a test says of what was done, `expect`, and what it starts from, `session` or `heaps = ...`, stand outside it ([bench](errors.md#bench)).
- **The lines before it are run once,** and each turn starts from the state they left, whatever the turn before wrote: the heap above has its five stones each time. The lines after it say what is so once a turn has run.
- **`for each`** names the sizes it is measured with, as [in a test](#a-test-for-each-of-some-values). A bench of one size says little; one of three says whether a hand of twice the cards takes twice as long.
- **What is said** is the time that half of the turns take no more than, and how far apart the five rounds of it were; the steps, how much the program computes, which are the same on every machine and in every run; and how much a turn adds to the log.
- **It is the program that is measured,** the whole of a call with its `allow`, its queue, its commit, and its event as the log holds it, and not the disk, the network, or a window. Another system answers at once what the bench says it does. No `invariant` is checked between the lines, as on a server.
- **It is run once as a test first,** with every line held, so a bench whose call is refused stops and says so, and no time is given for lines that did nothing.
- **To see what a change does,** measure before it, `skelpy bench --json > before.json`, and after it, `skelpy bench --against before.json`: each row ends with `as before`, `1.40 times as long, 5.10 µs before`, or `2.10 times as fast, 5.10 µs before`. It is `as before` unless every round of the one was slower than every round of the other, and the two times are a twentieth apart or more, which two measures of the same lines can be. A time that changed with `the same steps` is of what each step costs, or of the machine; one whose steps changed is of the program. A row is the one of the earlier measure with its file, its bench, and its values: the file is the same when one of the two paths ends with the other, so `games/board.sky` measured from the folder above is `board.sky` measured in its own. Measure both on the same machine, with nothing else running: when every row changes alike, it is the machine that did.

## The log

The bytes of the log, in each of its forms, of its checkpoints, and of its keys are written in [its specification](spec/log.md).

A log is a store of Skelpy's own ([storage](design/storage.md#the-store-of-the-rust-build)), a folder whose commits are appends: each frame with its sum, the commits of one turn one write to the last segment, made durable before any of them is answered. Opening reads the last checkpoint and the events after it. `forget` writes nothing of the log again: it deletes the person's keys where they are, written over, so what the segments, the checkpoints, the archive, and every copy hold of the person is bytes that nothing opens, and is read as `forgotten` ([what is forgotten](#what-is-forgotten)). A name the log holds that the program no longer has, or whose kind it changed so that what is stored is not of it, refuses the log, on opening and by `check --log`: keep it, name it with `was`, or give it up with `retired`. A log of SQLite, as the first build wrote one, or of the file of 0.3, is taken over the first time it is opened: written into a store beside it, which then takes its place, in today's format, with each person's value sealed; nothing is lost if that stops half way. `skelpy copy` makes a copy that is a store, and `skelpy restore` puts a copy, a store or a log of the first build, back in place of the log: the log is the one it was or the copy, whenever it is stopped, and a person forgotten since the copy was made stays forgotten.

Old segments move to the archive beside the log, `archive/`, once all their frames come before the oldest checkpoint kept, never the last segment, and each is sealed in `archive/chain` by the SHA-256 of its file and the link of the record before, whose last link the root holds ([the archive](spec/log.md#the-archive)). A server that opens the log reads none of it; `skelpy check --log`, `why`, `person`, `copy`, and `--at` read it, and `check --log` holds each segment to its hash and the chain to the root, so a segment changed, removed, or put back in another order, or a chain cut back, is told. `forget` does not write the archive again: the person's values there are sealed with the key it deletes. `log keep 2.years`, a line where an item starts, says how long the log keeps its events, once in a program, thirty days at least, since that is as long as the ids of calls are kept and a call sent again finds its answer in the log; the keys of gates are not read from the events it lets go of, as each checkpoint keeps them with the hour each was taken in, so a gate keeps its keys as long as it says whatever the log keeps; a package does not say it. The events of the archive older than that are removed when they hold nothing of a person's that still opens, a value kept for a time whose day ended counting as nothing: the segment is written again without them, the chain says it, and a segment left with nothing is deleted. A person's events stay until their `forget`, and are removed once they are that old. Such a program keeps in the archive the checkpoint that stood when segments were archived, so `--at` works out the state at an earlier instant from the nearest one, and refuses an instant whose events were removed; a log whose checkpoints do not read and whose archive lost events is refused, to be put back from a copy with `skelpy restore`. What a stop left half done is finished the next time the log is opened. `skelpy map` says the retention among its guarantees.

The log holds what changed. A call commits an event when it writes a value that is not the one there, schedules, forgets, declassifies, comes through a gate, hands out an identity (`Id.new()`, or the first call of a person who has none yet), or is a job of the clock, whose event says it ran so that it does not run again after a restart. A call that only reads appends nothing and waits for no write to the disk ([known limits](limits.md)).

`*.sky.log` begins with a root frame that says its `format`. 1, which 0.2.0 wrote and does not say, is read by every version. 2 adds accounts, call ids, and hashed cookies. A log is of format 6 from the first event this version writes in it, and an earlier version does not read it; one that is only opened, or read by `check --log`, stays as it was, but for a log that holds something of a person's, which is written again as a server opens it ([below](#crossing)). The log as it was is kept for an earlier version to go back to ([An update](#an-update)). The times of a log written before are whole numbers of milliseconds; they are read as `Time`s where the program says a `Time` is, and the log is not written again. The formats are listed in [the specification](spec/log.md#the-formats). A version that is given a log of a format newer than it reads stops and says which version to open it with, and does not read it as a damaged log. A log is not taken back to an earlier version of Skelpy: that one cannot tell what it does not know.

The log keeps the fields of each record at its version. A program that keeps rows of a record whose fields are others at the same version, without a `migrate`, is refused when the log is opened, with the fields it adds and removes and the `migrate` to write.

A program is refused when the log is opened, too, for anything of the log it would lose, each said on a line with its fix, all at once: a stored name or a record the log holds that the program neither declares nor names with `was`, unless it gives it up with `retired`; a message, a job of `after`, an `else`, or a `then` waiting for an effect the program no longer has, or that no longer takes what it was sent; and a write waiting for a connection the program no longer has. `skelpy check --log` says the same before the program is run.

Each frame after the root is summed with a salt that the root holds, new each time the log is written whole, so the bytes of a frame that a person typed into a text are never taken for a frame of the log. A log of format 2 has no salt and is read as it was written.

When the disk refuses a commit, as when it is full, nothing of it is kept: the call that made it is answered `unavailable`, `skelpy call` and `skelpy forget` say so and exit 1, and a request that waited beside it is answered 503. A server reads its log again and goes on with what it holds: the windows stay open, the pages are served, each call is refused, the jobs of `after` and `every` wait, and what other systems answer meanwhile is kept for the calls that asked. It asks the disk again twice a second, or less often when that refuses again soon after it took a commit, thirty seconds apart at most, and goes on as before once it takes the log. Its server log says both. A log that does not read is asked again as often, and until it reads nothing is shown, each request answered 503.

A write that a crash cut short was never acknowledged. It is trimmed when the log is read, with the frames of the same write that follow it, said in one line, and its bytes are kept nowhere. A frame that does not sum with a later write that reads after it is damage and not a crash, and the log is refused as it is, untouched; so is a log whose first frame does not sum, since that frame says how the others are summed. A person whose values enter the hash of a crossing has a key in the log, and those values enter it sealed by that key; `forget` deletes the key with the values, so no hash in the log can be matched to what was forgotten.

## An update

A new version of a program takes the place of the one that runs without the program going down: `skelpy dev app.sky --take-over`, or a built server started with `--take-over` beside the one that runs, on the same log and the same port. It is checked against the log as it is, as `skelpy check --log` checks it ([The log](#the-log)); a version that would lose something of the log stops there, and says why, and the server that runs never knew it came. Otherwise it asks that server, on a port of this machine that the server wrote in the lock of its log with its token, for the log: the server serves on until the calls that asked another system, a model, a service, or a database, have their answers and have ended, and starts no other, so nothing is asked twice; then it puts the log on disk, closes it, and holds what comes. No other process has the log between the two: a command that comes then waits for the server that has it next. Under `skelpy dev`, a program saved while the new version waits runs meanwhile, and the new version goes on waiting. Calls that do not end in five minutes leave the old version running, and the new one says so. What the new version is started with, its operator's keys, its certificate, and its cluster, is read before the old one stops, so a mistake there leaves that one running too. The new version opens the log; if it cannot, it gives it back, and the old version goes on with what it held, as it does when the new one ends before it has the log, however it ends. If it can, the old version stops listening, sends what it held to the new one on the same port, tells each window that the server restarts, and ends; each window connects again, to the new version, and sends again a call it had not been answered for, which is not run twice. A window says, when it connects, the version of the page and of the program it was drawn with: when anything changed that decides what a window holds, a screen, a flow, a view, a pure, a record or its `migrate`, or the start of a shared value, it is sent its screen whole, with the new views and rows, and the values it had set there, each where the new screen keeps one of its kind; one whose screen the new version no longer has opens the first screen. One of another page, a runtime of another version of Skelpy, or a stylesheet or a font added or changed, loads the page again, keeping in the browser's session what it had set, which the new page gives the server. The port is free for a moment between the two, about a millisecond, in which a new connection is refused and a window tries again. A server started by a version before this one does not hand its log over: it is stopped and started. A node of a cluster hands its log over as any server does, one node at a time: what the other nodes send it meanwhile waits, and they send it all they hold when the new version runs. While the nodes run two versions of a program, what one sends another means the same to both, a message, a call, and a row; a version that changes what an effect takes is run on every node before a window calls it.

A version that says other records, or other kinds of what the log holds, writes what the one before it does not read. So before its first event, whichever process writes it, a server or `skelpy call`, the log is kept as the version before left it, in the folder `before` of the log, and the server log says so, with the number of its last event. To go back, stop the server, put that log in place with the version before, `skelpy restore app.sky.log/before app.sky`, or `./notes-linux-x64 restore <log>/before` of a built one, and start it: what was written since is kept beside the log, as `<log>.replaced`, and is not in it. The version before says this itself when it refuses the log. One log is kept, the one before the last such change, and thirty days after it is let go; it takes little room, since a file of the log that is not written again is one file with two names. It holds no keys, so a person forgotten since reads as forgotten in it, and an event that `log keep` lets go of meanwhile stays in it until then.

## Many nodes

A program may run on many servers, its nodes, each with its own log ([design](design/domains.md)). Where each domain runs follows from the program and the list of nodes, the same on every node:

- A scalar is one domain. A collection is spread by row, each row on the node its `Id` falls on by rendezvous hashing, unless an effect keeps it in one transaction with something else: one that locks it, that writes one of its rows with a scalar, or that makes a row with its first ties. Those names are one group, one domain, on the node its name falls on. A domain of several rows, a row with the rows of it (below), is on the node its root's `Id` falls on, each row of it by the field that names its root, or in the group of its roots when they are kept whole. In a program that keeps organisations apart, an organisation is one domain with every row of it, on the node its `Id` falls on; an effect outside the organisations or across them runs on the node of the organisation an argument names, or where it is called when it makes the one it touches, and reads a collection of theirs whole from a replica. A replica is placed as any name, and read on every node from the copy. `skelpy place` prints it.
- A row is made on the node that makes it: an `Id` made by `Id.new()` is drawn until it falls there.
- A call runs on the node of its domain, which its arguments name: `send(from, ...)` on the node of `from`. A window's call of a domain another node holds is sent there, at `POST /cluster/call`, and runs as the window's person, in the window's organisation; the window is answered once its node's copy holds the commit, or after two seconds. A window's calls sent on go one after another, each once the one before it is answered, so they run in the order the window made them, as on one server, though the network may carry two requests in another order. A call that was not answered, as when that node stopped once it had committed it, is sent again by its id, which runs it once, for as long as the call may take; one that never reached the node, for five seconds. It fails with `unavailable` only then, and the server log says whether the node may have run it. An operator's call made on this machine is sent on the same way, and one signed from another (`--remote`) is checked first, and then sent on when this server hosts that node, or else answered with the node to send it to. A call that touches only rows it makes runs where it is called, and a call inside an organisation on the organisation's node, whatever it touches, since its members are there.
- Each node keeps a copy of what the others hold, sent after their commits at `POST /cluster/copy`: the rows and the values each commit wrote, as they are, or all of it to a node that holds none, as one started again. A window reads its node's rows and the copy, which may be a moment old, and is sent what a copy changes as it is sent what a commit changes. It lists a collection's rows node by node, in the order of the nodes' names, so a window at any node lists them in the same order. An effect reads only what its node holds, and a replica from the copy, which may be old as a replica is.
- A job of `after` without a key, due on a node that is not its domain's, is sent there as a message with a key, by one event, and a job of `every` runs on one node: its domain's, or the node its name falls on. An `else` whose domain is another node's is sent there as a message of its own, and so is the `then` of a write to a database.
- A person is the same at every node. A device's account is on the node its token's hash falls on, and a new device is given a token whose account is on the node it came to; a node asks the node of a device it does not hold, at `POST /cluster/account`, when the window comes, and when that node does not answer the window waits and comes again. A code of `/account` is on the node it was made at, and a device that gives it at another is linked there; the codes an address gives that are not there are counted at one node, whichever nodes it gives them at, so it has as many tries as on a server alone, and a code is taken only while that node answers; the list of devices asks every node, and signing out reaches every node and closes the windows of the devices it signed out on each: it is a message of the log, as a `forget` is, so a node that is down signs them out as soon as it is back, and `/account` and `operator unlink` say that one has not answered. A device no node knows is a new person, and counts among the hundred its address brings in an hour, which each node counts for itself, as it does the sockets an address and a person hold open: an address that reaches every node has as many at each. The nodes one server hosts count them together ([the cores of a server](#the-cores-of-a-server)).
- A `forget` at one node is sent to every other, which deletes what it holds of the person and what its copy of the others holds, and `forgotten` is true when every node said it did. `skelpy forget` waits five seconds for them, and says which has not answered yet; that one forgets as soon as it is back. A command on the log of a node whose server is stopped, `call`, `forget`, or `copy`, is given the same three variables, and what it says to the other nodes is sent once that server runs; without them it is refused, as is a server. A copy a node sends after a forget is all of what it holds.
- A window decides whether its person is a member of an organisation, and whether a screen's `allow` holds, as one that reads a relation, by the rows as its node sees them, with the copy, and one in an organisation another node took away goes home when the copy comes.
- The windows of each node are shown to the others, for `presence`: each node sends what of its windows is present, when it changes and at least every ten seconds, and a window counts and sees the windows of every node at its place. The windows of a node that has not said them for thirty seconds, as one that stopped, are no longer counted. The clock, the operator, a gate, and a call another node sent are callers, not windows.
- A message whose effect's domain is on another node is handed there, at `POST /cluster/accept`. A request of one node to another is signed with an HMAC, under the key of the cluster, of the sending node's name, the name of the node it is for, the route, its time, a word used once, and the hash of the body, so a signature for one route or one node opens no other and a request caught on the way is not taken again; one not so signed, more than five minutes from the receiving node's clock, or with a word that node already took, is refused with nothing said of why. The clocks of the nodes are kept within five minutes of each other. The sender keeps it until the other node took it, or had taken it before, by its key; a duplicate there appends nothing, the messages of an intention are handed one at a time, each once the one before it was taken, wherever that one ran, and a node that does not answer is tried again, longer each time up to 10 s, or as soon as it asks something of this one, as a node that is back does. A message for an effect the other node's program does not have waits, as while the nodes are updated one by one. A node that takes a request and does not answer it is taken as not answering after 30 s, or, for a call, after as long as the call may take.
- The operator gives the list in `SKELPY_NODES`, `a=https://one.example:8080,b=https://two.example:8080`, the node a server is in `SKELPY_NODE`, or the nodes it hosts with a comma between them, and the key, at least 32 characters, in `SKELPY_CLUSTER_KEY`. A node's address is https, or on this machine. A node does not open a log that holds a row, an organisation, or a value the list places on another node: a list changed under a log is a move, which a node does not make.

### The cores of a server

A server runs its domains on one core unless it is told more: `SKELPY_CORES=4 skelpy dev app.sky`, or the same before a built server, makes it the cluster of the nodes `core-1` to `core-4`, in one process and behind one port, with no list of nodes, no key, and no certificate ([design](design/domains.md#the-cores-of-a-server)). Each core is a thread that runs the domains placed on it and keeps a log of its own, so what is said above of a node is said of a core: a row is on the core its `Id` falls on, a call runs on the core of its domain, a window is on the core of its device's account, reads the rows of the other cores from a copy that may be a moment old, and lists a collection core by core. `skelpy place app.sky --nodes core-1,core-2` says where each name is, `skelpy test --simulate --nodes 4` checks the program as four cores run it, and a program that cannot be placed on many nodes is refused, with why. Between two cores nothing goes over a network: a call for another core is handed to its thread, and what a core holds is given to the others as it is, after each of its turns.

- The log of each core is in a folder of its name inside the server's, `app.sky.log/core-1`, and the file `cores` beside them says how many there are. A row does not move from a core to another, so the count is chosen once, before the first event: a server started again with nothing said runs on as many cores as wrote its logs, and one told another count, or `SKELPY_NODES`, stops and says so. A log written on one core is not opened on several, and a program that cannot be placed on many nodes writes nothing in the folder, so it runs on one core after.
- The commands are those of any server, and are not told the cores, which the folder says. `call` runs on the core of its row. `status` says the events of all and of each, `8 events, the last at 2026-12-30T11:14:21.275Z: core-1 3, core-2 5`, with `nodes` in its `--json`, and what waits with the core it waits on. `why`, `person`, and the events an agent reads say an event by its core and its number there, `core-2 #12`, since each log numbers its own, in the order of their times; an agent that reads the events after a number names the core, `node`. `check --log` reads each log, and `forget` forgets on every core.
- `copy` makes one folder with a copy of each log and the file `cores`, and `restore` puts each back in the place of its core's, all of them or none: a copy that cannot be made ready leaves every log as it was. When the copy of any core lacks an event of its log, the logs that were there are kept together, one with no event too, each under its core's name, in `app.sky.log.replaced` beside the server's, and `skelpy restore app.sky app.sky.log.replaced` puts the server back as it was. `dev --fresh` empties the log of each core and keeps them the same way, and `--take-over` takes the log of each from the server that runs. `dev --at` shows one log at an instant, and is refused of several. Each log has the keys of its own people, `app.sky.log/core-1/keys`, which no copy holds.
- An address and a person hold as many sockets open, and an address brings as many new people in an hour, as on one core: the cores count them together.
- Under `skelpy dev`, a server on several cores runs the program it was started with, as a node of a cluster does: it is stopped and started to run another.

A server of a cluster of many may host several of its nodes, `SKELPY_NODE=a,b`, each on a thread of its own with its log in a folder of its name, `app.sky.log/a`; a node whose name is that of a file a log keeps, as `keys` and `before`, is not hosted with others. Their addresses in `SKELPY_NODES` are the server's, and a command on its logs while it is stopped is given the same variables.

## Crossing

An effect that reads or writes two rows does not compile, and neither does a call to an effect that touches a second row, nor one of a pure that finds one. One row is one transaction. Two rows are a crossing. Which row it is, the compiler reads from what the call is given: `caller`, a parameter, `orders[id]`, or a part of one, `orders[move.order]`, `orders[pair.0]`, and what an `Option` of them holds, `let some(id) = order else { return }`, by any name a `let`, an `is`, or a `match` gives it. A row found any other way, by the first of a list, is of a collection the effect holds whole ([must-lock](errors.md#must-lock)). The rows of a collection that an effect holds whole are one domain, so `effect move(from: Id, to: Id, amount: Money[eur]) locks accounts` writes both in one transaction, or neither: its calls run one after another, and on many nodes the whole collection is on one ([two-rows](errors.md#two-rows)). A call that stays on the same row runs in the caller's transaction: the chain appends one event, and a `reject` anywhere in the chain appends nothing.

### Messages

`after` with a `key` is a message to a later effect. The key is a literal `Text` or `Int`, `caller`, a parameter of the kind `Text`, `Int`, or `Id`, or a name bound by `let x = Id.new()`, kept with a hash of the canonical argument bytes. A key names one intention to one effect. It is scoped to the effect it calls: `take` with the key `anna` and `confirm` with the key `anna` are two keys. To the same effect, the same key with other arguments fails and runs `else`, so a guest's `Id` is the wrong key for a request that the same guest can make again. A fresh `Id` is a new intention. A log written before the keys were scoped keeps its keys as they were, and still loads. The same key and the same arguments are the same message, which is not sent twice. The call that sent it, made again with what it was given, is answered as it was and writes nothing; another call that sends the same message writes what it writes, and the message goes once. So what is sent again and again, each press of a button or each run of a job of `every`, has a key of its occasion, a fresh `Id`, or none, and a key that is a literal, or a row's `id`, is for what goes once: a test whose `expect` does not hold says so of each message that was not sent again before it, `press was called again with what it was given before, and what it sends go_out with the key "lamp" was sent then: the call is answered as it was, and writes nothing`. A key is never a person's value, which the log would keep as a text: key by an `Id`. The same key with different arguments fails and runs `else` once. The hash is stored, so a reload does not forget the mismatch. `else` also runs when the later effect rejects, and when the `Result` it gives is an `err`: what it had written until then is kept, as in any call. `else nothing` says that there is nothing to do then: the message is done, and an event of the clock says so. Messages from one effect run in source order. `pending` on the first effect stays until the later effect commits, or the `else` effect commits. `stop` removes a message or a job that has not run, one that waits for another system among them, whose answer then goes to nothing.

```sky fragment
after 0.ms apply(intent) key intent else undo(intent)
```

`then` names the effect that runs when the later effect took the message, as `else` names the one that runs when it refused it, or gave an `err`: `after 0.ms seats.take(course, 1) key attempt then admitted(attempt) else waiting(attempt)`. The event that takes the message sends the `then`, first in its intention, with the key `<then>|<key of the message>`: the two are one commit, so a server that stops between them sends the `then` when it starts, once. So the effect that is asked needs to know nothing of who asked: a module of seats is asked by an enrolment without importing it, and the modules do not import each other. `then` and `else` are effects of the clock, `allow caller == clock`, usually of the module that sends. A `then` that refuses is said in the server log and is not sent again, since what it follows is done; one that must undo what was taken sends that as a message of its own. `then` needs a `key`, since it follows a message that is taken once.

```sky fragment
after 0.ms seats.take(course, 1) key attempt then admitted(attempt) else waiting(attempt)
```

A message to an effect that asks no other system is delivered when the turn that sent it ends, and what it commits is written with that turn: a request that sends a message which sends another is on disk in one write, with one wait. A message that leaves the log, a write to a database, or one to an effect that asks a model, a service, or a database, goes once the commit that sent it is on disk, so nothing is done outside for a commit the log does not hold ([design](design/disk.md#a-message-that-stays-in-the-log-waits-for-no-disk-of-its-own)).

A message keeps its order within its intent, not across the program. One that neither its effect nor its `else` takes waits, longer each time up to an hour, and the server log says so, while the messages of other intents go on. A job of `after` is done when it commits, or when it is refused for good (a `reject`, a refused `allow`): the clock then writes an event of that job that changes nothing, so a restart does not run it again. One that is `busy` or over its quota waits and runs again.

A `message` is not a `view`. A screen cannot show it, and a `flow` cannot use it as its row shape. `allow` reads the whole record. The value that crosses keeps only the listed fields. A `personal` field keeps its mark. A row, a record literal, or a `view` in that position does not compile.

```sky fragment
message Credit(Order) {
  allow anyone
  id
  total
}

after 0.ms apply(Credit(orders[id])) key id else undo(id)
```

A crossing can commit its first effect on one log and the later effect on another. The first log keeps the message until the second log has recorded the key.

### Domains of several rows

Rows that are one thing are one domain, and one transaction ([design](design/domains.md#domains-of-several-rows)). `record Line of Order` says each row of `Line` belongs to a row of `Order`, by a field the compiler adds, named after the record, `order: Id`. `Order` is kept in one collection, the roots, and a record is not of itself, of a record that is of another, or of a tenant's record; a record of a record of another says the root, `record Line of Customer`. An effect works in one domain, `effect add_line(order: Id, price: Int) locks orders[order]`: the parameter is an `Id`, `orders[order]` is the root, which it reads and writes and no other row of `orders`; `lines` in it are that order's lines, read whole, walked, counted, and summed without a lock, `lines[id]` is none for another's, and a line it makes is the order's, which the server fills, so a `Line { ... }` there does not say `order`. A line of another domain is not written, and a call that writes one fails with `forbidden`. An effect that makes a root, `orders[o] <- Order { ... }` with `let o = Id.new()`, makes its first rows with it, each with a new `Id` and saying `order: o`, the one place a program writes the field. The field is written there and nowhere else: `lines[id].order <- other` does not compile. Outside its domain, a row of a domain's collections is written only as a first row of a root the effect makes, by a new `Id` and as a `Line { ... }` built in the effect, and a call that writes another, as one a pure built, fails with `forbidden`. Any other effect reaches no row of a domain's collections, and no effect locks them or the roots whole: they are each on the node of their root, and a replica reads them all. A root is dropped in its domain, `drop orders[order]` in an effect that locks it, and the rows of its domain go with it: events `close` of the clock of at most 500 rows each follow its commit at once, so no commit outgrows its bound however many rows the root had and nothing reads them in between, and a restart clears what a crash left. A call in the domain of a root that is not there, never made or dropped, writes none of its rows: it fails with `unavailable`, and the server log says the root is not there. A call in a domain holds its root's row alone and the collections of the domain with an intent, so calls in other domains run beside it. An effect of no domain may call one in a domain, `add_line(order, 5)`: it holds that domain from its start, as the effect it calls does, runs on the node of the order, and what the call wrote there is put back among the other orders' lines when it ends. Inside an organisation, a domain is a part of it, and its rows hold both fields. `skelpy map` says the domain of each effect, `works in: the domain of orders[order], with its lines`, and `skelpy place` where its rows are.

A write of a row records that row: the collection, its id, the value before, and the value after. Rows the effect did not touch are not in the event. A write of the whole of a list made from the one there, `tides <- tides + [said]`, records what it changed as well: the rows, of a collection whose rows each have an `id`, and of any other list the items at each place that changed, as they were and as they are; a map and a set, their entries ([what a write costs](design/writes.md)). A scalar write is still that scalar before and after. An older event that stored the whole collection still loads. The event of an effect that asked a database, a model, or a service and then wrote keeps what came back, in `answers`: in the order asked, the name of the secret and the answer as the program read it. An answer to a call that was sent a person's data, one that says what for, is not kept there, since a value in an effect does not say whose it is and nothing would seal it: it reaches the log where the program writes it, in a field of its person, which their `forget` clears. A replay folds the event's writes and never asks again, and a call that asked and changed nothing has no event.

`locks orders` reads every row of that collection and may write the whole collection; an effect that needs two holds each by a clause of its own, `locks orders locks stock`. It stays on this log. It is not a per-row operation, and it does not cross to another log.

`rows.sum(|r| r.total)` adds a value of each row, `rows.count(|r| r.open)` counts the rows for which it is true, and `rows.mean(|r| r.total)` is their mean; the start of a `sum` is `0` when it is not given, and each reads only the rows that a `filter` before it keeps. `declassify` publishes one of them, and not a `first` or a `last`, which is one row over a collection that the effect `locks`, when its body reads a personal field: written there or through a `let`. The rows counted are those whose value is not zero; there must be at least as many as it says, `declassify(total, 10)`, five when it says none, none may make more than half of it, and the rows of a new release must differ from those of every earlier release of that collection, whatever it added up, by none or by as many, or the call fails `too_few`; a second release of the same total over the same rows fails too. The functions of the total, and of a `filter` or a `map` before it, read the row and the state: a value the call brings, or a test of an `Id`, of a part or a text of one, of a row whole, or of whether a row is there under one, in them or in a pure they call, could single a person out and does not compile. A pure that publishes a total is held to the same, what it is given is what the call brings, and only an effect calls it: a flow, an invariant, or a screen that did would publish on its own. [What it promises](design/personal.md#what-declassify-lets-out), and what it does not, is in the design. A row is known by the key it answers to, its `id`, with its value, so one that changed differs once, as one that came or went does. A collection is released at most once a minute, through a restart too, counted from a release that committed to the time of the call; a call releases one total. A number below three or above a million does not compile ([bound](errors.md#bound)), and `skelpy map` says the number of each.

### Copies that may be old

`replica listed of price = 5` is a copy of `price` that may be old. The copy can move on its own. What is read of it is of the kind `Replica[Int]`, and what is made from it is a copy too: it is read, shown, and written into a row like any value, and reading it, or a row of a replica of a collection, is not a second row and takes no lock. It is never mixed with what it copies: no operator takes the copy on one side and `price` on the other, in an effect, a pure, or a screen, and the copy is not written back into `price`, also through a `let`, a pure, or a function. An effect takes a copy only by a parameter that says so, `effect apply(n: Replica[Int])`, which is a copy of a value it does not name: it is not written into, compared with, or combined with any value that has a replica. A row and a shared value hold what is written into them, so `Replica[...]` is written only for a parameter (`skelpy explain replica-kind`).

An effect that reads a replica says it in its header, after its parameters and beside `locks`, one name to each `reads`: `effect add(product: Id) reads catalog[product] {` reads the row of `product`, and `reads catalog` all of it, which is what a pure that reads the replica reads. The row is named by a parameter or `caller`, known before the effect runs. A replica the effect writes is current to it and is not said; one it reads and does not say, one it says and does not read, and a `reads` of a `shared` that is not a replica do not compile (`skelpy explain replica-read`). The map says what each effect reads of a copy, and the event keeps the position of the log it read the copy at, as it does for whatever it reads.

A field of a view may be read from a row of a replica: `price = catalog[product].price` among the fields of `view LineRow(Line)` sends each line with the price of its product in the copy, as an `Option`, `none` while the copy has no such row. `product` is a field of the row that the view shows, an `Id` and not personal, and `price` is a field that a view of the replica's record shows to `anyone`, so a window learns nothing that it could not see. The copy says what its rows are, `replica catalog of products` with `shared products: List[Product] = []`. When the copy moves, every window with such a flow is sent it again. Which rows a window gets, and their order, never depend on a copy that may be old: a flow does not filter or sort by such a field. A screen does not compare it with what it copies, shown through another flow (`skelpy explain replica-field`).

### What is forgotten

A forgotten value is read as the empty value of its kind: `""` for a `Text`, `0` of its kind for a number, `0` of its currency for a `Money`, `0.s` for a `Duration`, `false`, `none`, `[]`, an empty map or set, and no bytes, so a count, a sum, or a comparison goes on without it; one of a kind with no empty value, an `Id`, a `Time`, a `Date`, a `TimeOfDay`, a `Zone`, a `Zoned`, a tuple, a `Result`, a tag, or a record, shows as nothing. It stops nothing either: it is equal to no value, and before and after none, so `people.count(|p| p.born < day)` counts the others; what is worked out of it, `born.year()`, is as unknown; a sum and a mean go on without it; `min_by` and `max_by` take a row that has the field before one whose field is gone; and it is a key of no map and no set. `forget` clears a `personal` value on this log, including a message that has not been delivered, and what the log keeps of each call that wrote, sent, or gave back something of the person's, in it or in an effect it called: its arguments, its result, and what other systems answered it are theirs ([design](design/personal.md#what-the-log-keeps-of-a-call)). When the call was of several people, a forget of one clears them. A call of the person's that waits, behind another or for another system, ends `unavailable`, so it brings nothing of them back. A copy already committed on another log is cleared by a deletion sent to that log. `forgotten caller` is true only when the local index is empty and every delivered copy has been confirmed deleted. Until that acknowledgement, `forgotten` is false, even when the text on this log is already gone. A dropped deletion stays pending and is delivered again. A duplicate does not append a second event. A node that never answers leaves `forgotten` false. A file written by `skelpy copy` is not rewritten, and holds nothing of a forgotten person that can be read, since their key is gone.

Each person has a key, and the log keeps every `personal` value of theirs sealed with it (AES-256-GCM): an event, a checkpoint, a message waiting, and the hash of a crossing's arguments. The keys are kept in the log's folder, in `keys`, readable by its owner only, and not in its frames or in a copy, so a copy of the log holds a person's values only as long as that file holds their key. `forget` deletes the key, once the event of the forget is on disk, so every copy and backup of the log made before it holds nothing of the person that can be read. A key made for a new person is written with the commits of its turn, before them. A log written by 0.3, which kept the keys and the values in itself, is written again sealed when it is opened, and its keys go to `keys`. So is one of 0.6.0 or before that holds something of a person's, whose events kept what a call was given as it was: `skelpy check --log` says how many do, and the server that seals them says so. A copy made before still holds them, so make a new one and delete it ([design](design/personal.md#a-log-written-before)). The file of keys is backed up apart from a copy of the log, `<file.sky>.log/keys`: a log without it does not open ([the keys that are not there](spec/log.md#the-keys-that-are-not-there)), and `skelpy check --log` says how many people a backup taken before they came lacks. One taken before a forget holds that person's key, which is deleted again when the file is put back beside a log that forgot them.
