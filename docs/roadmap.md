# Roadmap

Skelpy builds multi-user applications that cannot leak data, cannot charge twice, are usable by everyone, and always know where a person's data is, whoever writes them, a person or an AI ([research](research.md)). The roadmap is the order in which that sentence becomes true.

## How it is ordered

Each step says why it comes (the research, an open problem, or a limit), what it is, when it is done, and which [design rules](design-limits.md) it must keep. The order follows three principles:

1. **Finish what is started before starting more.** Work that is built on `main` is made whole and released first.
2. **Measure before investing.** The language is meant to be written by AI and read by a person. So the loop an agent works in, and a measure of whether it works, come before the rest of the language; what the measure finds reorders the steps after it.
3. **The guarantees are the reason to exist.** Features that every framework has come only as far as a program needs them; the guarantees no framework can give come right after.

A step that is built moves to the changelog. One that is turned down is written in [design limits](design-limits.md) with the reason. The research's proposals are named by their letters (A1, B2, AI4) and the open problems by their numbers (I-37).

## Released: 0.3.0

One process and one log. An effect runs on a snapshot of that log and appends one event, or nothing. Beyond 0.2.0:

- Commits that are ready in the same turn share one `fsync`, and the answer is sent after it. A crash loses only the group that was not acknowledged.
- `skelpy copy` writes the log to another file, and a released command runs a program without this repository. A second device is linked at `/account` with a code.
- One clock owned by the server stamps every event and wakes for the earliest `after`, `every`, or delivery; `now` is the stamp of the event, and `Time` has arithmetic with durations.
- One writer per log: a lock on the log, and a signed route on the server that `call`, `forget`, and `copy` use while it runs.
- `sum` and `count` over a collection, which `declassify` publishes.

## Released: 0.4.0

Beyond 0.3.0, with phases 1 to 4 below; the [changelog](../CHANGELOG.md) lists each change:

- **A program in many files.** Modules, `import` and `export`, `internal` folders, front files, state owned by its module, `was`, test files, `skelpy graph`, packages made of modules and required by their path. See [modules](design/modules.md).
- **Where the log is kept.** SQLite, measured against the file of 0.3; a log opens from its last checkpoint; a `forget` writes back only its own rows. See [storage](design/storage.md).
- **Connections to databases.** PostgreSQL, MySQL, and SQLite, read row by row against a record and written once by key after the event is on disk; `skelpy check --db`. See [databases](design/databases.md).
- **A language an AI writes and a person reads.** `skelpy mcp`, `skelpy map` with `--diff`, `skelpy check --json`. See [ai](design/ai.md).

## Released: 0.5.0

Beyond 0.4.0, with phase 5 below; the [changelog](../CHANGELOG.md) lists each change:

- **Organisations kept apart.** `tenant Company members Member`: every row belongs to one, a call and a window run inside one, and what would cross does not compile. See [tenants](design/tenants.md).
- **Permissions as relationships.** `relation members of Project in memberships by project`, read where `allow` is, with roles as data, a person's value shown to a relation of its row for a purpose, and guests of another organisation where a relation says so. See [relations](design/relations.md).
- **Many nodes.** A program on several servers, each with its own log: its rows spread by their `Id`, what must stay together kept together, a call sent where its domain is, a copy of the others on each, a person the same at every node, and `skelpy test --simulate --nodes`. See [domains](design/domains.md).

## Phase 1. Finish 0.4.0 and release it

What closed 0.4.0, which is released.

