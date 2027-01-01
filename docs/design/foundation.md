# A foundation of its own

Status: built in part; stages A to D of its roadmap are built, and E but for its last step: the workspace, the conformance suite, the specifications, and the port, whose switch made the Rust build `skelpy` on 17 December 2026, released as 0.6.0, then the rules made flexible, the language, and the runtime made fast, on `main`; the stages after are designed. For the [roadmap](../roadmap.md)'s phase 7, built in the order of the [foundation roadmap](../foundation-roadmap.md). The choices below were made with the owner on 15 December 2026, who left the details of the language and of the machine to this design:

- Skelpy is written in Rust, on a runtime of its own, and runs on no other language's runtime. It is meant to be as fast as any stack that does what it does, measured, and to run wherever Rust runs.
- A program is reached by any client, an application on a phone or a computer, a terminal, another system, a device, and not only by a browser. It stays the same kind of program.
- Identity has, beside the browser's session, tokens and keys for machines and client certificates (mTLS), from the first release of the new base.
- A rule that is too rigid is made flexible by declaration, never in silence: by default every guarantee holds, a program that needs more says so where it needs it, and the compiler, `skelpy map`, and the security report say where a guarantee does not hold, as `unsafe` does in Rust. The audit below says which rules.
- Nothing is released before the switch: what is on `main` is released with the first build in Rust, 0.6.0.

## Why

When this was decided, Skelpy was about 32,000 lines of TypeScript, with 20,000 more of tests and scripts, run by Bun 1.4.5. Bun served HTTP and the windows' sockets (`Bun.serve`), opened SQLite (`bun:sqlite`), spoke to PostgreSQL and MySQL (`Bun.SQL`), bundled the browser's runtime (`Bun.build`), and made a server one file (`bun build --compile`). A built server carried a JavaScript engine inside it.

That is five weaknesses for a language whose promises are about data that lasts:

- **It depends on another language.** Skelpy's guarantees end where Bun's behaviour begins: a socket, a file synced, a number parsed. A bug or a change there is Skelpy's, and Skelpy cannot fix it.
- **Performance.** One thread runs every domain, a garbage collector pauses it at moments the runtime does not choose, and a call copies the whole collection it writes.
- **Control.** The version of Bun is pinned, and moves when Bun moves.
- **Longevity.** A log written today has to open in twenty years. The code that opens it should be code the project owns.
- **Credibility.** A language that promises "cannot leak, cannot charge twice" is judged by what it stands on.

And Skelpy is not a language of the web. Its rules, who may call what, who sees what, whose a value is, what is forgotten, are about people, systems, and devices sharing state. The browser is how people reach it today; it is one way among others.

## What Skelpy is, and what it is not

Skelpy is the language of programs where people, systems, and devices share state under rules: the state, the effects that change it, who may call them, what each client sees, whose each value is, and a log that is the program's whole history. Time, the network, randomness, the hardware, and every other system belong to the runtime, which is why a log replays to the same state and why the guarantees can be proven.

It stays that, and it becomes a language that computes as well as it guards: real kinds of numbers and collections, functions that loop and recurse, pattern matching, generics, a standard library, and Rust beneath it for what is closest to the machine. It does not become a general-purpose language: a program does not open files, start processes, or touch a device behind the runtime's back. What it reaches outside goes through the runtime, which records it, so the log still replays.

## The audit of the rules

Each of the twenty [design limits](../design-limits.md) was read again, with the limits of the language, for what it protects and for what it costs a program that does not fit it.

**Kept as they are, because they are what Skelpy is:** an effect appends one event or nothing (3); a screen reads only what a view lists (5); a secret is never stored, shown, or sent (6, but for the change below); a person's value belongs to someone and is fenced (7); the server is the truth (9); `allow` comes first (10); the server checks everything that comes in (12); a line is carried out or refused (13); `forget` reaches every copy (14); money is an integer with its currency (15); a row that may be missing is an `Option` (16); `locks` (19). Lifting one of these would make another language, with no reason to choose it.

**Made flexible, by declaration:**

