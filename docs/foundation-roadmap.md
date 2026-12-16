# Foundation roadmap

The order in which [the foundation](design/foundation.md) is built: Skelpy in Rust, on a runtime of its own, for any client, with the rules too rigid made flexible by declaration. The design says what and why; this file says in which order, what each step ports or adds, and when it is done. It is the plan of [roadmap](roadmap.md) phase 7, which points here.

## How it is followed

- **One step at a time, in order.** A step starts when the steps it needs are done. A step is done when its *Done when* holds in CI on Linux, Windows, and macOS, and not before.
- **The TypeScript build keeps working until the switch.** `bun test` and CI stay green on every commit. A bug found while porting is a bug of both builds: it is fixed in TypeScript in the same commit, with a case of the conformance suite, so the suite stays the truth.
- **No behaviour changes before the switch.** Stage B ports; it does not improve. What Skelpy does differently comes in stages C and after, each a step with its tests, its documentation, and its line in the changelog.
- **The documentation follows the code.** A step changes the reference, the guide, the limits, and the designs it touches in the same commit, as every change does today.
- **The status below is updated in the commit that changes it,** with the day a step was done.
- **No release before the switch.** What is on `main` today, 6.1 to 6.3, is released with the first build in Rust, which is 0.6.0. After it, each stage may end with a release; each release waits for the owner's yes.

## Where the code lives

- `crates/` is a Cargo workspace at the root, beside `src/` until the switch: `skelpy-core`, `skelpy-runtime`, `skelpy-server`, `skelpy-client`, and `skelpy`, the command. The toolchain is pinned in `rust-toolchain.toml`.
- `conformance/` holds the suite: its cases as files, and its runner, written in Rust, which runs whichever `skelpy` it is given.
- The specifications, the grammar, the bytes of a value, the log, and the protocols, are in a folder `spec` of `docs`, which A4 makes.
- At the switch `src/`, `package.json`, and Bun leave the repository.

## Status