**1.1 Moving a declaration.** Released in 0.4.0. `skelpy move shop.orders orders.orders` moves a declaration to another module, rewrites every use, and writes the `was` that keeps the log readable. `was` on a `secret`, a `gate`, and a `screen`, which may be renamed today only by breaking what refers to them (a write in the outbox names its connection; a gate's identity is in the log). `internal` folders in packages. *Why:* the [modules design](design/modules.md) promised them; without `move`, splitting a program into files is done by hand, and a missed `was` is found only when the log does not open. *Done when:* a program of one file is split into modules by `move` alone, its log opens, and its tests pass. Keeps rule 11.

**1.2 Packages that use packages, and a reproducible install.** Released in 0.4.0. `require` in a package's manifest, installed and locked with it; `skelpy install` rebuilds `packages/` from `sky.lock.json` and refuses a changed hash, so `packages/` need not be committed. *Why:* I-58, and the [known limit](limits.md#packages) that a package cannot use another. *Done when:* a package that requires another is added, locked, installed in a clean checkout, and a changed file is refused.

**1.3 The operator in a window.** Released in 0.4.0. A person becomes the operator in a window by a one-time code that `skelpy operator link` prints, as devices are linked. *Why:* I-37; today the operator acts only from the command line. Keeps rules 3 and 9.

**1.4 A third program, as a user would write it.** Released in 0.4.0: [`projects/courses`](../projects/courses), evening courses of a language school, in four modules with a registry in SQLite, a waiting list, marks, and a check in a real browser. What it turned up is in its README: sixteen things fixed, among them `then` on a message, which lets two modules answer each other, a personal value carried by a message, and a test's own database; and eight written as limits, which the steps below take up. A program for a real kind of work, in modules, reading and writing a database, with personal data and tests, written in the open as a user would, and shown with its `skelpy map`. *Why:* the [research](research.md) ends on it: the proof is a real application. It is also where the steps after this are tested before they are believed. *Done when:* it runs, its tests pass, and every friction found is either fixed or written as an open problem.

**1.5 Release 0.4.0.** Released on 10 December 2026 ([v0.4.0](https://github.com/the-profs/skelpy/releases/tag/v0.4.0)), with phases 2 to 4 and 3.10 in it.

## Phase 2. The loop an agent works in, and a measure of it

The research found that a model writes a language it has seldom seen badly, and the compiler is what teaches it: 39% of exercises solved with no help, 96% with the compiler's errors given back ([research, part two](research.md#part-two-when-an-ai-writes-the-program)). `skelpy mcp` gives the agent the compiler. These steps make the loop short and then measure it, so the rest of the roadmap is ordered by evidence.

**2.1 Errors that fix themselves (AI2).** Released in 0.4.0, for the kinds below: twenty kinds of mistakes, each with a name and a tested page in [mistakes](errors.md); a sure edit for a slip of the keys in a name, a field, a tag, a record, or a member of a module, and for an import nothing uses; `skelpy check --fix`, `skelpy explain`, and both through `check --json` and `skelpy mcp`. A missing `allow` and a field a view does not list have a page and not an edit, on purpose: mending them decides who may do or see something ([ai](design/ai.md#fixes-and-pages-of-the-mistakes)). What the measure (2.3) finds most often decides the next kinds. An error whose fix the compiler can be sure of says it as an edit: a name misspelled, an `Option` not tested, a missing `allow`, a field a view does not list. `check --json` and `skelpy mcp` give the edit, and `skelpy check --fix` applies it. Each kind of error has a name and a page with an example, which `skelpy mcp` gives on request. *Done when:* the errors the measure (2.3) meets most often have a sure fix or a page.

**2.2 An agent set up in one command (AI4).** Released in 0.4.0. `skelpy agents` writes into a program's folder the `.mcp.json` that starts `skelpy mcp`, a section of `AGENTS.md` with the rules of the language, and an Agent Skill for writing Skelpy, each matched to the installed version and rewritten by the same command after an update. *Why:* the conventions agents read (AGENTS.md, Agent Skills) are now shared by most of them; Laravel Boost is the example. *Done when:* an agent opened in a new folder writes a program that compiles without being told where anything is.

**2.3 A measure of the claim (AI7).** The measure is released in 0.4.0 ([measure](measure.md)): three tasks, hidden checks that are the same in both languages and are themselves checked against reference programs and planted mistakes, the loop of an agent through `skelpy mcp` or through the TypeScript tools, and the table. It runs by hand on GitHub, with the key of DeepSeek or Anthropic as a secret of the repository (`.github/workflows/measure.yml`). Three runs with `deepseek-flash` in December 2026 passed every hidden check in both languages, and found two holes the compiler then closed (a forgotten note's text kept in the log, and a test's start value ignored); Skelpy took more turns than TypeScript, most in the task of notes. The runs after 3.9 found more holes the compiler then closed (a word after an amount read as its currency, messages that did not say how to export a name, `List<Slot>` said one mistake at a time), and the measure learned to tell learning the language apart from writing it, in sessions where a task is done cold or warm. The latest is the table in [measure](measure.md): every program in both languages compiled, passed every hidden check, and leaked nothing; cold, Skelpy took 3.3 to 4.2 times the turns of TypeScript, and warm 1.5 to 2.5. A set of tasks written as a person asks them ("a booking system where a guest sees only their own bookings"), given to an agent through `skelpy mcp`, scored on whether the program compiles, whether its tests pass, how many tries it took, and how many leaks the compiler refused on the way; the same tasks in TypeScript give the comparison. It runs again at each release. *Why:* without the number, "safe for AI to write" is a slogan. *Done when:* the numbers are published in the repository, with the tasks, and the steps of phase 3 are reordered by what they show.

**2.4 Tests that try every failure (B2).** Released in 0.4.0: `invariant`, checked by every test after each line, and `skelpy test --simulate` with `--runs` and `--seed`. The crossing tests of `projects/booking` and `projects/courses` run under it, a thousand times each, and a planted mistake, a cancel that gives back seats it never took, is found by the first seed; messages dropped are delays here, since a sender keeps a message until it is taken, and the many machines of 5.3 will add a network that loses them. `skelpy test --simulate` runs a program's tests thousands of times with messages delayed, duplicated, dropped, and reordered, crashes between commits, and clocks that jump, and gives back the one seed that breaks a rule, to replay; rules are written in the program, `invariant stock >= 0`. *Why:* an agent writes the common path well and the rare failure badly; the runtime owns time, the network, and randomness, so it can try them. *Done when:* the crossing tests of the many-domains work run under it, and a planted bug is found by seed.

## Phase 3. The language a program needs every day

What every program meets, from the problems of the audit and from programs written as a user would. Each is small and bounded; together they are why a person or an agent does not have to work around the language. The order below is the default, and 2.3 may change it.

**3.1 Ids that cannot be guessed.** Released in 0.4.0. `Id.new()` today gives `...01000000`, `...02000000`, which can be guessed and are unreadable on a screen. An Id is random in 128 bits and the log keeps it, so a replay gives the same one; a short form is for people to read. *Why:* a guessable id is the first step of the access-control attacks the research cites (OWASP A01). Keeps rule 4.

**3.2 A closed library of Int, Text, and Money.** Released in 0.4.0, with `ends_with` beside `starts_with`, `first ... by` and `last ... by`, and an amount below zero written `-75 eur`; a rounding is a text, `"half_even"`, since a name such as `down` may be a tag of the program. `min`, `max`, `Int.parse` that gives an `Option`, and `Text.length`, `trim`, `lower`, `upper`, `starts_with`, `List.length`, `first`, `last`; a method not on the list does not compile. One row found by a condition, `first(rows) where e.state == Waiting sort turn`, where `projects/courses` takes two folds today. Money gets `amount.percent(22, round half_even)` and `amount.split(3)`, whose parts sum back, with the rounding written. Keeps rule 15.

**3.3 Order and window of a flow.** Released in 0.4.0; writing it found that a flow could filter or sort by a personal field, which told every window something of a sealed value, and that is refused now. `sort field desc` and `limit 50 from end`, so a chat shows its last messages. Keeps rule 18.

**3.4 Forms.** Released in 0.4.0, written as a box whose buttons call, `form { input title  button "Open" -> open_room(title) }`, since a call belongs to a button everywhere else, and with `if refusal open_room is some(why) { text "{why}" }`, since the refusal carries its reason. `form NewRoom -> open_room(title) { ... }` submits once per gesture with one call id, clears its locals when the effect commits and keeps them when it refuses; a typed input, `input seats: Int`, parses on the device as a preview and on the server as the argument check; `if refused open_room { ... }` shows the refusal in place. From I-45. Keeps rules 9, 12, and 13.

**3.5 A URL for each screen.** Released in 0.4.0, with the address read back with the program's types and the screens before it kept by the browser, so `back` works after a reload too; a screen takes only what an address holds, and nothing personal. Writing it found that `go` to the same screen with other arguments was not a place `back` came back to, that a row of a flow drawn by one screen stayed on the next screen that walks the same flow, and that `shared owner = Id.new()` compiled and stopped the server as it started. `go Chat(id)` pushes `/Chat/<id>`, or `/orders/Detail/<id>` for a screen of a module, with typed arguments; the server checks the screen's `allow` when it is opened by URL; `back` is the browser's history, and a reload stays on the screen.

**3.6 A bounded `for` in an effect.** Released in 0.4.0, as written below; two lists of one kind add with `+`, which the measure's agents tried first. `for l in c.lines limit 20 { after 0.ms take_stock(l.product, l.qty) key l.id else release(caller) }` iterates a list the effect holds, with a required limit, and may only send messages or touch the same row. From the shop program, where a checkout of N lines became a chain of `after`. Keeps rules 1, 2, and 18.

**3.7 A read of another row that may be old.** The `reads` clause is released in 0.4.0: an effect reads a row of a replica, or a replica whole, only when its header says it, the map says it, and the event keeps the position of the log it read the copy at, as it does for every read. So is a field of a view read from a row of a replica, `price = catalog[product].price`, sent as an `Option` and again when the copy moves, by which a flow neither filters nor sorts. `effect add_to_cart(product: Id, qty: Int) reads catalog[product]` reads a row of a replica, takes no lock, and records the version it read; a role check is `reads roles[caller]`, and a price is read on the server and not sent by the window. A view field may be a lookup into a replica. From I-44, and from `projects/courses`, where the teacher is copied into each enrolment and a course's seats cannot be shown beside its title. Keeps rules 1 and 2, since the read says it may be old.

**3.8 More aggregates, and fields only their owner sees.** Released in 0.4.0, with a mean that is an `Option` to the nearest unit, a `where` at the end of an aggregate's body, a total of a flow that a screen receives as one value worked out over every row the window may see, and a field `to` a person that other windows receive empty. Writing it found that `declassify(first(...))` compiled, and that a count of a flow on a screen counted only the rows in the window. `mean`, and a `where` in an aggregate; a screen that shows a total without receiving rows. `note to author` in a view sends the bytes only to the window of the subject. From I-28. Keeps rules 5, 7, and 8.

**3.9 Screens and components written as markup.** Released in 0.4.0 ([design](design/views.md)), in steps: the compiler reads and checks `.skyview` files and expands their components (done); the browser draws them (done); the files a view imports (done); what a screen receives worked out from its template, and the states of a window read the same way everywhere (done); `check --fix` moves a screen of nodes to its view (done); the examples, the projects, the docs, and the measure's tasks in views (done); the old nodes gone, with the components of packages in views (done); the measure run again (done). A screen or a component is one `.skyview` file, as in Vue: `<skelpy setup>` says what its window receives, holds, and may call, and `<template>` says how it looks, in HTML with any CSS, Tailwind included; the data and the effects stay in `.sky` modules. A view imports modules, other views, stylesheets, files and icons, fonts, and the texts of each language, whose keys the compiler checks in every language. Components are used as in Vue, `<BookingCard :seats="b.seats" @cancel="forget_me()" class="bg-sky-200">`, with typed props, slots, and the attributes they are given falling through to their root, and `own` values, a component's own state on the device. No one writes a view-model: what a window receives is worked out from what its template reads, and `sees` is no longer written, since a view's `allow` is what lets a value through and the template says which values it reads. The states a frontend handles by hand elsewhere, a call on its way, a call refused and why, a value forgotten, a window behind or offline, are names every template reads, so a view shows them with `s-if` and its CSS. The nodes and looks of today (`column`, `row`, `ink`, `pad`, and the rest) go, and `check --fix` moves a screen to its template. *Why:* the look is the frontend's trade, and the rules are Skelpy's: a team keeps its CSS and its design system, and every value it shows still comes through a view the server enforces. *Done when:* the examples, the projects, the guide, the reference, the pages of mistakes, and the measure's tasks are written in views, and the nodes are gone. Keeps rules 5, 7, and 20.

**3.10 JavaScript in a view, fenced.** Released in 0.4.0 ([views](design/views.md#javascript-of-its-own)), run in a sandboxed frame that reads nothing of the page and reaches no server. A component whose markup is a script's, `import widget Chart from "widgets/chart.js"`, for a chart, a map, or an editor that Skelpy does not write: it is given only its props and answers only by the actions it was given, and the map says which screens run it ([views](design/views.md)). *Why:* a frontend that cannot reach for a library it needs leaves; one that can reach for any library loses the guarantees. After 3.9.

## Phase 4. Guarantees you can show

What no framework can give, because only a compiler that knows who may see each value can give it ([research, group A](research.md#group-a-guarantees-you-can-show)).

**4.1 The kinds that make the rules (I-28, I-29, I-44, I-68).** Released in 0.4.0, written in the program: `Replica[T]` is what is read of a replica and what an effect's parameter that takes a copy declares, and `Personal[T]` is a person's value and what is made from it, which a pure's parameter may declare; a field and an effect's parameter still say whose it is. `Secret` was a kind already. `Personal[T]`, `Secret`, and `Replica[T]` become kinds that the type checker enforces everywhere, and the passes that find them by the shape of the code are deleted. *Why:* every guarantee below rests on the compiler knowing, without exception, where a personal value goes. Keeps rules 6, 7, and 13.

**4.2 The access map, whole (A1).** Released in 0.4.0: a section of the map says who sees each field, `--field Booking.note` prints that one line, and `--diff` has a line for each change to it. `skelpy map` already says who may call each effect and what it changes. It gains the other half: for each field, who sees it, through which view and flow, and whose personal data it is, so the map answers "who can see `Booking.note`" in one line, and `--diff` shows a change to it in review.

**4.3 What a window receives, and why it changed.** Released in 0.4.0: `skelpy surface` and `skelpy why`, on the command line and through `skelpy mcp`, the cause of a patch under `skelpy dev`, the guarantees as sentences in `skelpy map` and its `--diff`, and `derived`. The compiler already knows what each window may see, call, and change; this step makes it something to read, as the [views](design/views.md#the-surface-of-a-screen) design says. `skelpy surface Home` prints the contract of a screen, which no one writes: each name it reads and where it lives, on the server only, in the window (`local`), on the device only (`own`), kept current (a flow), personal and whose, a copy that may be old, a text of a language; each effect it may call and what that changes. `skelpy why Home b.name` says through which view, `allow`, and flow a value reaches that screen, and `skelpy why orders[id].total` which events made a value, who called them, and when. Under `skelpy dev`, each patch carries its cause, so a window shows that `buy()`, called by a person, took `stock` from 6 to 5 and changed the flow it draws. The guarantees the compiler enforces are printed as sentences, `password reaches no device`, `only the manager and the owner read salary`, and `--diff` shows a change to them in review. A setup names a value it works out, `derived total = sum(...)`, read only, worked out on the device when what it reads changes, and with the marks of what it reads. *Why:* a frontend's view-model and a backend's API are where data goes where it should not; Skelpy has neither, and its contract is checked, but a contract no one can read cannot be reviewed by a person, an auditor, or an agent. *Done when:* `surface`, `why`, and the guarantees run through the command line and `skelpy mcp` on the examples and the projects, and the causes of a patch show under `skelpy dev`. Keeps rules 5, 7, and 13.

**4.4 Personal data, provable (A2).** Released in 0.4.0 ([design](design/personal.md)): the log seals every personal value with its subject's key, kept in `<file.sky>.log.keys`, and `forget` deletes it; `skelpy person <id>`; purpose on the field; the record of processing; and retention, `keep`, with a key of the person for each day. A key for each person: every personal value in the log is sealed under its subject's key, and `forget` deletes the key, so every copy and backup is unreadable at once; this lifts the [known limit](limits.md#personal-data) that `forget` does not reach a copy, which rule 14 promises. `skelpy person <id>` exports everything held about one person (GDPR articles 15 and 20). Retention and purpose on the field, `personal note of owner: Text keep 2.years for support`: the server clears it on time, a use outside its purpose does not compile, and a record of processing (article 30) is generated from the program. Keeps rule 14.

**4.5 AI and other systems inside the application (A6).** Released in 0.4.0 ([design](design/outside.md)): `secret helper = model(...)` and `secret crm = http(...)`, asked by `helper.ask(prompt)`, `crm.get(path)`, and `crm.post(path, value)` from an effect that waits, as a query does. A person's data goes to them, or to a database a query asks, only by a call that says a purpose, `helper.ask(prompt) for support`, of the effect and of every field it was made from, however many lets and pures it went through, and only to a system the program says keeps nothing of it, or to a service that deletes a person when `forget` asks, which the person waits for, so rule 14 holds; the map and the record of processing name each system. What comes back is text, or a record read from JSON and checked, a person's when what went was; a read that meets a busy system is asked again. *Why:* 22% of what employees paste into generative AI holds personal or payment data (research). Keeps rules 6 and 7.

**4.6 Screens accessible by construction (A5).** Released in 0.4.0. The labels, the names of buttons, and the descriptions of images are refused in a template since 3.9; a click the keyboard cannot reach and a `tabindex` that changes the order Tab goes in are refused too. A window that comes to another screen puts the focus on its heading. Under `skelpy dev` the window checks, on the page as the browser draws it, the contrast WCAG AA asks of each text and that a focus the keyboard gives shows, and the server's log says what fails. *Why:* 95.9% of home pages fail WCAG, and the European Accessibility Act applies since June 2025. Keeps rule 20.

## Phase 5. Organisations, relationships, and many domains

**5.1 Organisations kept apart (A3).** Released in 0.5.0 ([design](design/tenants.md)), with a person in more than one organisation, a field the compiler adds to each row, and effects across organisations only where they say so. `tenant Company members Member` declares the boundary: every row belongs to one, an effect and a window run inside one and read its rows only, what would cross does not compile, and a message keeps its organisation. [`projects/teams`](../projects/teams) has two companies and a person in both, checked in three browsers. *Why:* one missing filter shows one company's data to another (the Asana case in the research).

**5.2 Permissions as relationships (A4).** Released in 0.5.0 ([relations](design/relations.md)): `relation members of Project in memberships by project`, a collection of rows the compiler indexes, and `allow caller in project.members as Owner` in an effect, a view, and a screen, with roles as data, checked where `allow` is checked today. A person's value shown to a relation of its row, `name to course.teachers`, or to the person a field names, `name to teacher`, said in a view that names a purpose, so the teacher of `projects/courses` reads the names and the marks of the class. A relation across organisations, which says so, lets a guest of another organisation open, read, and call only what its `allow` reads it in.

**5.3 Many domains.** Released in 0.5.0 ([domains](design/domains.md)): the plan, `skelpy place`, a message handed between nodes, signed, over HTTP, calls routed to the node of their domain, the copy of the other nodes' rows that windows read, a person known on every node, `forget` across nodes, presence across nodes, and `skelpy test --simulate --nodes`. Moving domains when the list changes, and a node that takes over a dead one's, are not this milestone. The design below, the domains, their delivery, and `forget` across logs, is built for one process since 0.3.0, and placed on many machines by [domains](design/domains.md). Where a domain runs follows from what the program declares, its rows and its crossings, so the same program and the same machines place it the same way; what the server sees of the traffic may advise a placement, printed for the operator, and never moves one by itself.


A domain is the unit that has one log and today's transaction. Adding domains is how the model grows. It is not, by itself, survival of a dead machine: if the node that holds a domain stops, that domain does not answer. Replication and failover are not this milestone.

#### Where a domain is

A scalar name is one domain. `stock` does not split.

A collection is partitioned by the row `Id`. Each row is its own domain. A hot collection does not stay on one machine just because it has one name.

An effect that touches two row identities is a crossing, including a call to an effect that reads or writes a second row, and including a transfer from one row to another. It does not compile. A call on the same row is the caller's transaction: one commit for the chain, and a `reject` anywhere in the chain appends nothing. One row is one transaction, and so is one row together with a scalar. The same rule as today: an effect is either a transaction on shared state, or a call that waits on the outside, never both. A call that waited across domains would hold the transaction open for the whole trip, and a crash between the reply and the append could run it twice.

`locks orders` may still read every row and write the whole collection. That is legal, and it stays on one log. It is not a per-row domain operation, and it does not cross.

Queues and locks on a single identity are a second concurrency level inside a domain. They stay specified. On one thread they are not something a program can watch. They are not how domains scale. The unit that serializes a transaction is the domain.

#### Delivery

Crossing is a later effect. The first effect commits its own writes and the message. A following effect applies the result. Inside a domain the guarantee stays the one from 0.1: one commit, or none. Between domains the outcome is eventual. A window reads the latest commit of its own domain. It does not read a draft from another machine.

```sky
after 0.ms apply(intent) key intent else undo(intent)
```

The key is a literal `Text` or `Int`, `caller`, a parameter of the kind `Text`, `Int`, or `Id`, or a name bound by `let x = Id.new()`, kept with a hash of the canonical argument bytes. Delivery is at least once. The same key and the same arguments do not append a second event. The same key with different arguments fails and runs `else` once. The hash is stored, so a reload does not forget the mismatch. Messages from one effect run in source order, and a later one waits until the earlier one has an outcome. `else` also runs when the later effect rejects, and that event carries the same key, so a duplicate does not compensate twice. `pending` on the first effect stays until the later effect commits, or the `else` effect commits. `stop` removes a message that has not run. A crash after the first commit reloads the message and delivers it again.

This is the delivery. One process can still run both commits in one turn when nothing holds them apart. The same message can also leave one log and commit on another. The sender keeps it until the other log has the key. A duplicate there does not append again. The sender's own values stay as they were. If the node that holds a domain stops, that domain does not answer. Replication and failover are not this milestone.

#### Reference data

An effect does not read a second domain. A price list that every domain needs is an explicit replica, copied in, not a live read.

```sky
replica listed of price = 5
```

`listed` can move on its own. Writing it where the current `price` is required does not compile, and neither does comparing the two. A later effect that only reads `listed` does not read `price`.

#### What may be copied

A value allowed onto a device, through a view, is not thereby allowed onto another node. A `message` is its own declaration, with its own `allow`. The value that crosses keeps only the fields that declaration lists. A `personal` field keeps its mark.

A `personal` value that is copied keeps its mark. It enters the index of every place it was stored, including a message that has not been delivered. `forget` clears those places on this log, and it sends a deletion to every log that already committed a copy. `forgotten caller` is true only when the local index is empty and every delivered copy has been confirmed deleted. Until that acknowledgement, `forgotten` is false. A node that never answers leaves `forgotten` false. That is not replication and not failover. A `secret` still does not appear in a message, any more than it appears in a patch.

`allow`, views, secrets, and personal fields do not get looser because there are more machines.

#### Tests

0.2.0 is held in place by tests. The domain behavior in this repository is held the same way: a deterministic network delays, duplicates, drops, and reorders a message, and a crash sits between the two commits. `skelpy test --simulate --nodes` runs the same tests on several nodes, with a network that loses, repeats, and reorders what goes between them, and restarts a node. `forget` of a copy already committed on another log stays unfinished until that log confirms the deletion. If the other node never answers, `forgotten` stays false.

This is not absolute consistency at an unbounded scale. The absolute consistency stays inside the domain. The scale grows by adding domains, not by making one log pretend to be many.


## Phase 6. Running in the real world

**6.1 Updates without downtime (C3).** Built on `main` ([updates](design/updates.md)): the check of a new version against the log, `skelpy check --log`, with `retired` for a name given up on purpose, a new version that takes the place of the running one with `--take-over`, and the windows brought to it where they are. A cluster updated node by node is a later step, with its own design. A new version is checked against the log before it starts, takes over from the running one on the same address, and open windows are brought to it where they are.

**6.2 A security report from the program (C4).** Built on `main` ([security](design/security.md)): `skelpy security`, the report and its bill of materials, with the manufacturer's part read from `sky.json` and the tests as evidence, through `skelpy mcp` too, and each project's report held complete in CI. The surface and the guarantees of 4.3, with the gates, the secrets, and what crosses to other systems, written as the documentation the Cyber Resilience Act asks for.

**6.3 An agent on a running server (AI5).** Built on `main` ([operate](design/operate.md)): the reads, on this machine and signed from another; the changes, `server_call` and `server_forget`, each run once a person says yes through the protocol's request for input; and the skill and `AGENTS.md` that `skelpy agents` writes, saying how to work on a program that runs. Tools of `skelpy mcp` that read a running server, its state, its log, `why`; tools that change it are signed by the operator's key and confirmed by a person through the protocol's input requests.

**6.4 Offline windows with the same rules (C1).** After phase 7, on its client library. A window keeps what its views gave it and the effects called while offline; the server runs each behind the same `allow`, and a refused one comes back as a refusal.

**6.5 Constrained writing (AI6).** Part of phase 7, where the grammar is written once as a specification. The grammar published for constrained decoding (GBNF, Lark), so a model that writes through such a decoder cannot write Skelpy that does not parse.

## Phase 7. A foundation of its own

Skelpy is rebuilt in Rust, on a runtime of its own, for any client and not only a browser, and the rules too rigid for the programs people write are made flexible by declaration ([foundation](design/foundation.md)). It comes before 6.4, which is built on its client library, and 0.6.0, the last release in TypeScript, ships what is on `main` before it starts. New features of the language wait for the switch, so nothing is made twice. *Why:* Skelpy's guarantees ended where another language's runtime began, one thread ran every domain, and only a browser could reach a program.

**7.1 A conformance suite.** The behaviour of `skelpy`, held from outside the code: programs and their mistakes, the tools' JSON, the protocols' bytes, logs of every format, and the browser's scripts. The TypeScript build passes it first.

**7.2 The port, to the switch.** The core, the runtime, the server and the browser's client, and the tools, in Rust, each held by the suite; then one binary for each system, released as 0.7.0, when the suite passes, every log opens, and no benchmark is slower.

**7.3 The rules made flexible.** Domains of several rows, an effect that waits and then writes, checkpoints and an archive of the log, the program's bounds, a name made again, and kinds always known ([design limits](design-limits.md#decided-for-the-new-base)).

**7.4 The language.** Kinds of numbers and data, `Result` and `?`, `match`, pures that loop and take functions within a budget, generics and interfaces, a standard library, tests for all values, and `bench`.

**7.5 A fast runtime.** A thread for each core, persistent collections, `io_uring`, and a published comparison with Node, Elixir, and Rust stacks on the same programs.

**7.6 Identity.** Authenticators beside the session: tokens and keys for machines, and client certificates; `system` callers in the program.

**7.7 Any client.** The protocol of data, the client library in Rust, the clients made from the program, a screen with no template, and a terminal client and a phone's application as the proof.

**7.8 Rust beneath Skelpy.** Native functions and native systems through a fence, crates as packages, and the runtime as a library with a C interface.

**7.9 The tools of a language.** A language server, a formatter, `skelpy doc`, and a debugger that replays the log.

**7.10 Machine code.** Effects and pures compiled with Cranelift in the build of a server.

## Not now

- **MongoDB.** The decision is written in [databases](design/databases.md): the owner chose to leave it for now.

## Done in another form

- **Window names as a namespace (I-25).** The server checks every value a window keeps against the kind the compiler found for that name on that screen ([reference](reference.md#what-a-window-sends)), which is what the idea was for; a declaration of the kinds by hand would add nothing the compiler does not already know.