- **More than one row in a transaction (rule 1).** One effect, one row is what most kept people from writing a transfer or an order with its lines as they think of it. A program groups rows into one domain by declaration, an order with its lines, a customer with their accounts, as an organisation groups its rows today, and an effect writes any rows of one domain in one transaction. A crossing between domains stays a message (rule 2), since that is where machines meet. Where a domain is placed follows from the declaration, so the program still runs on many nodes. Built with C3 of the [foundation roadmap](../foundation-roadmap.md): `record Line of Order` and `locks orders[order]` ([domains](domains.md#domains-of-several-rows)).
- **An effect that waits and then writes (rule 6).** Today an effect either writes the state or waits for another system, so a call to a service and its result take two effects. An effect may ask a model, a service, a database, or a device, and then write: the wait happens before its transaction opens, no row is held while it waits, and what came back is kept in the event, so a replay reads it and never asks again. Built with C4 of the [foundation roadmap](../foundation-roadmap.md), for a model, a service, and a database.
- **A log that is not kept whole for ever (rule 4).** The log stays the history, and append-only, and a server already starts from its last checkpoint without reading every event (since 0.4.0, [storage](storage.md)). What a long-lived program needs besides is room: old segments of the log may be moved to an archive, each sealed by the hash of the one before it, so a copy can still be checked. History is removed only by `forget`, or by a retention the program declares for events with nothing personal in them, which `skelpy map` says. Built with C5 of the [foundation roadmap](../foundation-roadmap.md): `log keep 2.years` ([the archive](../spec/log.md#the-archive)).
- **Bounds the program sets (rules 8 and 18).** Every commit, window, and wait keeps a bound. The numbers become the program's, written where they apply, with today's as the defaults, each within a line no program crosses: a flow holds up to 1000 rows, a commit up to 1.mib, a wait up to 10.s. A `declassify` says its threshold, five unless the program writes another, never below three, and the map says it. Built with C6 of the [foundation roadmap](../foundation-roadmap.md): `limit 500` on a flow, `commits 256.kib` and `waits 5.s` in an effect's header, `waits 2.min` on a model's secret, and `declassify(total, 10)` ([bound](../errors.md#bound)).
- **A name made again (rule 11).** A local may be declared again, `let total = total + line.price`, as in Rust. `caller`, `operator`, `clock`, and every declaration still mean one thing. Built with C2 of the [foundation roadmap](../foundation-roadmap.md).
- **Kinds that are always known (rule 17).** Today a name whose kind the program does not fix is left open. In the new base every kind is known, found by inference where the program does not write it, so a mistake is found before the program runs and the runtime does not check what the compiler already knows. A program that relied on an open kind is told where, and `check --fix` writes the kind it found. Built with C1 of the [foundation roadmap](../foundation-roadmap.md).

**Restated (rule 20).** The screen and the server are one program, and so are any client and the server: the contract between them is made from the program, never a second schema or an API written by hand. A client that draws in its own way writes its look in its own language, as a view writes its look in HTML and CSS.

The restated rules are written in [design limits](../design-limits.md) as decided for the new base; they hold from its first release.

## The language

What a programmer reaches for and Skelpy does not have, added so that the guarantees hold over it:

- **Kinds of numbers.** `Float`, a 64-bit number whose arithmetic is the same on every machine, so a replay gives the same result; its functions, a square root, a sine, are Skelpy's own and the same everywhere. `Decimal`, exact, for a rate or a quantity that is not money. Integers of a fixed size, `i8` to `i128` and `u8` to `u128`, for what a device or a protocol says, where a result outside the range fails as `Int`'s does. Built with D1 of the [foundation roadmap](../foundation-roadmap.md): [numbers](numbers.md).
- **Kinds of data.** `Map[K, V]`, `Set[T]`, `Bytes`, tuples `(Int, Text)`, `Date` for a day of the calendar, `Duration`, and a time in a zone, with the zones' data inside the binary, so a replay does not depend on the machine. Built with D2: [kinds of data](data.md).
- **Results.** `Result[T, E]` beside `Option`, and `?`, which gives back a missing value or a mistake to whoever called. Built with D3: [results](results.md).
- **Pattern matching.** `match`, over an enum, a record, a tuple, an `Option`, or a `Result`, which does not compile when a case is missing. Built with D3: [match](results.md#match).
- **Functions that compute.** A `pure` may loop and recurse, and take and give functions, `items.filter(|i| i.qty > 0)`. It runs within a budget of steps the runtime counts, so a pure that does not end is stopped and fails, as rule 18 asks, and the same budget gives the same result on a replay. Built with D4: [pures that compute](computing.md).
- **Generics and interfaces.** A record, an enum, and a pure may take kinds, `record Page[T] { rows: List[T], next: Option[Id] }`; an `interface` says what a kind can do, and a pure asks for it, so a package can be written once for many kinds.
- **A standard library**, closed as the methods are today: text with formatting and regular expressions that run in time linear in their input, collections, numbers, dates and zones, JSON, hashes, and the checks of signatures.
- **Tests and measures.** A test may say a property for every value of its kinds, `test "a refund never exceeds the charge" for all (amount: Money[eur])`, which `--simulate` tries with values it chooses and reduces to the smallest that fails. A `bench` block is measured by `skelpy bench`.
- **Comments that are documentation**, which `skelpy doc` makes into pages, with the map of the program.

What is left out on purpose, with the reason: threads and memory shared between them, since the runtime runs the domains at once and a program cannot race; pointers and memory by hand, which a native function in Rust is for; exceptions, since a mistake is a value; `null`, since a missing value is an `Option`; classes and inheritance, since records, enums, and interfaces say the same with less to go wrong.

## Rust beneath Skelpy

What is closest to the machine is written in Rust, and Skelpy reaches it through a fence, as a view reaches JavaScript through a widget:

- **Native functions that compute.** `import native pure checksum from "native/crc.rs"`: a function in Rust, compiled into the binary, with kinds the compiler checks at the boundary. It must give the same result for the same arguments, so it runs in a pure, on the server, in a window, and in a test, WebAssembly included.
- **Native systems.** A device, a serial port, a GPIO pin, a file, a GPU: declared as a system the program reaches, `secret sensor = native("native/sensor.rs")`, with what it may do, and asked from an effect as a service is today. What it gives back is kept in the event, so a replay never touches the hardware, and a test gives a stand-in. It is sent a person's value only for a purpose and only where the program says what it keeps, as a model is. The map and the security report name each one and what it may do.
- **Rust crates as packages.** A native function may use any crate; `skelpy build` compiles them into the program's binary.
- **The machine's numbers.** The integers of a fixed size, bit operations, and the native functions are how a program speaks a device's protocol or computes on many numbers at once.
- **Skelpy inside other programs.** The runtime is a Rust library, with a C interface for every other language: a game server, an application, a device, or an edge machine runs a Skelpy program inside it, with the same log and the same rules, and calls it through a typed interface made from the program.
- **Where it runs.** Linux, macOS, and Windows on x86 and ARM, a Raspberry Pi among them, and WebAssembly for a browser or a machine at the edge. The core uses no operating system, so a later step may bring it to smaller devices.

## The runtime

The runtime is Skelpy's own, and built to be fast where Skelpy's programs spend their time: a call, its commit, and the windows it changes.

- **A thread for each core.** Domains are placed on cores as they are placed on nodes: each core runs its domains alone, with nothing locked between them, and a message between two cores is a message between two domains, as between two machines.
- **Values that are not copied.** Collections are persistent: a write makes a new version that shares what did not change, so a call that changes one row of 20,000 copies one row and not the collection, and a reader holds a version while a writer makes the next.
- **The disk.** Commits that are ready together share one sync, as today, and the thread that runs the calls stops for nothing else of its log: a checkpoint, the index of a full segment, and the archive are written by threads of their own, and the commits are written, on Linux, over room made ahead of them, so they wait for their own bytes alone. The plan was `io_uring` on Linux and values read without copying their bytes; step E3 measured both, and neither is where the time goes ([what the disk costs](disk.md)).
- **Compiled code.** The checker gives a program to a virtual machine of bytecode first; a later step compiles effects and pures to machine code with Cranelift, in the build of a server.
- **Measured.** "As fast as any" is a measure, not a claim: the programs of `projects/` are written also in Node with PostgreSQL, in Elixir with Phoenix, and in Rust with axum and SQLite, and the same load runs against each, its results published with the method, as the measure of agents is.

## The parts

The new base is one Rust workspace, with a part for each concern and no part doing two:

- **The core** (`skelpy-core`): the syntax, the checker, the kinds and the values with their bytes, the virtual machine, and the standard library. No I/O. It builds for every target, WebAssembly included, so the same code runs a pure on the server, a preview in a window, and a test.
- **The runtime** (`skelpy-runtime`): the state, the effects, the log with its checkpoints and the keys of the people, the domains on cores and nodes, the messages, the outbox to databases, models, services, and native systems. Time, randomness, and every answer from outside come in through it, so a simulation chooses them.
- **The server** (`skelpy-server`): the transports, the identity of who calls, the routes, the operator, the gates, the hand-over of `--take-over`. One thread holds a world and runs what each request and each window asks of it in turn, so nothing of the state is locked, and the network is served by tasks that read, write, and wait without holding it; a window is written to by a task of its own, so a slow socket holds no other. The commits of a turn, the calls that came while the last turn ran, are written with one wait for the disk, and nothing of them is sent before; a call that asks a database over the network, a model, or a service waits off the thread, and is run again with the answer.
- **The clients** (`skelpy-client`, and the browser's, `skelpy-web`), below.
- **The tools** (`skelpy`): the command, `check`, `test`, `map`, `surface`, `why`, `security`, `processing`, `person`, `mcp`, `doc`, `bench`, and, new, a language server, a formatter, and a debugger that replays.

What stays JavaScript is what a browser only speaks: a small layer that puts a view on the page and gives the core the browser's events, and a widget, which is JavaScript by definition and fenced already. The browser's window (`skelpy-web`) is the client library and the core compiled to WebAssembly, with what draws a view: it holds the page as it drew it, and each paint gives the layer of JavaScript (`crates/skelpy-web/js/runtime.js`, served as it is written) one buffer of what differs, an element made, an attribute or a text changed, the children of an element in their order, a node let go, a message for the server, so the layer only applies them, and gives the window back each event by the number of its element.

That is the window of today. Beside React, Vue, and Svelte it is what makes a page of Skelpy heavy, 381 KB before the first paint, and step E6 replaces it: each screen is compiled to a module of JavaScript, and the core in WebAssembly is fetched only by a page with an expression JavaScript would not compute exactly as it does ([screens compiled to JavaScript](compiled.md)).

## The specifications

Some things must hold whatever builds them, and today they hold because one implementation does them. Each becomes a document and a suite of tests that reads only bytes and text:

- **The grammar**, written once, from which the parser is tested and the published grammars for constrained decoding are made (roadmap 6.5, which this absorbs).
- **The meaning**: the [reference](../reference.md) is it, and the conformance suite below holds it.
- **The log**: format 1, format 2, and the log in SQLite, byte for byte, and the checkpoints and the archive of the store ([the log](../spec/log.md)). A Rust build opens every log a TypeScript build wrote, with the keys beside it.
- **The bytes of a value**, which the log, the clients, and the nodes share.
- **The protocols**: a client's, the operator's route, the gates, the nodes of a cluster, and MCP, each with its version.

## Clients beyond the browser

A window today is a browser's tab, and what it is sent is how to draw the screen, its nodes and its expressions, and the values they read. The compiler already knows more: `skelpy surface` gives each screen's contract, which no one writes, what it receives and where each value lives, what is a person's and whose, what may be old, what it may call and what that changes. That contract becomes the interface:

- **The protocol has two layers.** The first is the data: a client opens a screen, receives the values its contract names and each change to them, calls an effect and receives its outcome, a refusal and its reason, or its pending state, and is told when the server restarts or the program changes. The second is the drawing, which only a client that draws a view needs. A client that draws in its own way speaks only the first.
- **One client library, in Rust** (`skelpy-client`): the connection, the protocol, the calls and their ids so a call is never run twice, the core to preview a pure, and what a client keeps while offline (roadmap 6.4). Applications in Swift and Kotlin use it through bindings, a terminal client, a device, and another service directly, and the browser through WebAssembly, so the rules of a client are written once. Step E6 changes the browser's part: a page speaks the protocol in JavaScript, a few KB where the library in WebAssembly is hundreds, and the cases of the protocol hold both ([what it costs](compiled.md#what-it-costs)).
- **Clients made from the program.** `skelpy client <language>` writes the kinds of a program's screens and effects for a client in that language, from the contract, so an application on a phone receives a `Booking` as its own kind and calls `book(slot)` with its kinds checked.
- **A screen with no template.** A screen's `<skelpy setup>` is its contract; its `<template>` is how a browser draws it. A screen may have only the first, for clients that draw it themselves.

The rules do not move: the server sends each client only what the views let through, checks everything a client sends (rule 12), and decides (rule 9). A client the person holds can be changed by them, whatever it is written in, which is why it is never trusted.

## A piece at a time

Each part above is also taken alone, into a stack that is not Skelpy's: the screens as Skelpy Front, the server as Skelpy Back, the log as Skelpy Store, the clients as Skelpy Native, and all of them together as Skelpy One. Who takes one says the data and the rules in a Skelpy file and goes on writing in their own language, through what `skelpy client` writes for it; a server is reached over HTTP as well as by a window's socket; a screen is an element of any page; and the runtime is loaded as a library. The owner asked for it on 31 December 2026, and its design is [a piece at a time](pieces.md), with the two rules every piece is built by: it [stands alone](pieces.md#a-piece-stands-alone), and it is [held to be the best of its kind](pieces.md#what-a-piece-is-held-to).

## Identity

Today a window is known by a token in a cookie. The log keeps its hash with the account it opens, format 2. An account is a person, an `Id`, and devices join it by a one-time code. The operator is known by the token in the lock of the log, or by a key in `sky.operator.json`. A gate is known by a shared key that signs its message, and a node of a cluster by the key of the cluster.

The program sees none of it: it sees `caller`. That stays, and how a caller is established becomes a layer of its own: an **authenticator** checks a credential, the credential belongs to an account, and the account is the caller. Each credential is kept by its hash or its fingerprint, never in clear, and taking one away is an event, so a restart and a copy of the log agree on who may call.

From the first release of the new base:

- **Sessions**, as today: a device's token, in a cookie for a browser and in a header for any other client, joined to a person's account by a one-time code.
- **Tokens and keys for machines**: a token the operator issues, or a request signed by a key, as the operator and the gates sign today; each with an id, so it is replaced without a stop and taken away at once.
- **Client certificates (mTLS)**: the server trusts the authorities the deployment names, and a certificate's subject names the account.

Who the callers are is the program's, and what proves it is the deployment's. A system that calls is declared in the program, `system billing`, and is a caller as `operator` is, `allow caller == billing`; it holds no personal value, and `forget` does not apply to it. Its credentials, a key, a certificate's subject, are given where the deployment keeps its keys, beside `sky.operator.json`. A person's account may hold credentials other than a browser's, a token for a terminal or a certificate on a device, each one of their devices. `skelpy map` and the security report say how each caller can prove who it is.

A token of the provider an application already signs its people in with, OpenID Connect or a JWT with its keys, is one more authenticator, and comes with step F3: a piece taken into an application takes its sign-in as it is ([a piece at a time](pieces.md)). Passkeys, and signing in to Skelpy's own account with another provider, are not in the first release; the layer is made so each is one more authenticator, and they come as their own milestones.

## How it is built

A rewrite is the riskiest change a project makes: what works today can stop working without anyone seeing. So the work is a port held by a measure, and the behaviour stays what it is until the switch; what is new comes after it, each piece as a step of its own. A conformance suite that does not import the code is written first, and the TypeScript build passes it; the port follows it, part by part, in the structure above; the switch comes when the Rust build passes the whole suite, opens every log, and is not slower on any benchmark; then the rules made flexible, the language, the runtime made fast, identity, any client, each piece taken alone, the tools, and Rust and machine code beneath Skelpy. The steps, what each ports or adds, and when each is done are in the [foundation roadmap](../foundation-roadmap.md).

The structure is the new one from the first line of Rust: the parts above, the core without I/O, time and randomness through the runtime. Only the behaviour waits for the switch, so the suite can say that nothing changed before anything does. New features stop while the port runs: one made in TypeScript would be made twice. Roadmap 6.4, offline windows, comes with the client library.

## What could go wrong

- **A log that does not open.** The suite holds logs of every format the TypeScript builds wrote, and the switch waits on them.
- **A behaviour no test saw.** The suite is the measure, so a gap in it is a gap in the port. Each step adds to the suite what its code does that no test says, before it is ported.
- **A rule made flexible that lets a guarantee go without a word.** Each change of a rule comes with the line of the map and of the security report that says where it applies, and a test that a program which does not declare it is held as before.
- **Time.** This is the largest piece of work since 0.1. The order keeps a working TypeScript build until the switch, and every step is done before the next starts.
- **Speed that is lost somewhere.** The benchmarks of the first build, in its `bench/`, ran on both builds, and the switch waited on them; the bench of the world runs the same programs on the Rust build since.
- **A browser that does not behave.** The browser's scripts run in Chromium, Firefox, and WebKit against the Rust build, as they do today.
