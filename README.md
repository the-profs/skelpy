<h1 align="center">Skelpy</h1>

<p align="center">
  <b>One program for the screen and the server. A compiler that knows who may see each value.</b>
</p>

<p align="center">
  <a href="https://the-profs.github.io/skelpy/"><b>the-profs.github.io/skelpy</b></a>
</p>

<p align="center">
  <a href="https://github.com/the-profs/skelpy/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/the-profs/skelpy/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/the-profs/skelpy/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/the-profs/skelpy"></a>
  <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
</p>

Skelpy is a programming language in which the server and the screens are one program. A `.sky` file holds the data, what is worked out from it, what may change it, the tests, and the rules on who may see what. A `.skyview` file beside it holds a screen, in HTML with any CSS, Tailwind included, as a Vue file does. The server, the live updates between them, and the checks are Skelpy's: the compiler checks every rule before the program runs.

```sky
export shared stock = 5

export effect buy() {
  allow anyone
  stock <- stock - 1
}
```

```skyview
<!-- Page.skyview -->
<skelpy setup screen>
  import app { stock, buy }
</skelpy>

<template>
  <main>
    <p>{stock} left</p>
    <button @click="buy()">buy</button>
  </main>
</template>
```

Open that program in two windows and buy in one. The other one shows the new stock straight away. You did not write a request, an endpoint, a cache, a socket message, or a view-model: the compiler works out what the screen receives from what its template reads.

![Two windows. Buy on the left, and the right shows the same stock.](docs/two-windows.gif)

## Why Skelpy

- **One program, both sides.** The device draws and reacts. The server keeps the real values. The language knows what lives where, and what crosses between them.
- **Your markup, your CSS.** A screen is a template of HTML with holes and a few attributes, `{seats}`, `@click`, `s-if`, `s-for`; components are used as in Vue, with typed props and slots. Skelpy passes values and states, never a look.
- **Live by default.** Every window sees a change as soon as it commits. A list reaches a phone as a window of rows, and only the rows that changed are sent again.
- **Privacy the compiler checks.** A person's data is a kind of value, `Personal[T]`. Wherever it goes, the compiler follows it, and stops it from going anywhere it must not. `forget caller` erases a person, from the log and from every copy of it.
- **Rules you can read.** `skelpy map` prints the program's rules in plain words: who may call each effect, what it changes, and who sees each field, ending with the guarantees, where each value can go, one sentence each. Each mistake has a page that shows it fixed.
- **A log you can replay.** Every commit is one event in a log, so you can see the state at any instant, copy the log, and restore it.
- **Built to be written by AI too.** `skelpy mcp` serves the language, its documentation, and its checker to an AI agent.

## A program in one page

[`examples/life`](examples/life) is Conway's Game of Life: a board of cells, each alive or not, from which the next generation is worked out. Every window sees the same board, and may turn a cell. `life.sky` holds the board and its rules:

```sky
// A glider, which walks across the board and comes back on the other side.
export shared alive: Set[(Int, Int)] = Set.of([(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)])

// How many steps the board has made.
export shared generation = 0

// How many cells a side of the board has.
export pure side() -> Int { 12 }

// Every cell of the board, by its column and its row.
export pure cells() -> List[(Int, Int)] { (0..side() * side()).map(|n| (n % side(), n / side())) }

// How many of the eight cells around one are alive, on a board whose edges meet.
pure around(all: Set[(Int, Int)], x: Int, y: Int) -> Int {
  let near = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
  near.count(|(right, down)| all.has(((x + right + side()) % side(), (y + down + side()) % side())))
}

// A cell with three around it is alive next, and one with two stays as it is.
pure next(all: Set[(Int, Int)]) -> Set[(Int, Int)] {
  Set.of(cells().filter(|(x, y)| match around(all, x, y) {
    3 -> true
    2 -> all.has((x, y))
    _ -> false
  }))
}

// A row of the board as a text, a `#` for each cell that is alive.
export pure row(y: Int) -> Text {
  (0..side()).fold("", |line, x| line + if alive.has((x, y)) { "#" } else { "." })
}

// Works out the next generation.
export effect step() {
  allow anyone
  alive <- next(alive)
  generation <- generation + 1
}

// Turns a cell over: one that is alive is no more, and one that is not is.
export effect turn(x: Int, y: Int) {
  allow anyone
  let cell = (x, y)
  alive <- if alive.has(cell) { alive.without(cell) } else { alive.with(cell) }
}