| Step | | Status |
| --- | --- | --- |
| A1 | The workspace and CI | Done, 15 December 2026 |
| A2 | The conformance runner | Done, 15 December 2026 |
| A3 | The conformance cases | Done, 15 December 2026 |
| A4 | The specifications | Done, 15 December 2026: [the bytes of a value](spec/values.md), [the grammar](spec/grammar.md), [the log](spec/log.md), [the generator of a seed](spec/seed.md), and [the protocols](spec/protocols.md); in CI, Lark and llama.cpp read every program of the cases with the published grammars, as the grammar does |
| B1 | Values and their bytes | Done, 15 December 2026: `crates/skelpy-core/src/value/`; the logs kept in SQLite decode with B5, which reads SQLite |
| B2 | The syntax | Done, 15 December 2026: `crates/skelpy-core/src/syntax/`; the pieces of code of a view for `skelpy move` come with the tools (B10) |
| B3 | The checker | Done: the checker, the kinds of values from outside, the places of domains, its mistakes with their edits and as JSON, and the reading of a program's files, its modules, views, texts, files a view imports, and packages held to their lock (`crates/skelpy-core/src/check/`, `errors/`, and `package/`); `skelpy check`, `--json`, and `--fix` with the move of screens of nodes to views, and `skelpy place` (`crates/skelpy/`); every step of the cases that runs `check` or `place` passes against it (`--steps check,place`, in CI), but `check --log`, which reads a log and is held with B6, `place --nodes`, which hashes a group to a node and is held with B6, and a flow whose earlier steps are commands of B10 |
| B4 | The evaluator | Done, 15 December 2026: `crates/skelpy-core/src/eval/`, a virtual machine of bytecode to which each pure is compiled once, and each expression a server or a window asks for, with its hooks for what the server and the window give; a value is three words, and a text, a list, a record, and a person's value are shared by the values that hold them, so a copy of the state is a count (`crates/skelpy-core/src/value/`); [what the evaluator gives](../conformance/spec/eval.jsonl) of every program of the cases, held by `crates/skelpy-runtime/tests/eval.rs`; the test blocks moved to B6 |
| B5 | The log | Done, 15 December 2026: the store of the Rust build ([design](design/storage.md#the-store-of-the-rust-build), [bytes](spec/log.md#the-store)), with its segments, index, checkpoints, keys deleted where they are, the forgets begun, the lock, a forget that writes again only what it changes, and copies, held against a crash at every byte of a commit; the logs of the first build read, in SQLite with its write-ahead log and in the file, each person's value opened with its key, and taken over into the store; the events, the rows they change, the messages and jobs they leave, the checkpoints, and the renames (`crates/skelpy-core/src/log/`, `crates/skelpy-runtime/src/log/`), held by [what the first build reads of every log](../conformance/spec/logs.jsonl) and `crates/skelpy-runtime/tests/store.rs`; the journal moved to B6, and the commands to B10 |
| B6 | The runtime | Done, 16 December 2026: a list is persistent and indexed by the key each row answers to, and by a field when asked, a B-tree whose changes share all they do not change, so a row of a collection is read, written, or dropped at the cost of its path, and a copy of the state is a count (`crates/skelpy-core/src/value/tree.rs`, `list.rs`); the world (`crates/skelpy-runtime/src/world/`): each effect, test, invariant, and job compiled once to statements whose names are places in a frame, the calls with their `allow`, their queue, and their quotas, a commit sealed and written as the rows it touched, the messages of `after` with their keys, `then`, and `else`, the jobs of `after` and of `every` by a period and at a time of day, on one table of when the clocks of each zone change that both builds read ([its case](../conformance/cases/flows/command/daily)), `forget` where the marks are, the organisations with their rows found by the index of their field, the windows and where they go, what each window is sent, its snapshot and its patches with its flows, their rows in one order the same on every system, the window it scrolled to, and their changes as deltas, its totals, its presence, its texts, and what caused a patch under `skelpy dev`, a window hidden, woken, or connected again sent what changed since the place in the log it was sent, a window's call answered again by its id and never run twice, held until its answer is sent, and run when the queue lets it, and a secret verified, held by [what the first build does with every program of the cases](../conformance/spec/world.jsonl) but those that reach a database, a model, or a service (B7), and the tests with their invariants; a world started again from its log, as a server that stopped; a log read as a server opens it, its schema with the hashes of its migrations as the first build wrote them ([the record](../conformance/spec/schema.jsonl)), what it holds that the program would lose, and `skelpy check --log`; the node of a domain among the nodes of a cluster, and `skelpy place --nodes` ([its case](../conformance/cases/flows/command/place)); `skelpy test` and `skelpy test --simulate` with `--runs` and `--seed`, held in CI by every case of a test but those of a database or a service (B7) and of a flow whose earlier steps are commands of B10. a world kept on its store (`crates/skelpy-runtime/src/world/disk.rs`): made, opened, or taken over from a log of the first build, each commit's event appended sealed and made durable before it is answered, with the keys of its people before it, a forget that writes again the events it cleared where they are and deletes its people's keys once the log holds it, finished when a crash came between the two, and a store looked at by `check --log` without being written, each program of the record replayed on its store as in memory and opened again as it was (`crates/skelpy-runtime/tests/disk.rs`); its checkpoints, written between turns every thousand events and opened from, the events before one read from the store when its history is asked for and cleared there by a forget, and a window that comes back from before the checkpoint a world opened from sent its screen whole (`crates/skelpy-runtime/src/world/checkpoint.rs`). and a node of a cluster with the network between the nodes in one process, a call and a message routed to the node of their domain, the copy of the other nodes and their windows, a person and a `forget` on every node, and `skelpy test --simulate --nodes`, held by [what the first build does with every test of the cases on two and on three nodes](../conformance/spec/cluster.jsonl) (`crates/skelpy-runtime/src/world/node.rs`, `network.rs`). What reaches a database, a model, or a service, and the four cases CI leaves out for it, is held with B7 |
| B7 | Databases and other systems | Done, 16 December 2026: what a program reaches (`crates/skelpy-runtime/src/outside/`): the database of tests in memory, `connect("memory://...")`, read and written by its forms of SQL; a file of SQLite, its engine compiled into the binary, read through a handle that only reads and written once by its key in a transaction of its own, and a test's database of its own, `database shop "..."`; a row read as the record a query names, and the stand-ins of a model and a service, with their answers read as the kind a call names; a write sent through the outbox to its database, as many at once as it takes, with its `then` and its `else`; and a service asked to delete a person; PostgreSQL in its own protocol, with SCRAM, its values sent as text and its columns read by their kinds, a write once by its key in a transaction; MySQL in its own protocol, its statements prepared and its rows read in its binary form, with `caching_sha2_password` and the password sealed with the server's key when there is no TLS; and `check --db`, which asks SQLite, PostgreSQL, and MySQL of each statement ([the cases of databases](../conformance/README.md#the-databases)). a model asked through the Messages API and a service over HTTP (`outside/http.rs`), with TLS of AWS-LC, its exchange of keys safe after quantum computers too, and the certificates the system trusts, a redirect refused as its status, a busy or unreachable system asked again twice for a model asked and a path read, an answer bounded to 64 KiB, each client made once with its key and its connections kept, and a service asked by a forget to delete a person until it says it did. TLS to PostgreSQL and MySQL in each mode of `sslmode`, held to the system's authorities or to the one `sslrootcert` names, with the same words as the first build for a certificate refused ([the cases of TLS](../conformance/README.md#the-databases)). The cases of SQLite, of PostgreSQL, of MySQL, and of TLS pass against both builds in CI, the stand-ins by every program of [the record](../conformance/spec/world.jsonl) but the seven that reach a server of PostgreSQL or MySQL, which the first build waits for, and the first build's tests of SQLite and of a service's answers are ported (`crates/skelpy-runtime/tests/sqlite.rs`, `http.rs`). A call to another system is asked at once, and the world waits for it: B8 waits for it off the world, as the first build does |
| B8 | The server | Done, 16 December 2026 (`crates/skelpy-server/`): one thread holds the world and runs what each request and each frame of a window asks of it, one after another, and the network is served by tasks of tokio, HTTP/1.1 with hyper and the windows' sockets with tungstenite, each window written to by a task of its own, as a slow network would under `--slow`; `skelpy dev` of the Rust build serves a program with its log beside it. Its routes answer as the first build's, byte for byte: the page and its stylesheets, the files the views import while their bytes have the hash of their address, the screens, the browser's runtime, which the build carries (`crates/skelpy-server/runtime.js`, the first build's client as it bundles it, written by `bun scripts/runtime.ts` and held current by `test/runtime.test.ts`), the person of a device and its posts, the gates, and the windows' frames; a call of a window that waits behind another is answered when it runs. A world holds its log's lock while it has the log open, which the store had and no world took, so a second process that opens the log is refused, saying which process holds it; a server says in the log's `holder` where its operator's route answers and the port on which it hands the log over. The operator's route answers a call, signed with an operator key from another machine and checked by its HMAC, its time, and its nonce, the reads of an agent, `state`, `events`, `logs`, `windows`, and `why`, a code for the operator's window, and a copy of the log; and `--take-over` hands the log to a new version, which the old one lets go of once what runs has ended, takes back when the new one cannot open it, and, once it did, stops listening, closes its windows so they connect to the new one, and sends on what came meanwhile. The commands that ask it came with it: `call`, through the server that holds the log, at another address signed with `SKELPY_OPERATOR_KEY`, or on the log; `operator link` and `unlink`; and `why` of a value, from what the log says made it (`crates/skelpy-core/src/log/why.rs`), which `why` with a screen joins in B10. A refusal of an `allow` is said in the log of a world whose clock runs, which no world of the Rust build said, since none had a clock. Every case of `flows/server` passes against it in CI, the nodes of a cluster with them, with every flow whose commands it has. A call of a window or of the operator that asks a database over the network, a model, or a service waits for it off the world: what it asked is done on a thread of its own while the world runs the other calls, and the call is run again with every answer it has, as the first build runs it, and answered when it ends (`crates/skelpy-server/tests/waits.rs`); so the seven programs of [the record](../conformance/spec/world.jsonl) that reach a server of PostgreSQL or MySQL are held by it too, and the record of a cluster and the store's test take them. The commits of a turn are written with one wait for the disk, and nothing of them goes out before; a server that says no cause, a built one, sends them to each window as one patch, and a window's answer after it (`tests/turns.rs`). A server under 50 windows that each call once the call before is answered, on this machine with the client on the same two cores (`cargo run --release -p skelpy-server --example load`): `skelpy dev`, a patch for each commit as the first build sends it, 3 600 calls a second against the first build's 1 500, and a built server's one patch a turn 14 000; one window alone 3 500 against 590. Measuring it found the first build lost calls under that load, which it no longer does. A job of the clock, a day's run of `every`, and a gate's call wait off the world too, a job staying a job until its call ends, and a gate's sender answered then; and a write sent through the outbox to PostgreSQL or MySQL, or a delete a forget asks of a service, goes off the world, holding back the later messages of its intention until it is answered (`tests/postgres.rs`, in the job of PostgreSQL). The clock wakes only for what is due later, so a message held by a write in flight, or by an effect another call holds, is tried again at the end of each turn and not by a clock that spins. What is done off the world takes a connection of a pool of up to ten to each database, made when none is free, waited for when all are taken, and closed when it failed. A message with a key never runs an effect that waits, which the checker holds, so of what a message does only its write to a database, or the delete a forget asks of a service, asks another system, and that goes off the world; one taken again while its `then` or `else` waits behind a full queue is not sent to the database again. Of the calls of an input that calls as it is typed, only the last runs, once the typing pauses, and the earlier are answered at once as done (`tests/live.rs`): run then, and not parked with what it took of the queue as the first build parks it, so a call typed holds no other while the window types. `--at` shows the state as it was at an instant, read as the first build reads one, a time without a zone in the machine's own: the log read without its lock, its events folded to that instant, and a world that keeps no log and whose clock does not run. A server is a node of a cluster with `SKELPY_NODES`, `SKELPY_NODE`, and `SKELPY_CLUSTER_KEY`, as in the first build and on the same routes, signed the same way, so a node of either build is a node of the same cluster (`tests/cluster.rs`, and the cluster's flow): a call of a window or of the operator whose domain another node holds is sent there, a window's one after another, and answered once this node's copy holds what it committed; the messages, the copies, and the windows go to the others from a loop woken by each commit rather than by the clock alone, over connections kept open; and the account of a device is on the node its token's hash falls on, asked once by the others. A gate's message that reaches a node that does not hold its effect's domain is sent on to the node that does, with its key, and taken there once for it, in both builds (`flows/server/cluster-gates`); a gate now has the same identity on every node and in every log, as the clock and the operator have, where each log gave it one of its own, which a node a message was sent on to would not have called it as. TLS is served with the deployment's certificate, `SKELPY_TLS_CERT` and `SKELPY_TLS_KEY`, the page, the routes, and the windows' sockets, its cookie `Secure`, with rustls and the cryptography of AWS-LC, its exchange of keys safe after quantum computers too; a certificate renewed in its files is served from the next connection without a stop, one that cannot be read leaving the one before, and a handshake not finished in ten seconds lets the connection go (`tests/tls.rs`); a new version that takes the log over is sent what came meanwhile over TLS too, taking only the certificate the server serves. The nodes speak TLS to each other when their address says https, holding the certificates to the authorities the system trusts and to those of `SKELPY_CLUSTER_CA`. The first build serves no TLS, and is put behind a proxy that does. |
| B9 | The browser's client | Not started |
| B10 | The tools | Begun, 16 December 2026 (`crates/skelpy/`): `map`, with `--json`, `--diff`, and `--field`, `surface`, and `processing`, each as the first build says it, so every case of the suite passes against the Rust build but the 21 of the commands it does not have yet, and CI runs them all. The readers of a field are ordered by their characters in both builds, where the first build ordered them as the system's language does, which another system could order otherwise. Next: `graph` and `person`, which the examples, the projects, and the logs run; then `explain`, `agents`, `move`, the packages, and `mcp` |
| B11 | The benchmarks | Begun, 16 December 2026, before B8, so the server is built on a world that is fast: `crates/skelpy-runtime/benches/world.rs` measures the world of the Rust build on the programs of `bench/commit.ts`, `fanout.ts`, `outbox.ts`, `tenant.ts`, `mine.ts`, `personal.ts`, `disk.ts`, `open.ts`, and `compute.ts`, a report over the rows of a collection, which the first build has now too, each at a small and a large state, and CI runs it beside them. The window of a flow is worked out once for the windows that see the same, kept past a change its rows did not reach by the mark the index of its field gives the rows under a key, read through that index when its condition names a field equal to what the window holds, and read page by page through an index of the flow's order, carried by each change, when it does not, stopping at the window's end; the rows of a sort are put in order by keys worked out once for each, and only those that come first; a window's delta is keyed by values and not by texts, nothing of a person's is copied for a window that holds none, and the maps of what runs are hashed with foldhash; a store writes only the keys made since its last commit, and waits for the disk once a commit when none was; and a log opens with the names of its records read once for the whole log, each person's sealing key worked out once, and hex written from a table. On this machine, the median of each against the first build's: a commit 0.002 ms against 0.008–0.038; a row reaching 300 windows 0.33–0.41 ms against 1.7–2.2; a checkout of 10 messages with 21 000 waiting 0.05 ms against 0.13; a call among 20 000 rows sent to 100 windows 0.14 ms against 29, and in 100 organisations 0.89 ms against 8.6; 300 windows of a person each 0.8–1.4 ms against 10.4–11.4; a commit of a person's field 0.010 ms against 0.117; a commit that waits for its own fsync 0.06 ms against 2.1; a log of 8 000 events opened in 54 ms against 180, and of 32 000 in 356 ms against 755. A report over 100 000 rows 120 ms against 806, with a count and a sum that no `declassify` releases worked out as the rows go by, keeping none, and the rows of one hashed only when a `declassify` asks for them. A commit that shares its fsync with the others ready with it waits for the server of B8, which has them. `bench/store.ts` measured the store of the first build against SQLite to choose one, and has no counterpart in the Rust build, whose store is its own. Next: `bench/query.ts`, a call that waits for a database, once B8 waits for it off the world; and the rows in memory, a record in one allocation with its names shared by their place, so a report that outgrows the processor's caches reads fewer of them |
| B12 | The switch, 0.6.0 | Not started |
| C1 | Kinds always known | Not started |
| C2 | A name made again | Not started |
| C3 | Domains of several rows | Not started |
| C4 | An effect that waits and then writes | Not started |
| C5 | The log archived | Not started |
| C6 | The program's bounds | Not started |
| D1 | Kinds of numbers | Not started |
| D2 | Kinds of data | Not started |
| D3 | `Result`, `?`, and `match` | Not started |
| D4 | Pures that compute | Not started |
| D5 | Generics and interfaces | Not started |
| D6 | The standard library | Not started |
| D7 | Tests for all values, `bench`, and `doc` | Not started |
| E1 | Persistent collections | Not started |
| E2 | A thread for each core | Not started |
| E3 | The disk | Not started |
| E4 | The comparison | Not started |
| F1 | Authenticators | Not started |
| F2 | Systems as callers | Not started |
| G1 | The protocol of data | Not started |
| G2 | The client library | Not started |
| G3 | Clients made from the program | Not started |
| G4 | Offline (roadmap 6.4) | Not started |
| H1 | Native functions | Not started |
| H2 | Native systems | Not started |
| H3 | The runtime as a library | Not started |
| I1 | The language server and the formatter | Not started |
| I2 | The debugger that replays | Not started |
| J1 | Machine code | Not started |

## Stage A. The ground

Nothing is ported until the behaviour it must keep can be measured from outside.

**A1. The workspace and CI.** The crates, empty, in a workspace that builds and tests on the three systems in CI, with `cargo fmt`, `clippy` with warnings as errors, and a check of the licences of every crate used. *Done when:* CI builds and tests the workspace on Linux, Windows, and macOS beside the TypeScript jobs.

**A2. The conformance runner.** A case is a folder: the program's files, the command or the requests, and what must come back, standard output and error, the exit code, files, the bytes of a protocol. The runner, in Rust, runs a case against the `skelpy` it is given, the TypeScript build through a script that starts it, and compares, with what differs on every run named and set aside: a time, an `Id`, a port, a token. *Done when:* the runner runs a first case against the TypeScript build in CI, and says a difference with the line where it is.

**A3. The conformance cases.** The behaviour of today, written as cases, by area:

- `check`: each kind of mistake and its page, the edits of `--fix`, and every program of `examples/` and `projects/` with what `check --json` gives.
- `test` and `--simulate`: the tests of the projects, and the steps of given seeds, which must be the same in both builds, since the generator of a seed is specified (A4).
- The tools: `map`, `surface`, `why`, `processing`, `security`, `person`, `place`, `move`, `agents`, and `explain`, as JSON and as text, on the examples and the projects.
- The log: logs of format 1, of format 2, and in SQLite, written by the TypeScript build, with their keys, kept in the repository, opened, read by `why` and `person`, forgotten, copied, and restored; `check --log` on each.
- The protocols: a window's session recorded as the frames it sends and receives, the operator's route, the gates, the account's routes, the nodes of a cluster, `--take-over`, and MCP, each as the bytes or the JSON that cross.
- The browser: the scripts of `scripts/` and of each project, made to run against any `skelpy`.

Each file of `test/` is read for what it holds: a behaviour becomes a case, and what only tests the inside of the TypeScript code is listed as such, with the reason, in `conformance/README.md`. *Done when:* the TypeScript build passes every case in CI, and every test file is accounted for.

**A4. The specifications.** In the folder `spec` of `docs`: the grammar, written once, from which the published grammars for constrained decoding, GBNF and Lark, are made and checked against the parser (roadmap 6.5); the bytes of a value; the log in each of its formats, with the checkpoint and the keys; the protocols with their versions; and the generator of a seed. The reference stays the meaning. *Done when:* each is written, and the grammar's published forms parse every program of the cases.

## Stage B. The port

Each step ports what it names, with the structure of [the foundation](design/foundation.md#the-parts), and is held by the cases of its area and by the tests of the TypeScript build that reach that code from inside, ported with it to the same assertions ([what each test holds](../conformance/README.md#what-each-test-of-the-typescript-build-holds)). A step is done when both pass. The files named are those of today.

**B1. Values and their bytes.** `src/value/`: values, the codec, JSON, personal values, deltas, and the names of kinds, in `skelpy-core`. What of `src/value/` asks the program goes with the step that knows it: the kinds of a value against the program's types, of a call's arguments, a window's values, and the words of `skelpy call` (`kind.ts`), with the checker (B3), which gives the marks of a person's fields to the sealing of a value; and the places of the rows of a list (`rows.ts`), the sealing of a list against the one before it, and the bytes a patch shares, with the runtime (B6). *Done when:* every example of [the bytes of a value](spec/values.md) is read as its value and written to the same bytes, and every frame of the logs of A3 kept in the file form decodes and is written to the same bytes; those kept in SQLite decode with B5.

**B2. The syntax.** `src/syntax/`: the lexer, the parser, the views (`.skyview`), and how an expression is shown. *Done when:* every program of the cases parses, the mistakes of syntax are the same, at the same place, and the parser agrees with [the grammar](spec/grammar.md) as `test/grammar.test.ts` holds it: `conformance/spec/syntax.jsonl` records what the TypeScript parser reads of each program of the cases and of the texts the grammar writes at random, and the parser in Rust reads the same. A program may nest 200 deep in any build, so a program is read on a stack of its own, of the size that takes.

**B3. The checker.** `src/check/` and `src/errors/`, and `src/value/kind.ts`: names, modules, kinds and the kinds of values from outside, effects, personal values and purposes, organisations, relations, shapes, places, schema, the screens and their components, and the mistakes with their pages and edits. *Done when:* every `check` case passes, but `check --log`, which reads a log with the runtime and is held with B6.

**B4. The evaluator.** `src/eval/`, on a virtual machine of bytecode. The test blocks, their invariants, and `--simulate` go with the runtime (B6): a line of a test runs the statements an effect runs, opens sessions, calls effects, and reaches databases, so a test that passes needs the runtime whole. *Done when:* [what the evaluator gives](../conformance/spec/eval.jsonl) is what the machine gives: of each program of the cases that compiles, the value each shared starts with, and each pure called ten times, as a server calls it, on arguments made from the kinds of its parameters, the first call on the first of each kind's values and the second on the last, and the rest at random from a seed, with what a call that stops says; and the tests of the TypeScript build that read the evaluator from inside are ported with it.

**B5. The log.** `src/log/`: the file of 0.3, SQLite, the keys of the people, the outbox, the renames, the checkpoints, and the lock. The Rust build keeps the log in a store of its own, and reads the logs of SQLite and the file to take them over ([the store of the Rust build](design/storage.md#the-store-of-the-rust-build)). The journal of `src/runtime/journal/`, which reads a log into a program's state, with its starts, migrations, and renames, and writes the program's commits, goes with the runtime (B6), and `copy`, `restore`, and `forget` with the commands (B10). *Done when:* every log of the cases, and of `conformance/spec/logs/`, reads as the first build reads it: its bytes, its frames, each person's value opened, its events, the rows they write, the messages and jobs they leave, its checkpoints read and written back, and its events read under other names ([the record](../conformance/spec/logs.jsonl)); each is taken over into the store with its keys; and the store loses, of a crash at any byte, only the commit it cut, says damage and does not read past it, passes over a checkpoint that does not read, writes again only the segments a forget changes, opens a copy as itself, and deletes a key where it is.

**B6. The runtime.** `src/runtime/`, and `src/value/rows.ts`, and `check --log` and `place --nodes`, which read a log and hash a group to a node: the state and the calls, their admission and their queue, the statements, the crossings, the sessions with their flows, patches, presence, and surfaces, organisations, the cluster and its network, the simulation, the calendar, and queries, and the test blocks with their invariants, and the journal of `src/runtime/journal/`, which reads a log into a program's state and writes its commits to the store; `World` is split by these concerns. A collection of the state is kept as rows that a write shares with the collection before it, with an index of their keys carried from one to the next, so that a write and a read by key cost the rows they touch and not the rows the collection holds, and what a window is sent is found from what the two share. *Done when:* every case that runs a program gives the same outcomes, the same events, and the same patches, every `test` case passes, and `--simulate` with every seed of the cases gives the same steps.

**B7. Databases and other systems.** `src/db/` and `src/outside/`: SQLite, PostgreSQL, and MySQL, `check --db`, models, and services. *Done when:* the cases of databases pass against the three in CI, and those of models and services against their stand-ins.

**B8. The server.** `src/serve/` but the command: HTTP and the windows' sockets, TLS, the routes and their limits, the account, the operator, the gates, the nodes of a cluster, and `--take-over`. *Done when:* every case of the protocols passes byte for byte.

**B9. The browser's client.** `src/client/`: in Rust built to WebAssembly, with the small layer of JavaScript that puts a view on the page and gives the core the browser's events; a pure previewed in a window runs the core. *Done when:* the scripts of A3 pass in Chromium, Firefox, and WebKit against the Rust build.

**B10. The tools.** `src/tools/`, `src/package/`, and the command of `src/serve/cli.ts`: every command, `mcp`, and `build`, which makes a server one file by joining the program to the binary of the runtime, so no compiler is needed where it is built. *Done when:* every case passes against the Rust build.

**B11. The benchmarks.** The measures of `bench/` run against both builds, with the same programs and loads. *Done when:* each runs on both in CI, and none is slower in Rust.

**B12. The switch, 0.6.0.** The Rust build becomes `skelpy`: one binary for each system, from the releases' page and the installers. `src/`, `package.json`, and Bun leave; the documentation says how to install and run the new binary; `design-limits.md` says the decided rules apply from the next steps. *Done when:* the whole suite passes against the Rust build on the three systems, every log opens, B11 holds, and the owner says yes to the release.

## Stage C. The rules made flexible

Each change is declared where it applies, said by `skelpy map` and the security report, and tested twice: what the declaration allows, and that a program which does not declare it is held as before ([design limits](design-limits.md#decided-for-the-new-base)).

**C1. Kinds always known (rule 17).** Every kind found by inference; a program that relied on an open kind is told where, and `check --fix` writes it. First, since every step after it builds on kinds that are known.

**C2. A name made again (rule 11).** A local declared again, as in Rust.

**C3. Domains of several rows (rule 1).** Rows grouped into a domain by declaration; an effect writes any rows of one domain in one transaction; placed on nodes and cores as a domain is.

**C4. An effect that waits and then writes (rule 6).** The wait before the transaction opens, what came back kept in the event, no row held while it waits.

**C5. The log archived (rule 4).** Old segments moved to an archive, each sealed by the hash of the one before it, and a retention the program declares for events with nothing personal in them.

**C6. The program's bounds (rules 8 and 18).** The numbers written where they apply; a flow that pages past 100 rows; the threshold of a `declassify`, never below three.

## Stage D. The language

**D1. Kinds of numbers.** `Float`, the same on every machine with Skelpy's own functions; `Decimal`; integers of a fixed size, `i8` to `i128`, `u8` to `u128`; bit operations.

**D2. Kinds of data.** `Map`, `Set`, `Bytes`, tuples, `Date`, `Duration`, and times in a zone, with the zones' data in the binary.

**D3. `Result`, `?`, and `match`.** A match that does not compile when a case is missing.

**D4. Pures that compute.** Loops, recursion, and functions given and taken, within a budget of steps the runtime counts.

**D5. Generics and interfaces.** Records, enums, and pures that take kinds; an `interface`, and a pure that asks for one.

**D6. The standard library.** Text with formatting and regular expressions in linear time, collections, numbers, dates and zones, JSON, hashes, and signatures.

**D7. Tests for all values, `bench`, and `doc`.** A property tried with values `--simulate` chooses and reduced to the smallest that fails; `bench` blocks; comments made into pages.

## Stage E. A fast runtime

**E1. Persistent collections.** A write makes a new version that shares what did not change, so a call that changes one row copies one row.

**E2. A thread for each core.** Domains placed on cores as on nodes, with nothing locked between them.

**E3. The disk.** `io_uring` on Linux, and values read without copying their bytes.

**E4. The comparison.** The programs of `projects/` written also in Node with PostgreSQL, Elixir with Phoenix, and Rust with axum and SQLite; the same load against each, with the method and the results published.

## Stage F. Identity

**F1. Authenticators.** Sessions in a cookie or a header, tokens and signed keys for machines, client certificates; credentials kept by hash or fingerprint, taken away by an event.

**F2. Systems as callers.** `system billing` in the program, its credentials in the deployment, `allow caller == billing`, and the map and the security report saying how each caller proves who it is.

## Stage G. Any client

**G1. The protocol of data.** Its first layer, for a client that draws in its own way, specified and versioned; a screen with no template.

**G2. The client library.** `skelpy-client`, in Rust: the connection, the calls and their ids, the core for previews; with bindings for Swift and Kotlin, and WebAssembly for the browser, which then uses it too.

**G3. Clients made from the program.** `skelpy client <language>`; a terminal client and a phone's application as the proof.

**G4. Offline (roadmap 6.4).** A client keeps what its views gave it and the calls made while offline; the server runs each behind the same `allow`, and a refusal comes back as a refusal.

## Stage H. Rust beneath Skelpy

**H1. Native functions.** Pure functions in Rust, behind a fence of kinds, with crates as their packages.

**H2. Native systems.** Devices, ports, pins, files, and GPUs, declared with what they may do, asked from an effect, what they give kept in the event, and a stand-in in tests.

**H3. The runtime as a library.** A Rust library with a C interface and a typed interface made from the program, on x86 and ARM and in WebAssembly.

## Stage I. The tools of a language

**I1. The language server and the formatter.** Mistakes, completion, renaming, and the map in any editor; one way to lay out a program.

**I2. The debugger that replays.** A program stepped through its log, forward and back, event by event.

## Stage J. Machine code

**J1. Machine code.** Effects and pures compiled with Cranelift in the build of a server, held by the whole suite and measured by E4.