test "three in a row turn over, and turn back" {
  alive = Set.of([(4, 5), (5, 5), (6, 5)])
  step() as anna
  expect alive == Set.of([(5, 4), (5, 5), (5, 6)])
  step() as anna
  expect row(5) == "....###....." and generation == 2
}

test "a glider is the same after four generations, one cell further" {
  let first = alive
  step() as anna
  step() as anna
  step() as anna
  step() as anna
  expect alive == Set.of(first.list().map(|(x, y)| (x + 1, y + 1)))
}
```

and `Board.skyview` the screen, styled by its own `life.css` (left out here):

```skyview
<!-- Board.skyview -->
<skelpy setup screen>
  import life { alive, cells, generation, side, step, turn }
</skelpy>

<template>
  <main class="life">
    <h1>Generation {generation}</h1>
    <div class="board" style="--side: {side()}">
      <button s-for="(x, y) in cells() key (x, y)" :aria-pressed="alive.has((x, y))" aria-label="{x}, {y}" @click="turn(x, y)"></button>
    </div>
    <p>{alive.length()} cells are alive</p>
    <button @click="step()">Next</button>
  </main>
</template>
```

Here is what each part does.

| In the program | What happens |
| --- | --- |
| `shared alive` | The board is on the server, and each window has the last one committed. When a cell turns, a window is sent that cell, and not the board. |
| `pure next` | What a `pure` works out, it works out from what it is given, and changes nothing. Its kinds are known before the program runs. |
| `near.count(\|...\| ...)` | What is asked of a list is a method that takes a function: `filter`, `map`, `find`, `any`, `all`, `count`, `sum`, `fold`. A chain of them goes over the list once. |
| `match` | One case for each value. Leave out `_`, and the program does not compile: the compiler says which value has no case. |
| `effect step` | A transaction. It writes all that it writes, as one event of the log, or nothing. `allow` says who may call it. |
| `test` | The test runs with `skelpy test`. `skelpy test --simulate` runs it a thousand times, each time with messages delayed, reordered, or delivered twice, other systems that answer late, and the server stopped and started again, in between. |

## A program that knows people

When a program holds something about a person, the compiler knows whose it is. [`examples/bistro`](examples/bistro) is a small restaurant. Guests book a table, each guest's name stays their own, a note is shown only to the guest who wrote it, and everyone sees how full the evening is without receiving anyone's booking. `bistro.sky` holds the data and the rules:

```sky
record Booking {
  id: Id
  personal name of id: Text
  seats: Int
  note: Text
}

view Table(Booking) {
  allow anyone
  id
  seats
  note to id
}

shared bookings: List[Booking] = []
shared tables = 12

export flow tonight(bookings) as Table limit 20 sort seats

export effect book(personal name of caller: Text, seats: Int, note: Text) {
  allow anyone
  if seats < 1 or seats > tables {
    reject "from 1 to {tables} seats"
  }
  bookings[caller] <- Booking { id: caller, name: name, seats: seats, note: note }
}

export effect forget_me() {
  allow anyone
  forget caller
}

test "a table for two, and none for thirteen" {
  session anna
  book("Anna", 2, "by the window") as anna
  expect bookings.length() == 1
  book("Anna", 13, "") as anna
  expect reject "from 1 to 12 seats"
}
```

and `Home.skyview` the screen, styled by its own `bistro.css` (left out here):

```skyview
<!-- Home.skyview -->
<skelpy setup screen>
  import bistro { book, forget_me, tonight }
  local name = ""
  local seats = 2
  local note = ""
</skelpy>

<template>
  <main class="bistro">
    <h1>{tonight.count()} tables booked, {tonight.sum(|b| b.seats)} seats</h1>
    <form s-form @submit="book(name, seats, note)">
      <label>Your name <input s-model="name" /></label>
      <label>Seats <input s-model="seats" inputmode="numeric" /></label>
      <label>A note only you see <input s-model="note" /></label>
      <button :aria-busy="pending book">Book</button>
      <p s-if="refusal book is some(why)" role="alert">{why}</p>
    </form>
    <ul>
      <li s-for="b in tonight key b.id">
        {b.seats} seats<span s-if="b.note is some(mine)">, your note: {mine}</span>
      </li>
    </ul>
    <button @click="forget_me()">Forget me</button>
  </main>
</template>
```

| In the program | What happens |
| --- | --- |
| `personal name of id` | The name belongs to the guest. It never reaches another window, the log keeps it sealed with the guest's own key, and `forget caller` deletes that key, so no copy or backup can be read for it either. |
| `view Table` | A window receives only the fields a view lists. The name is not one of them, so no screen can show it. |
| `note to id` | The note reaches the window of the guest who wrote it. Every other window gets an empty slot. |
| `flow tonight ... limit 20` | A window receives at most 20 rows, and only the rows that change are sent again. |
| `tonight.count()`, `tonight.sum(...)` | The server works out these totals over every booking and sends only the numbers. |
| `reject` | A refusal is an answer the caller sees, and nothing is written. |

## The compiler stops the leaks

Copy a guest's name into a value that every window receives, and the program does not compile:

```sky wrong
shared last_name = ""

effect book(personal name of caller: Text, seats: Int) {
  allow anyone
  last_name <- name
}
```

```text
error: a personal value needs a personal field
 --> leak.sky:5:13
  |
5 |   last_name <- name
  |             ^
  = see: skelpy explain personal-leak
```

The compiler follows the type, not the name, so a `let`, a list, or a pure function called on the name does not get it past the check. Other rules work the same way:

- **A `secret`** is a database connection or a key. It is never stored, shown, or sent.
- **`declassify`** publishes a sum, a count, or a mean of at least five people, or as many as it says and never fewer than three, `declassify(total, 10)`, and a new figure only when as many rows differ from the last one.
- **A `replica`** is a copy that may be old, of the kind `Replica[T]`. It is never taken for the value it copies:

```sky wrong
shared price = 900
replica quoted of price = 900

effect bargain() reads quoted {
  allow quoted < price
  price <- quoted
}
```

```text
error: quoted is a replica of price, and it is not compared with it
error: a replica of price is not written into price
```

Every kind of mistake has a page: `skelpy explain replica-kind` prints what the mistake means and shows the program fixed. `skelpy check --fix` makes the edits the compiler is sure of.

## The rules, in plain words

`skelpy map examples/bistro/bistro.sky` prints the program for someone who reviews its rules rather than its code:

```text
Effects
- book(personal name of caller: Text, seats: Int, note: Text)
  allowed when: anyone
  run by: screen Home
  changes: bookings (a row)
- forget_me()
  allowed when: anyone
  run by: screen Home
  forgets a person

Views
- Table of Booking: id, seats, note to id; to anyone

Personal data
- Booking: name of id

Who sees each field
- Booking.id: seen by anyone, through view Table and flow tonight on Home
- Booking.name: personal data of id; no window sees it
- Booking.seats: seen by anyone, as the sum of tonight on Home, and not row by row; anyone, through view Table and flow tonight on Home
- Booking.note: seen by only the person id names, through view Table and flow tonight on Home

Screens
- Home, open to: anyone
  shows: the count of tonight; the sum of tonight; tonight
  calls: book; forget_me
```

`skelpy map --field Booking.note` answers "who can see this?" in one line. `skelpy map --diff old.sky` prints only what a change did, one line each, so a pull request that widens who may see a field shows it in the review.

## What else is included

| | |
| --- | --- |
| **Databases** | PostgreSQL, MySQL, and SQLite. A query waits outside the transaction, and a write goes through an outbox, delivered once by its key. `skelpy check --db` asks the database about every statement before the program runs. |
| **Organisations kept apart** | `tenant Company members Member`: every row belongs to one company, an effect and a window read only their company's rows, and what would cross from one company to another does not compile. |
| **Permissions as relationships** | `relation members of Project in memberships by project`, and `allow caller in project.members as Owner` in an effect, a view, or a screen: who may do what is a row of data, a window is sent the rows of its person's projects, and a relation `across tenants` lets a guest of another company into only what it names. |
| **Messages between effects** | `after 0.ms take(line.product, line.qty) key line.id then done(id) else undo(id)` is a step that runs once, survives a restart, and says what follows. A bounded `for` sends one message for each line. |
| **Durable log** | Every commit is an event appended to the log, a store of Skelpy's own, made durable before the answer is sent. `skelpy dev --at <instant>` shows the state as it was then. `skelpy copy` and `skelpy restore` back the log up and put it back. |
| **Slow networks** | `skelpy dev --slow` shows what a phone on a weak connection would wait for. Each patch shows its size. |
| **Why it changed** | Under `skelpy dev` each patch says its cause in the browser's console: `buy, called by another person: stock 6 -> 5`. |
| **Addresses** | Each screen has its own URL, so the browser's back button and a reload work. |
| **Modules and packages** | `use` another file. `skelpy add` installs a package, which is signed and checked against its hash. `skelpy move` moves a declaration and rewrites every file that names it. |
| **One file to ship** | `skelpy build` writes a standalone server for Windows, Linux, and macOS, which needs nothing else installed. |
| **AI agents** | `skelpy mcp` gives an agent the documentation and `check`, `test`, and `map`, reads a running server, and changes it once a person says yes. `skelpy agents` writes `.mcp.json`, a section of `AGENTS.md`, and an Agent Skill into a project. |

## A piece at a time

Skelpy comes apart. A program with its screens, its server, and its log in one file is **Skelpy One**, and it is what is built today. Each of its four pieces is also meant to be taken alone, into a stack that is not Skelpy's, by people who go on writing in their own language:

| Piece | What it is | In the place of |
| --- | --- | --- |
| **Skelpy Front** | The screens: a `.skyview`, checked against the kinds of what it shows, and live | React, Vue, Svelte |
| **Skelpy Back** | The server: the effects, who may call them, and data that stays live | Express, Phoenix, axum, and what is written around them |
| **Skelpy Store** | The log: every change an event, replayed, gone back to, and a person erased from every copy | PostgreSQL, SQLite, KurrentDB, as where an application keeps its data |
| **Skelpy Native** | The clients: an application on a phone, a computer, a terminal, or a device | The layer of data each application writes by hand |

The language is what the four are written in, and the checks of a person's data and the tools for agents come with each. Today Skelpy Back already works beside PostgreSQL, MySQL, and SQLite, is called by another system through a `gate`, and calls one as a service; the rest of what lets a piece be taken alone, an interface over HTTP, a package of TypeScript written from the program, a screen as an element of any page, the store as a library, is designed and not built. [The foundation roadmap](docs/foundation-roadmap.md#the-pieces) says which step makes each piece whole, and [a piece at a time](docs/design/pieces.md) the form of the code.

Each piece is measured beside what it replaces, and every number is published, the ones Skelpy loses too: the server beside Node.js, Phoenix, and axum, and the store beside PostgreSQL, SQLite, and KurrentDB, in [the comparison](docs/compare.md).

## Get started

Install `skelpy`, one file that is the whole command, from the [latest release](https://github.com/the-profs/skelpy/releases/latest), checked against the sums the release publishes:

```sh
curl -fsSL https://raw.githubusercontent.com/the-profs/skelpy/main/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/the-profs/skelpy/main/install.ps1 | iex
```

`SKELPY_VERSION=0.5.0` installs that release, and `SKELPY_INSTALL` names the folder it goes into, `~/.local/bin` unless said, or `%LOCALAPPDATA%\Programs\skelpy` on Windows, which the installer puts on your PATH. Or download the file for your system from the release yourself. The command runs on Linux with glibc 2.28 or later, every distribution since 2018 but those with musl, as Alpine, on x64 and ARM; on macOS, on Intel and on Apple's chips; and on Windows on x64.

```sh
skelpy dev examples/bistro/bistro.sky
```

Open [http://localhost:4173](http://localhost:4173) in two windows, or on two devices with `--host 0.0.0.0`.

To work on the language itself, use [Rust](https://rustup.rs), which `rust-toolchain.toml` pins and rustup installs:

```sh
git clone https://github.com/the-profs/skelpy.git
cd skelpy
cargo test --workspace
cargo run --release -p skelpy -- dev examples/bistro/bistro.sky
```

`cargo run --release -p skelpy --` is the `skelpy` command, and `cargo build --release -p skelpy` writes it to `target/release/skelpy`. A command of a program takes the program first, by its file or its folder, and in its folder it may be left out: `skelpy check`. The commands you will use most:

| Command | What it does |
| --- | --- |
| `skelpy dev <file.sky>` | Run the program and serve its screens while you write it |
| `skelpy check <file.sky>` | Compile and list every mistake; `--db` asks the databases too, `--fix` applies the sure edits |
| `skelpy test [file.sky \| folder]` | Run the tests; `--simulate` runs them with a network that misbehaves |
| `skelpy bench [file.sky \| folder]` | Measure the benches: how long the lines of each take, and how that grows with what they are given |
| `skelpy map <file.sky>` | Print the program's rules in plain words; `--field Record.field` says who sees one field, `--diff old.sky` what changed |
| `skelpy doc <file.sky> [name]` | Write the pages of a program or a package from its comments, its signatures, and its tests; with a name, print what is said of it |
| `skelpy surface <file.sky> [Screen]` | Print what a screen receives and may call, and where each value lives |
| `skelpy why <file.sky> [Screen] <name>` | Say how a value reaches a screen, or which events of the log made it |
| `skelpy place <file.sky>` | Print where each domain runs on many nodes, and why |
| `skelpy explain <kind>` | Print the page of a kind of mistake, with the program fixed |
| `skelpy build <file.sky>` | Write a standalone server for each system under `dist/` |
| `skelpy status <file.sky>` | Say how the running server goes, what waits, and why |
| `skelpy person <file.sky> <id>` | Print as JSON everything held about one person |
| `skelpy processing <file.sky>` | Print the record of processing (GDPR article 30) |
| `skelpy security <file.sky>` | Write the security report the Cyber Resilience Act asks for, and the software bill of materials |
| `skelpy forget <file.sky> <id>` | Clear everything personal about one person; with `lost-keys` for the Id, go on without the people's keys a log lost |
| `skelpy mcp` | Serve the language to an AI agent |

`skelpy --help` lists all of them, and the [reference](docs/reference.md#commands) explains each one.

## More examples

- [`examples/life/life.sky`](examples/life/life.sky): the Game of Life above, worked out with methods on lists and sets.
- [`examples/stock/stock.sky`](examples/stock/stock.sky): a count that every window shares, with a local panel, presence, a preview, and tests.
- [`examples/register/register.sky`](examples/register/register.sky): a list of records, a view that hides a field, and a second screen.
- [`examples/rooms/rooms.sky`](examples/rooms/rooms.sky): forms, refusals shown in place, and a URL for each screen.
- [`examples/notes/notes.sky`](examples/notes/notes.sky): a long list scrolled one window at a time, and a dialog.
- [`examples/signup/signup.sky`](examples/signup/signup.sky): an input that refuses a text, with its label and its hint.
- [`projects/`](projects): complete programs, restaurant bookings, a language school's courses, and the projects of companies kept apart, each with its tests and a check in a browser.

## Status

The latest release is [0.6.0](https://github.com/the-profs/skelpy/releases/tag/v0.6.0): Skelpy rebuilt in Rust on a runtime of its own, one binary of about 20 MB for Linux on x64 and ARM, macOS, and Windows, with a log kept in a store of its own and the browser's window compiled to WebAssembly.

On `main`, not released yet, the language computes: every kind is known before the program runs; numbers of every size, decimals that are exact, days, instants, bytes, tuples, maps, and sets; `Result`, `?`, and `match`; loops, functions, and pures that call themselves, with their steps counted; enums whose tags hold values, kinds that are taken, and interfaces; and what is asked of a list, written one way. The [foundation roadmap](docs/foundation-roadmap.md) says each step, and the [changelog](CHANGELOG.md) lists it all.

Skelpy is at its best where several windows look at data that changes: a board, a game by turns, a stock, a timetable, a queue, a shared list, a back office. It is a poor fit for a site of pages that never change, a batch job with no interface, or an app that is mostly local animation with no shared data.

## Documentation

| | |
| --- | --- |
| [Guide](docs/guide.md) | The model, from the first screen to messages between effects |
| [Reference](docs/reference.md) | Every form, every command, and what the server checks |
| [Mistakes](docs/errors.md) | Each kind of mistake, with a wrong program and the program fixed |
| [Grammar](docs/spec/grammar.md) | The grammar, written once, and published from it as GBNF and Lark for constrained decoding |
| Specifications | [The bytes of a value](docs/spec/values.md), [the log](docs/spec/log.md), [the protocols](docs/spec/protocols.md), and [the generator of a seed](docs/spec/seed.md), which every build of Skelpy keeps |
| [Design limits](docs/design-limits.md) | The rules the language keeps on purpose, and why |
| [Known limits](docs/limits.md) | What is not built yet |
| [Roadmap](docs/roadmap.md) | What comes next, phase by phase |
| [Research](docs/research.md) | What would make Skelpy worth choosing, with sources |
| [Measure](docs/measure.md) | How well an AI model writes Skelpy compared with TypeScript |
| [The comparison](docs/compare.md) | The programs of `projects/` beside the same programs on Node.js, Phoenix, and axum, under one load, and the store beside PostgreSQL, SQLite, and KurrentDB |
| [A piece at a time](docs/design/pieces.md) | Skelpy Front, Back, Store, and Native, each taken alone into a stack that is not Skelpy's |

## Contributing

`cargo test --workspace` runs the language's test suite, the [conformance suite](conformance/README.md) what `skelpy` does from outside, and `target/release/skelpy test examples` (and `projects`, and `measure`) the tests of the programs of the repository. All must pass before you propose a change. See [CONTRIBUTING.md](CONTRIBUTING.md), and [SECURITY.md](SECURITY.md) to report a vulnerability.

## License

[MIT](LICENSE)
