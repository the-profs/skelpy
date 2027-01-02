# The comparison

Status: steps E4 and E5 of the [foundation roadmap](foundation-roadmap.md), measured on 31 December 2026, on main and not released yet. E4 is the programs side by side, and E5 the pieces that are taken alone, each beside its own kind: [the stores side by side](#the-stores-side-by-side) and [the screens side by side](#the-screens-side-by-side). The code is in [`compare/`](../compare), and [how to run it again](#how-to-run-it-again) gives the numbers of another machine.

The three programs of [`projects/`](../projects) are written three more times, each on a stack people build such programs on today, and the same load is played against the four through their windows. It answers what a program in Skelpy costs beside the same program built by hand: in visits answered, in time, in processor, in memory, and in lines.

It is one small machine, three programs, and a load written by the people who make Skelpy. [What the numbers say](#what-the-numbers-say) says where Skelpy is ahead and where it is behind, and nothing here is a claim about a program or a machine that was not measured.

## What is compared

| Stack | What a program is on it | Measured with |
| --- | --- | --- |
| `skelpy` | The program of `projects/` as it is, built by `skelpy build --host`: one process, one thread for the state, and the log in a folder of its own. | This repository, at the commit of the results |
| `node` | One process of Node.js, with `ws` for the windows and `pg` for PostgreSQL, sixteen connections. | Node.js 26.15.1, `ws` 8.23.4, `pg` 8.23.1, PostgreSQL 16.16 |
| `phoenix` | A release of Elixir, with Phoenix channels on Bandit and Ecto for PostgreSQL, sixteen connections. | Elixir 1.20.5 on Erlang/OTP 29.2.1, Phoenix 1.8.19, Bandit 1.16.0, Ecto 3.15.0, Postgrex 0.23.1, PostgreSQL 16.16 |
| `axum` | One process of Rust, with axum on tokio and SQLite inside it. | Rust 1.97.0, axum 0.8.9, tokio 1.55.1, rusqlite 0.44.0 with the SQLite 3.55.0 it carries |

Each port locks its versions (`package-lock.json`, `mix.lock`, `Cargo.lock`). PostgreSQL is as Ubuntu 24.04 installs it, with nothing changed: `synchronous_commit` and `fsync` on, 128 MB of shared buffers. `projects/courses` tells a registry that is not its own who is admitted: a file of SQLite for Skelpy, as the program says, and for the `axum` port; a second database of the same PostgreSQL for the other two.

A port is a server and no page. A window is a WebSocket that is sent the page whole when it opens, as data, and then what changed of what it shows; the tool plays the browser, so what is checked and timed is what a page is sent, the same on every stack. A port is written as someone who knows its stack would write it for these loads, with what the stack gives: statements prepared once and a pool on PostgreSQL, one writer whose waiting calls share a commit on SQLite, processes and PubSub on Phoenix.

How long each is, in lines that are neither empty nor a comment:

| Program | Skelpy | Node | Phoenix | axum |
| --- | --- | --- | --- | --- |
| `booking` | 109 | 303 | 404 | 465 |
| `teams` | 79 | 273 | 376 | 480 |
| `courses` | 204 | 446 | 632 | 715 |

The lines of Skelpy are the program without its tests and without its pages, which a port does not have; those of a port are its code and the tables it makes, and for Phoenix its configuration and migrations too.

## The same behaviour

`skelpy-compare check` runs the checks of a program against a server of any stack: 34 in all, 11 of `booking`, 10 of `teams`, and 13 of `courses`. A check is a test of the program's own test file, or a step of its browser test, played through windows, so it reads only what a page is sent and what a call was answered. Nine more ask what `skelpy test --simulate` tries of a program of Skelpy and a port has to be asked from outside: that people who act at once come to what the rules allow.

- **`booking`**: a guest books and the seats are taken; a full slot declines and leaves the seats alone; a slot gives the seats it has to whoever they are enough for; a party is one to eight, and a guest holds one booking; a cancelled booking gives the seats back; only the host opens slots; forgetting a guest removes the name and keeps the seats taken; the quoted deposit moves when the host publishes it; guests at once take no more seats than a slot has; two requests of one guest at once hold one booking; what one window does the others see.
- **`teams`**: a new person is in no company; making a company makes its maker its first member; a company has a name; a member adds projects and finishes them; a page shows a company's first hundred projects; a member adds a person by their number; a person in two companies sees each in its own; a person who is no member is not let in; members who add one person at once make one member of them; people who make companies at once each work in their own.
- **`courses`**: a student enrols and takes a seat, and the next one waits; a student holds one place in a course; a student who withdraws passes the seat to the first who waits; the last to withdraw gives the seat back; only the teacher of the course marks, and only a student admitted; only the office opens courses and adds seats; the office says a title and how many seats; a student forgotten keeps the place, and loses the name and the mark; the teacher sees the class by name, and no student another's; students at once take no more seats than a course has; two enrolments of one student at once hold one place; students who withdraw at once pass each seat to one who waits; what one window does the others see.

Every stack passes every check. The checks found a mistake in a program of Skelpy too: `projects/teams` wrote a new member in a job of its own, after the effect that had looked for one, so two members who added the same person at once made two members of them. No test of the program asked; `skelpy test --simulate` finds it now that one does, and the effect that looks writes.

## The same guarantees

A port promises what the program promises, since a faster server that promises less is another program.

- **Answered is on disk.** A call is answered once what it changed is durable: a commit of PostgreSQL with `synchronous_commit` on, a commit of SQLite in WAL mode with `synchronous = FULL`, the `fdatasync` of Skelpy's log.
- **A window is told.** What changes of what a page shows is sent to every window that shows it, without the window asking, and a window never shows something older than it showed. Two calls that change one row are not always heard of in the order they were committed, so each row of a port carries a version, and each window keeps what it shows of each list.
- **At once comes to the rules.** No slot or course gives more seats than it has, a person holds one place, a seat given back goes to one who waits. The ports say it to their database, with a row locked or a statement that only changes a row that still allows it, and SQLite has one writer.
- **The registry holds each admission once**, though a server may stop between its own commit and the registry's. A port writes what it owes the registry in the transaction that admits, and a worker sends it and marks it sent, by a key the registry refuses twice; Skelpy does so for any write to a database.
- **A person is forgotten.** Their name, their phone, and their mark go from every page, and what they held stays held.

## What a port does not do

A port does what the program says, and not what Skelpy does for every program without being asked. So the four are the same program for the people who use it, and not for the one who runs it, and the numbers of a port are of less work:

- **No history.** Skelpy's log holds every change, who made it, and through which call, which `skelpy why`, `skelpy person`, and a replay read. A port holds the rows as they are now.
- **No sealed values.** Skelpy writes a person's values sealed with that person's key, and `forget` deletes the key, so no segment, checkpoint, archive, or copy holds them after. A port clears the columns; what the database's own log, a replica, or a backup holds of them stays.
- **No quotas.** Skelpy bounds the windows and the calls of an address and of a person. A port takes what it is sent.
- **No commands for an operator**, beyond the calls the checks need: no status, no copy and restore, no take-over by a new version.
- **No tests of the orders things happen in.** A port has the checks of this comparison, from outside.
- **No pages.** The pages of Skelpy are part of the program, checked with it; a port sends data.

## The load

A load is a number of visitors who each make one visit after another, with no pause, for as long as it is measured. A visit opens a window, does what a person comes to do, waits until the page shows it, and closes. Each visit is of a new person, but for the members of `teams` who come back.

- **`booking`, an evening.** Twelve slots, ten with seats for everyone and two of 40 seats that fill. A guest opens the page, asks a slot that the page says has the seats for a party of one to eight, and waits for the page to say confirmed or declined. One guest in eight then cancels.
- **`teams`, a working day.** One visit in eight makes a company: a new person makes it, adds two projects, and adds a colleague by their number; the colleague, whose first page shows the company, goes in and finishes a project. The other visits are of a member who comes back: the first page shows their companies, they go into one, add a project, and finish one. A company is left alone at sixty projects.
- **`courses`, a term.** Twelve courses, each with its teacher, ten with seats for everyone and two of 40 seats that fill. A student opens the page, enrols in a course, and waits for the page to say admitted or waiting. Of one student in eight the teacher then marks the one admitted, from a window of their own, and the student's page says the mark; one in eight withdraws. Each admission is told to the registry.

In `booking` and `courses` one visit in a hundred ends with its person asking to be forgotten, and waiting until the page no longer says their name.

Eight more windows stay open through a run of `booking` and of `courses`, and read what they are sent. When the run ends, each has to show what the visitors were told, the seats left of every slot or course, and so does a page opened then. `courses` also counts the rows of the registry where it is kept, which has to hold as many students as seats are taken. `teams` has no page that everyone sees: when a run ends, a member opens each company the visits made, the first two hundred of them, and it has to show the projects the visits left it, done or not. A run that does not end so is not a result. None did.

A run is a server started on a database that holds nothing, three seconds of load that are not measured, and ten that are. The quotas of Skelpy stay on: each device of the load comes from an address of its own, said by the header of a proxy the server is told to trust. Each program is run on each stack with 1, 16, and 64 visitors, three times, the stacks one after the other in each round, so that a machine that changes its pace changes it for all. A table gives, of each number, the middle one of the three runs.

`founds` of `teams` is one message and its answer on Skelpy, where the effect that makes a company moves the window into it, and two on a port, a call and then the page of the company asked for.

## What is measured

- **Visits a second**: the visits that ended in the ten seconds, by ten.
- **A step**: from the call sent to the page showing what it did, so the answer and the change both. `opens` is from the connection asked for to the page whole. A table gives the time half the steps took and the time 99 in 100 took.
- **Processor**: the time of the processor that the processes of the stack were given in the ten seconds, by the visits. The processes are the server and those it starts, and PostgreSQL with them for the stacks that use it.
- **Memory**: what those processes hold when the run ends, each page counted once among the processes that share it (`Pss`).
- **The load's own processor**, since it runs on the same machine.
- **The registry**: how long after the last visit of `courses` it held every admission. The count is a command of its own, which takes about 40 ms, so nothing below that is seen.

## The machine

A container of a cloud: 4 cores of an Intel Xeon at 2.30 GHz shared with other tenants, 15 GB of memory, Linux 6.18, and ext4 on a virtual disk mounted with `nobarrier`.

Three things follow, for every table below.

- **The disk is quick, and does not flush.** An `fdatasync` returns in 0.1 to 0.5 ms and does not make the device write. All four stacks pay that same price for a commit. On a disk that takes milliseconds for it the numbers are others, and were not measured.
- **The load runs beside the server**, on two threads. With 64 visitors the four cores are full, and what a table says then is how the machine was shared, the load's part in the last column.
- **The pace changes.** The same run made twice differs by a tenth, sometimes more. A difference of a tenth between two stacks is none.

## What was found

The tables are what `compare/run.sh table` writes of the 108 runs in [`compare/results/`](../compare/results). A step is given as the time half of them took and the time 99 in 100 took. Every run ended with no visit failed and with what the program promises kept.

### booking

| At once | Stack | Visits a second | opens, ms | books, ms | cancels, ms | forgets, ms | CPU, ms a visit | Memory, MB | The load's own CPU, ms a visit | Runs |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | skelpy | 549 | 0.69 / 1.23 | 0.88 / 1.61 | 0.60 / 1.07 | 2.44 / 3.92 | 1.34 | 149 | 0.58 | 3 |
| 1 | node | 508 | 0.93 / 1.95 | 0.82 / 1.63 | 0.66 / 1.63 | 0.46 / 0.75 | 1.68 | 303 | 0.38 | 3 |
| 1 | phoenix | 276 | 2.00 / 3.13 | 1.32 / 2.44 | 1.05 / 1.97 | 0.76 / 1.84 | 3.99 | 324 | 0.41 | 3 |
| 1 | axum | 881 | 0.60 / 1.34 | 0.37 / 0.82 | 0.36 / 0.73 | 0.30 / 0.54 | 0.93 | 9.40 | 0.34 | 3 |
| 16 | skelpy | 2104 | 4.37 / 12.0 | 2.21 / 7.80 | 1.81 / 7.70 | 5.98 / 12.2 | 0.66 | 296 | 0.38 | 3 |
| 16 | node | 1513 | 5.17 / 10.5 | 4.09 / 9.11 | 3.69 / 8.59 | 1.99 / 5.10 | 1.32 | 332 | 0.36 | 3 |
| 16 | phoenix | 1300 | 6.73 / 12.4 | 4.60 / 10.4 | 4.06 / 9.21 | 2.58 / 5.54 | 2.53 | 324 | 0.30 | 3 |
| 16 | axum | 4133 | 1.82 / 9.07 | 1.26 / 8.35 | 1.13 / 7.91 | 1.04 / 7.29 | 0.44 | 21.4 | 0.18 | 3 |
| 64 | skelpy | 2459 | 16.1 / 34.4 | 7.10 / 20.7 | 5.69 / 19.8 | 12.5 / 22.3 | 0.66 | 351 | 0.39 | 3 |
| 64 | node | 1292 | 39.5 / 62.1 | 5.92 / 26.0 | 5.51 / 22.1 | 2.76 / 15.2 | 1.48 | 336 | 0.43 | 3 |
| 64 | phoenix | 1063 | 36.5 / 51.9 | 19.9 / 39.2 | 18.6 / 37.9 | 15.4 / 27.6 | 3.19 | 334 | 0.46 | 3 |
| 64 | axum | 4382 | 6.73 / 17.5 | 5.40 / 16.0 | 4.95 / 16.1 | 4.75 / 16.3 | 0.46 | 37.7 | 0.21 | 3 |

### courses

| At once | Stack | Visits a second | opens, ms | enrols, ms | withdraws, ms | is marked, ms | is forgotten, ms | CPU, ms a visit | Memory, MB | The load's own CPU, ms a visit | Runs |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | skelpy | 411 | 0.70 / 1.38 | 1.27 / 2.68 | 0.81 / 1.69 | 1.77 / 3.06 | 2.66 / 4.72 | 1.78 | 148 | 0.64 | 3 |
| 1 | node | 494 | 0.93 / 1.94 | 0.69 / 1.33 | 0.85 / 1.69 | 1.69 / 3.17 | 0.43 / 0.69 | 2.45 | 322 | 0.40 | 3 |
| 1 | phoenix | 236 | 2.26 / 3.29 | 1.25 / 2.00 | 1.54 / 2.28 | 3.60 / 5.38 | 0.88 / 1.23 | 6.07 | 349 | 0.46 | 3 |
| 1 | axum | 717 | 0.65 / 1.37 | 0.40 / 1.50 | 0.40 / 0.89 | 1.52 / 2.45 | 0.42 / 0.92 | 1.23 | 14.2 | 0.38 | 3 |
| 16 | skelpy | 1190 | 7.23 / 16.9 | 3.80 / 10.7 | 3.25 / 9.30 | 11.7 / 22.6 | 6.85 / 16.4 | 1.07 | 249 | 0.50 | 3 |
| 16 | node | 1320 | 5.61 / 13.3 | 3.98 / 9.46 | 4.98 / 11.2 | 7.55 / 16.1 | 2.32 / 5.45 | 1.68 | 358 | 0.33 | 3 |
| 16 | phoenix | 948 | 9.07 / 15.9 | 4.97 / 10.7 | 6.20 / 12.6 | 13.4 / 21.3 | 3.23 / 7.51 | 3.51 | 357 | 0.37 | 3 |
| 16 | axum | 2694 | 2.51 / 9.81 | 1.78 / 8.94 | 1.62 / 8.84 | 3.89 / 11.5 | 1.57 / 8.50 | 0.69 | 27.9 | 0.24 | 3 |
| 64 | skelpy | 1402 | 25.9 / 48.2 | 11.9 / 31.8 | 10.7 / 30.6 | 39.7 / 68.0 | 16.9 / 33.3 | 1.09 | 278 | 0.57 | 3 |
| 64 | node | 1248 | 36.1 / 65.3 | 6.61 / 19.9 | 8.54 / 28.8 | 39.3 / 70.6 | 3.82 / 12.6 | 1.73 | 356 | 0.42 | 3 |
| 64 | phoenix | 842 | 44.5 / 61.6 | 20.9 / 38.5 | 31.7 / 54.5 | 55.4 / 78.0 | 16.1 / 27.4 | 4.01 | 366 | 0.58 | 3 |
| 64 | axum | 3170 | 8.76 / 20.4 | 6.90 / 18.5 | 6.47 / 18.3 | 13.7 / 27.7 | 6.50 / 19.1 | 0.64 | 48.2 | 0.27 | 3 |

### teams

| At once | Stack | Visits a second | opens, ms | enters, ms | adds, ms | finishes, ms | founds, ms | joins, ms | CPU, ms a visit | Memory, MB | The load's own CPU, ms a visit | Runs |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | skelpy | 603 | 0.39 / 0.73 | 0.25 / 0.53 | 0.35 / 0.81 | 0.31 / 0.72 | 0.64 / 1.13 | 0.32 / 0.72 | 1.21 | 106 | 0.47 | 3 |
| 1 | node | 524 | 0.51 / 1.10 | 0.29 / 0.59 | 0.40 / 0.90 | 0.31 / 0.78 | 0.62 / 1.32 | 0.39 / 0.85 | 1.52 | 278 | 0.28 | 3 |
| 1 | phoenix | 249 | 1.19 / 2.27 | 0.75 / 1.38 | 0.71 / 1.44 | 0.64 / 1.33 | 1.50 / 2.92 | 0.78 / 2.30 | 3.11 | 321 | 0.43 | 3 |
| 1 | axum | 783 | 0.28 / 0.69 | 0.19 / 0.43 | 0.27 / 0.76 | 0.21 / 0.56 | 0.41 / 1.02 | 0.24 / 0.70 | 0.90 | 8.60 | 0.23 | 3 |
| 16 | skelpy | 1864 | 3.12 / 6.16 | 1.36 / 3.42 | 1.22 / 3.34 | 1.32 / 3.39 | 2.08 / 4.08 | 1.37 / 3.40 | 0.70 | 128 | 0.47 | 3 |
| 16 | node | 1746 | 3.34 / 7.74 | 1.15 / 3.21 | 1.50 / 3.90 | 1.46 / 3.80 | 2.72 / 5.79 | 1.62 / 3.85 | 1.17 | 338 | 0.21 | 3 |
| 16 | phoenix | 1280 | 3.99 / 7.88 | 2.27 / 5.15 | 2.02 / 4.62 | 1.99 / 4.73 | 4.27 / 7.85 | 2.12 / 4.74 | 2.45 | 323 | 0.31 | 3 |
| 16 | axum | 3071 | 0.82 / 2.54 | 0.62 / 1.78 | 1.09 / 8.19 | 1.01 / 7.80 | 1.64 / 8.78 | 1.07 / 7.59 | 0.63 | 25.5 | 0.19 | 3 |
| 64 | skelpy | 2385 | 9.88 / 19.3 | 4.20 / 10.9 | 3.56 / 10.6 | 4.10 / 11.1 | 5.65 / 12.7 | 4.03 / 11.0 | 0.64 | 156 | 0.45 | 3 |
| 64 | node | 1786 | 25.1 / 41.9 | 1.30 / 5.74 | 1.71 / 6.53 | 1.66 / 6.26 | 3.15 / 11.2 | 1.84 / 5.69 | 1.22 | 340 | 0.22 | 3 |
| 64 | phoenix | 1327 | 17.1 / 29.4 | 9.03 / 17.3 | 7.55 / 14.5 | 7.15 / 13.8 | 16.0 / 27.1 | 7.37 / 14.0 | 2.53 | 340 | 0.35 | 3 |
| 64 | axum | 3308 | 3.01 / 11.9 | 2.01 / 6.42 | 4.79 / 14.3 | 4.04 / 13.8 | 6.34 / 16.5 | 4.20 / 14.6 | 0.65 | 47.6 | 0.20 | 3 |

## What the numbers say

The visits a second of Skelpy as a part of those of each of the others, from the tables above:

| Program, at once | Of Node's | Of Phoenix's | Of axum's |
| --- | ---: | ---: | ---: |
| `booking`, 1 | 1.08 | 1.99 | 0.62 |
| `booking`, 16 | 1.39 | 1.62 | 0.51 |
| `booking`, 64 | 1.90 | 2.31 | 0.56 |
| `teams`, 1 | 1.15 | 2.42 | 0.77 |
| `teams`, 16 | 1.07 | 1.46 | 0.61 |
| `teams`, 64 | 1.34 | 1.80 | 0.72 |
| `courses`, 1 | 0.83 | 1.74 | 0.57 |
| `courses`, 16 | 0.90 | 1.26 | 0.44 |
| `courses`, 64 | 1.12 | 1.67 | 0.44 |

- **Beside the two stacks on PostgreSQL, Skelpy answers about as many visits or more, on less processor.** More than Phoenix in every run, 1.3 to 2.4 times as many. More than Node in `booking` with 16 and with 64 visitors, 1.4 and 1.9 times as many, and in `teams` with 64, 1.3 times; as many, within what two runs differ by, with one visitor and in `teams` with 16. In `courses` fewer than Node with one visitor, 0.83 of its visits, and as many within what runs differ by with more. A visit costs Skelpy 0.64 to 1.78 ms of processor, Node with its PostgreSQL 1.17 to 2.45 ms, and Phoenix with its PostgreSQL 2.45 to 6.07 ms.
- **Beside a server written by hand in Rust with SQLite in its process, Skelpy is behind in every run.** The `axum` ports answer 1.3 to 2.3 times the visits of Skelpy, on 0.6 to 1.0 of its processor, and are sooner at most steps.
- **Memory.** A server of Skelpy held 106 to 351 MB, more the more a run did: its state is in memory, with the keys of the people who came and where their values are. The stacks on PostgreSQL held 278 to 366 MB whatever the run did, and the `axum` ports 9 to 48 MB.
- **A step.** With 16 visitors a booking is on the guest's page in 2.2 ms on Skelpy, 4.1 ms on Node, 4.6 ms on Phoenix, and 1.3 ms on `axum`, for half of them; 99 in 100 are there in 7.8 to 10.4 ms on all four.
- **A forget takes Skelpy longer**: about 2.5 ms alone and 6 to 17 ms under load, where a port takes under a millisecond alone. It is not the same work. Skelpy deletes the person's keys, written over where they were on the disk, so no file holds their values after; a port clears columns.
- **Lines.** A program of Skelpy is 0.29 to 0.46 of the lines of its port to Node, and less of the others', and it is the only one of the four that comes with its pages, its tests, and its history.

Why Skelpy is behind the `axum` ports was looked at on `booking` with 16 visitors. The state of a server of Skelpy has one thread, and that thread was on the processor for 70% of the time and waited for its disk for about a quarter of it, so it is what bounds the server, on a machine that had cores to spare; the four threads that read and write the windows took less than half a core among them. A visit costs that one thread 0.35 ms of processor. An `axum` port reads its pages on several threads and gives its one writer the writes alone. What that thread does for a visit, a window opened for a new person, a call, the messages it sends, a window closed, is what is looked at next ([limits](limits.md#a-server-under-load)).

## What the comparison changed in Skelpy

The load was a kind of use no bench of Skelpy had: many people at once, each for a short while, through the whole server. It found what the benches of single calls did not, and each was fixed before the numbers above were taken ([changelog](../CHANGELOG.md)):

- **A forget wrote the log again.** It read the last segment whole and wrote it without the person's values, wrote a checkpoint, and waited for another: 60 to 70 ms with the server stopped. A value whose key is gone is read as forgotten wherever it is, so a forget now deletes the keys and writes nothing again: 8 ms ([design](design/disk.md#a-forget-that-writes-nothing-again)).
- **A message waited for the disk alone.** A call that sends a message which sends another waited three times for the disk. A message that stays in the log is now delivered when its turn ends and written with it: a server of `booking` went from about 2,000 visits a second to about 2,700 ([design](design/disk.md#a-message-that-stays-in-the-log-waits-for-no-disk-of-its-own)).
- **A message marked done read every person's marks**, 5.5 ms with 8,000 rows that hold a person's value, and now 0.010 ms.
- **A walk in an effect read every row.** `enrolments.count(|e| e.course == course and e.student == student)` went over all the enrolments at each call. An effect and a pure now find the rows a field says through an index, as the windows already did: 0.015 ms among 100,000 rows where it took 3.9 ms ([design](design/library.md#one-walk)).
- **The time of a server ran ahead of its clock** when it committed more than a thousand events a second, so what was due after a time waited: seats given back were shown 18 seconds late. The events of one millisecond now share it.
- **Each write to a file of SQLite waited for the disk alone.** The writes that the calls of a turn send to a file are now one transaction ([design](design/databases.md#how-sqlite-was-built)).
- **A built server worked its page out for every window that opened**: read its stylesheets, wrote the page, and hashed it. It does so once.
- **`projects/teams` made two members of one person** added by two members at once, as [the checks](#the-same-behaviour) say.

## The stores side by side

The first part of step E5 of the [foundation roadmap](foundation-roadmap.md), measured on 31 December 2026 on [the same machine](#the-machine). The tables above are of whole servers. These are of one piece, the log of Skelpy, which is to be taken alone as Skelpy Store ([a piece at a time](design/pieces.md)), beside three stores that applications keep their data in today. The tool is `skelpy-stores`, in [`compare/store/`](../compare/store).

### The stores

| Store | How it is asked | Measured with |
| --- | --- | --- |
| Skelpy | In the process of the tool, through a world on the disk as a server holds one: a program of two records, [`store.sky`](../compare/store/store.sky), whose effects write, and the commits of a turn written together with one wait for the disk. | This repository, at the commit of the results |
| SQLite | In the process of the tool, with its log beside it and every commit waited for, `journal_mode = wal` and `synchronous = full`, and statements prepared once. | rusqlite 0.44.0 with the SQLite 3.55.0 it carries |
| PostgreSQL | Over its socket, on the same machine, as Ubuntu 24.04 installs it, `synchronous_commit` and `fsync` on, with statements prepared once. | PostgreSQL 16.16, `postgres` 0.19.15 |
| KurrentDB, which was EventStoreDB | Over gRPC, on the same machine, one node without TLS, with its own client for Rust. | KurrentDB 26.2.3, `kurrentdb` 1.2.0 |

All four are held to one promise: what a store answered is on the disk.

- **Two are in the process and two behind a socket.** It is how each is used, and it is much of what parts them: what is asked of PostgreSQL or of KurrentDB crosses a socket and comes back, whatever the store then does.
- **What is written is the same for all**: the reading of a weather station, with its station, its kind, its value, and a remark of sixteen words, about 190 bytes as JSON; and, for the erasure, the notes of ten people.
- **Skelpy does more at each commit**, which the others are not asked for. It runs an effect of a program and checks who may call it; it keeps who called and with what beside what the call wrote, so its log says why a value is what it is; it seals what is a person's with a key of that person; and it holds the state that the events make, ready to be read. A row of SQLite or of PostgreSQL is the row alone, and an event of KurrentDB the event alone.
- **The client of KurrentDB for Rust is measured with one line added.** As crates.io publishes it, 1.2.0 does not turn Nagle's algorithm off on its connection, so an append that is alone waits 40 ms for the acknowledgement of the one before: 21 appends a second, of a node that answers 1,300. `compare/run.sh` takes the client as it is published, checks its sum, and adds the line that sets `TCP_NODELAY`, as the gRPC libraries of other languages do. Without it KurrentDB would be measured by a defect of one client.
- **A node of KurrentDB asks a service of its maker for its licence when it starts**, and sends it a fingerprint of the machine. Its telemetry is turned off for the runs.

### What each is asked

- **Commits made durable in a second**, counted for five seconds after two of warming: by one writer that waits for each, and by sixteen at once. At once is what each store does with writers that wait together. Skelpy writes the commits of a turn of sixteen calls with one wait for the disk, as its server does. SQLite, which has one writer, makes the sixteen inserts one transaction, as the `axum` ports above do. PostgreSQL is given sixteen connections that each commit a row, and groups their commits itself. KurrentDB is given sixteen appends at a time, each to the stream of its station.
- **One event read by its number**, in a log of a million that is made first: 20,000 numbers taken at random, the same for all, read one at a time, each twice, and the second read counted. The cache of pages of this machine is small and differs from run to run, so a first read measures the machine, and the second the store, with what it reads in memory. In Skelpy it is the read a server makes to answer again a call it has answered, when the event is no longer in its memory; in SQLite and PostgreSQL a `select` by the primary key; in KurrentDB one event of a stream, read at its position.
- **A person erased.** Ten people write 1,000, 10,000, or 100,000 notes each, and one of them is erased: `forget caller` in Skelpy; a `delete` of their rows in SQLite, with `secure_delete` on, and in PostgreSQL; their stream deleted for good, with a tombstone, in KurrentDB. Then each is asked for what takes the bytes away, where it has such a thing: SQLite for a checkpoint that truncates its log, PostgreSQL for a `vacuum` of the table and a `checkpoint`, KurrentDB for a scavenge. Before, after the erasure, and after that, every file of the store is read whole for a text that each note of that person holds and nothing else on the disk does, a new one at each run: the tables say how many files hold it. A log of Skelpy is also opened again, and gives back every note of the others and none of the person's.

Each is run three times, each time from nothing, and a number below is the middle of its three.

### What was found

Commits made durable in a second:

| Writers | Skelpy | SQLite | PostgreSQL | KurrentDB |
| --- | ---: | ---: | ---: | ---: |
| One, which waits for each | 10,400 | 13,046 | 6,991 | 1,329 |
| Sixteen at once | 42,491 | 143,004 | 29,573 | 10,262 |

One event read by its number, in a log of a million:

| | Skelpy | SQLite | PostgreSQL | KurrentDB |
| --- | ---: | ---: | ---: | ---: |
| Half of the reads, in microseconds | 4.98 | 2.28 | 47.9 | 475 |
| 99 in 100, in microseconds | 21.1 | 7.25 | 98.2 | 1,009 |
| Megabytes on the disk | 970 | 125 | 187 | 594 |

Of Skelpy's megabytes 575 are its events, 64 what finds them, and the rest two checkpoints of the state. Those of SQLite are its file, those of PostgreSQL the table and its index without its log, and those of KurrentDB its folder, whose files it makes 256 MB at a time.

A person erased, in milliseconds, by how many notes they wrote, and after the `+` what then takes the bytes away:

| Notes | Skelpy | SQLite | PostgreSQL | KurrentDB |
| --- | ---: | ---: | ---: | ---: |
| 1,000 | 12.7 | 2.72 + 3.61 | 3.77 + 8.61 | 15.4 + 4,967 |
| 10,000 | 93.4 | 32.3 + 4.58 | 24.7 + 36.8 | 3.35 + 1,949 |
| 100,000 | 730 | 293 + 38.2 | 291 + 385 | 2.63 + 16,139 |

The files of the store that hold a note of the person: before, after the erasure, and after what takes the bytes away:

| Notes | Skelpy | SQLite | PostgreSQL | KurrentDB |
| --- | --- | --- | --- | --- |
| 1,000 | 0, 0, 0 | 1, 1, 0 | 2, 2, 2 | 1, 1, 0 |
| 10,000 | 0, 0, 0 | 2, 1, 0 | 3, 4, 4 | 1, 1, 0 |
| 100,000 | 0, 0, 0 | 2, 1, 0 | 17, 20, 19 | 1, 1, 0 |

### What these numbers say

- **Skelpy writes and reads sooner than the two stores behind a socket.** It makes 1.5 times the commits of PostgreSQL with one writer and 1.4 times with sixteen, and 7.8 and 4.1 times those of KurrentDB. It reads an event in a tenth of the time PostgreSQL takes, and in a hundredth of KurrentDB's.
- **SQLite in the process is ahead of Skelpy in all that was timed.** Skelpy makes 0.80 of its commits with one writer and 0.30 with sixteen, and reads an event in 2.2 times its time. With sixteen that wait, both share one wait for the disk, about 0.08 ms here, and what is left is the work for each commit: about 2 µs for an insert of SQLite, and about 18 µs for a call of Skelpy, which runs an effect, checks it, and keeps the call with what it wrote.
- **Skelpy takes the most room.** A million readings are 970 MB, where SQLite holds them in 125, PostgreSQL in 187, and KurrentDB in 594. An event of Skelpy is about 575 bytes where its JSON is 190: it holds the call, with the name of each argument, and what the call wrote, the row with the name of each field; and a server keeps two checkpoints of its state beside the events.
- **Only Skelpy has nothing of a person in its files, before the erasure and after it, and nothing left to do.** What is a person's is sealed with their key when it is written, and erasing them deletes the key. It answers later than a `delete` does, since it also takes each value of the person out of the state it holds in memory, 7 to 9 µs for each: 12.7 ms for 1,000 notes and 730 ms for 100,000.
- **The other three answer sooner and are not done.** SQLite holds the notes in its log until a checkpoint, a few milliseconds more. KurrentDB answers in 3 to 15 ms and holds every note until a scavenge, which took 2 to 16 seconds on a database that held nothing else. PostgreSQL, after its `vacuum` and its `checkpoint`, still held notes of the person in 2 to 19 files: in segments of its write-ahead log, which it keeps and uses again, and in the pages of the table, in the room a `vacuum` frees and does not clear. Looked at by hand with 1,000 notes, one segment of the log held 1,991 copies of the text and the file of the table 103. What takes them out of PostgreSQL is writing the table again and waiting for its log to be written over; it was not asked for either.
- **Any of the three can be made to do what Skelpy does**, by an application that seals each person's values with a key of their own, in every place a value goes, and deletes the key. None does it unless it is written, and it was not written here.

### What it changed in Skelpy

Each was found by the tool and fixed before the numbers above were taken ([changelog](../CHANGELOG.md)):

- **An event read by its number read the index of its segment whole**, 16 bytes for each event of the segment, at every read: 420 µs in a log of a million, and 5 µs now, by the one entry of the index that says where the event is.
- **A forget looked for each row of the person among those it had already found**, so its time grew with the square of what the person wrote: 3.2 seconds for 100,000 notes, and 0.73 now. A person in many rows of a list is taken out of them in one pass over the list, and out of the places of their values in one pass too.

What it found and did not change, the bytes of an event, the work of a commit, and a forget that costs each value of the person, is what the stage is looked at again for before it ends ([limits](limits.md#the-store-beside-others)).

Since the tables above were taken, the recheck took a quarter of the work of a commit from its thread ([what a write costs its thread](design/disk.md#what-a-write-costs-its-thread)) and brought an event read by its number from 4 µs to 2 ([what a read of one event costs](design/disk.md#what-a-read-of-one-event-costs)); the tool now opens the log it reads from as the server whose log it is does. The tables are those of 31 December until the stores are run side by side again, which is before the stage ends.

## The screens side by side

The second part of step E5 of the [foundation roadmap](foundation-roadmap.md), measured on 31 December 2026 on [the same machine](#the-machine), again, whole, on 1 January 2027, with a fifth side, the screens that step E6 compiles to JavaScript, taken alone, and three times, whole, on 2 January 2027: when a server `skelpy build` made had come to serve the compiled page of a program whose screens are all compiled, as the three of this comparison are ([with a Skelpy server](design/compiled.md#with-a-skelpy-server)), again once that page was lighter, its module written with short names, the page kept by the browser, and each message saying only what there is, and a third time once [a list left the rows that stand unread](design/compiled.md#what-a-compiled-screen-is). The numbers below are the last: both columns of Skelpy are the compiled screens, one with a Skelpy server and one alone. This is of one piece again, the screens of Skelpy, which are to be taken alone as Skelpy Front ([a piece at a time](design/pieces.md)), beside three ways a page is written today. The tools are in [`compare/pages/`](../compare/pages).

### The sides

| Side | How a screen is written | What a browser is sent for it | Measured with |
| --- | --- | --- | --- |
| Skelpy | The views of `projects/` as they are: HTML with holes, a file for each screen, and nothing for the socket. | What `skelpy build` compiles them to, as its server sends it: the page, which opens its socket as it is read; one module, what the screens are drawn with and the connection; and a module for each screen, asked for when a person comes to it. No WebAssembly. | This repository, at the commit of the results |
| Front | The same views, compiled to JavaScript by `skelpy build` ([screens compiled to JavaScript](design/compiled.md), step E6), in a page written by hand that gives them what a port says: Skelpy Front taken alone, with no Skelpy server. | One script: the compiled screens, what they are drawn with, and the page's socket. | This repository, at the commit of the results |
| React | Components that are functions, with hooks, in JSX; what the server sends held in a store the components read. | One script, React and the screens in it. | React 19.3.1 with the React Compiler 1.0.0 |
| Vue | Components of a file each, with `<script setup>`; what the server sends held in a reactive object. | One script, Vue and the screens in it. | Vue 3.5.48 |
| Svelte | Components with runes; what the server sends held in `$state`. | One script, Svelte and the screens in it. | Svelte 5.64.0 |

Each of the three, and the page of Front, is built for production by Vite 8.4.6, locks its versions (`package-lock.json`), and is measured, as Skelpy is, in the Chromium 159 of Playwright 1.63.0.

- **A framework's page is served by the port for Node.js** of the comparison above, which sends the files of the build beside its socket, each compressed once with Brotli and kept by the browser for a year, as a Skelpy server sends its own. So behind a framework's page is Node.js with PostgreSQL, and behind Skelpy's page is Skelpy: a time that starts at a click in one window and ends in another has the server in it, and the tables above say what those servers do. The bytes, the visits, the memory, and the main thread are of the page alone. The page of Front is served by the same port as the three: no Skelpy server is behind it, which is what taking Skelpy Front alone is, and its times stand beside theirs with one server behind the four.
- **A page is written as the guide of its framework writes one.** Each row of a list has its key. The components of React are remembered by its compiler, which the build was read to see; the rows of the long list of Vue are remembered with `v-memo`; Svelte changes what a changed value is read by, and no more. A patch is taken as each framework reads a change: React is given a page made anew in which a row that did not change is the row it was, and Vue and Svelte the page they hold, changed where it changed.
- **It does for its person what the page of Skelpy does.** It has the same elements with the same classes, under the same stylesheet, and the same title. It puts the focus on the heading of a screen it comes to, gives each screen of `teams` its address and its step of the browser's history, says a refusal on the page and stops saying it when Skelpy does, and shows nothing in place of a value of a person who was forgotten. `compare/pages/check.ts` does the same things in the five pages of each program, 36 in all, with several people at once, and reads the screen of each after each thing: the five show the same.
- **It does not do what a window of Skelpy does for every program without being asked.** A call the socket lost fails, where a window of Skelpy sends it again and the server answers it once. Nothing says the server is lost, which a view of Skelpy reads as `offline`. So a framework's page is of less work than Skelpy's, as a port is of less than the program.

How long each is, in lines that are neither empty nor a comment:

| Program | Skelpy | Front | React | Vue | Svelte |
| --- | ---: | ---: | ---: | ---: | ---: |
| `booking` | 41 | 66 | 101 | 66 | 69 |
| `teams` | 51 | 80 | 156 | 124 | 133 |
| `courses` | 49 | 79 | 120 | 70 | 84 |
| For the three: the socket, the order of each list, the addresses | 0 | 203 | 176 | 157 | 156 |

The lines of Skelpy are the views. Those of a framework are its components and the page they are put in, and, for the three programs together, `live.js` and `programs.js`, 140 lines the three frameworks share, with what gives them to each framework. Those of Front are the same views and the page they are put in, which says what of the port's page each screen reads, and, for the three programs together, the same 140 lines and 63 more that make what a port says in JSON the values a screen reads and a call of a screen a call of the port: what a page of Front alone writes by hand today, and what [step H1](foundation-roadmap.md) writes from the program. The stylesheet is one for the five and is not counted.

### What a page is asked

- **A first visit**, by a browser that holds nothing: the bytes the network carried until the page asked for nothing more, by what they are, with the first frames of the socket, since a page is sent its values there; what they are once unpacked; and when the first screen was painted, as the browser says it (first contentful paint). Seven visits, each with a profile that holds nothing.
- **A visit again**, a second after the first, by the same browser: the same, with what the browser kept.
- **The two visits on a phone**: a network of 1.6 Mbit/s down and 750 kbit/s up that adds 150 ms to each request, and a processor four times slower, which is how Lighthouse tries a page for a phone. Three of each. The tools of Chromium do not slow the frames of a socket, which a phone would: the first frames of a Skelpy server are 0.16 to 0.26 KB more than a port's.
- **The memory of a tab** at its first screen: the memory of its process (its proportional set), after a collection, in a browser that holds that tab alone, beside the same of a tab that shows nothing. The middle of three.
- **A click that changes only the page**, of `booking`, whose `more` and `fewer` change how many guests its form says: the time of 2,000 clicks, after 200 that are not counted, each until the page had changed.
- **A change one window makes and the others show**: eight windows are open, one makes the change, and seven watch. For each of the changes of the table: the bytes of the frames a watching window is sent; the time from the click until the middle one of the seven had painted it, and until the last had; and, in as many changes again that nothing in the page times, the time the main thread of a watching window spent on it. That is the browser's own count (`Performance.getMetrics`, the time of the tasks of the thread on the processor), over 150 ms the change is in, less the same 150 ms with no change: script, style, layout, and paint, whatever the page is written with. Twenty changes of each kind are timed and twenty counted, after five that are neither; `courses` makes nine of each, the seats of its course.
- **A screen of a hundred rows**, of `teams`, whose list of projects is filled to a hundred: the time from the click that goes to it until it was painted, and the time of the main thread.

Each side of each program is measured three times, each time on servers that hold nothing, another side first each time, and a number below is the middle of the three.

### The numbers of the screens

#### booking

| | Skelpy | Front | React | Vue | Svelte |
| --- | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 14.8 | 7.36 | 62 | 23.4 | 18 |
| of them the page and its styles | 1.75 | 1.31 | 1.31 | 1.31 | 1.31 |
| of them script | 12.6 | 5.84 | 60.5 | 21.9 | 16.5 |
| of them WebAssembly | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 0.471 | 0.211 | 0.211 | 0.211 | 0.211 |
| A first visit: KB of what was asked for, once unpacked | 35.4 | 15.9 | 226 | 62.7 | 47.4 |
| A first visit: ms to the first paint of the screen | 48 | 48 | 52 | 48 | 48 |
| A first visit on a phone: ms to the first paint of the screen | 484 | 576 | 872 | 680 | 632 |
| A visit again: KB the network carried, the first frames of the socket with them | 0.615 | 0.639 | 0.642 | 0.64 | 0.636 |
| A visit again: ms to the first paint of the screen | 48 | 36 | 52 | 52 | 48 |
| A visit again on a phone: ms to the first paint of the screen | 424 | 440 | 452 | 472 | 428 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 13.7 | 12.7 | 13.5 | 13.5 | 13.1 |
| A click that changes only the page: µs until the page changed | 7 | 5 | 35 | 20 | 14 |
| a guest books: the seats of a slot, of two: bytes a window is sent | 203 | 119 | 119 | 119 | 119 |
| a guest books: the seats of a slot, of two: ms from the click until the middle one of the others painted it | 5.67 | 6.42 | 6.66 | 7.21 | 6.26 |
| a guest books: the seats of a slot, of two: ms from the click until the last of the others painted it | 7.3 | 7.75 | 8.43 | 8.9 | 7.89 |
| a guest books: the seats of a slot, of two: µs of the main thread of a window | 674 | 589 | 863 | 781 | 642 |
| a guest cancels: the seats of a slot, of two: bytes a window is sent | 203 | 120 | 120 | 120 | 120 |
| a guest cancels: the seats of a slot, of two: ms from the click until the middle one of the others painted it | 5.44 | 6 | 6.76 | 6.09 | 5.96 |
| a guest cancels: the seats of a slot, of two: ms from the click until the last of the others painted it | 7.17 | 7.62 | 8.68 | 7.91 | 7.3 |
| a guest cancels: the seats of a slot, of two: µs of the main thread of a window | 678 | 596 | 882 | 742 | 648 |

#### teams

| | Skelpy | Front | React | Vue | Svelte |
| --- | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 14.2 | 7.6 | 62.4 | 25 | 19 |
| of them the page and its styles | 1.64 | 1.26 | 1.25 | 1.26 | 1.25 |
| of them script | 12.3 | 6.28 | 61 | 23.7 | 17.6 |
| of them WebAssembly | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 0.271 | 0.066 | 0.066 | 0.066 | 0.066 |
| A first visit: KB of what was asked for, once unpacked | 34 | 17.4 | 227 | 67.5 | 51 |
| A first visit: ms to the first paint of the screen | 44 | 48 | 56 | 48 | 52 |
| A first visit on a phone: ms to the first paint of the screen | 496 | 592 | 864 | 672 | 640 |
| A visit again: KB the network carried, the first frames of the socket with them | 0.415 | 0.491 | 0.488 | 0.499 | 0.484 |
| A visit again: ms to the first paint of the screen | 48 | 48 | 52 | 48 | 48 |
| A visit again on a phone: ms to the first paint of the screen | 428 | 448 | 460 | 452 | 472 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 13.6 | 12.4 | 13.5 | 13.6 | 13.1 |
| A screen of a hundred rows: ms from the click until it was painted | 17.5 | 18.2 | 17.3 | 17.8 | 18.3 |
| A screen of a hundred rows: ms of its main thread | 6.59 | 5.95 | 10.2 | 7.73 | 7.72 |
| a member adds a project: a row more, of a hundred at most: bytes a window is sent | 253 | 120 | 120 | 120 | 120 |
| a member adds a project: a row more, of a hundred at most: ms from the click until the middle one of the others painted it | 8.14 | 8.09 | 10.3 | 9.25 | 9.65 |
| a member adds a project: a row more, of a hundred at most: ms from the click until the last of the others painted it | 11.2 | 10.5 | 13.5 | 12.2 | 12.3 |
| a member adds a project: a row more, of a hundred at most: µs of the main thread of a window | 1,804 | 1,552 | 1,991 | 2,002 | 2,118 |
| a member finishes a project: a row changed, of a hundred: bytes a window is sent | 202 | 119 | 119 | 119 | 119 |
| a member finishes a project: a row changed, of a hundred: ms from the click until the middle one of the others painted it | 9.34 | 9.1 | 10.6 | 10.5 | 9.37 |
| a member finishes a project: a row changed, of a hundred: ms from the click until the last of the others painted it | 13.2 | 11.9 | 14.6 | 13.6 | 12.8 |
| a member finishes a project: a row changed, of a hundred: µs of the main thread of a window | 2,100 | 1,937 | 2,340 | 2,289 | 2,083 |

#### courses

| | Skelpy | Front | React | Vue | Svelte |
| --- | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 14.8 | 7.51 | 62.1 | 23.6 | 18.2 |
| of them the page and its styles | 1.75 | 1.3 | 1.3 | 1.3 | 1.3 |
| of them script | 12.5 | 5.82 | 60.4 | 22 | 16.5 |
| of them WebAssembly | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 0.548 | 0.391 | 0.391 | 0.391 | 0.391 |
| A first visit: KB of what was asked for, once unpacked | 36.3 | 16.7 | 226 | 62.9 | 47.9 |
| A first visit: ms to the first paint of the screen | 48 | 48 | 64 | 48 | 48 |
| A first visit on a phone: ms to the first paint of the screen | 492 | 580 | 860 | 680 | 644 |
| A visit again: KB the network carried, the first frames of the socket with them | 0.692 | 0.807 | 0.811 | 0.811 | 0.811 |
| A visit again: ms to the first paint of the screen | 48 | 48 | 52 | 48 | 48 |
| A visit again on a phone: ms to the first paint of the screen | 436 | 452 | 468 | 456 | 456 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 14 | 12.6 | 14 | 13.5 | 13.4 |
| a student enrols: the seats left of a course, of two: bytes a window is sent | 200 | 115 | 115 | 115 | 115 |
| a student enrols: the seats left of a course, of two: ms from the click until the middle one of the others painted it | 6.85 | 8.3 | 8.22 | 9.08 | 7.44 |
| a student enrols: the seats left of a course, of two: ms from the click until the last of the others painted it | 8.7 | 10.1 | 10.2 | 10.7 | 9.18 |
| a student enrols: the seats left of a course, of two: µs of the main thread of a window | 677 | 654 | 794 | 857 | 683 |
| a student withdraws: the seats left of a course, of two: bytes a window is sent | 200 | 116 | 116 | 116 | 116 |
| a student withdraws: the seats left of a course, of two: ms from the click until the middle one of the others painted it | 5.9 | 8.12 | 9.41 | 9.07 | 7.63 |
| a student withdraws: the seats left of a course, of two: ms from the click until the last of the others painted it | 7.15 | 10.3 | 10.5 | 10.4 | 9.41 |
| a student withdraws: the seats left of a course, of two: µs of the main thread of a window | 673 | 595 | 856 | 871 | 664 |

### What the numbers of the screens say

- **Both columns of Skelpy are the compiled screens.** `Skelpy` is a page as a server `skelpy build` made sends it: the views compiled to JavaScript, with the connection of Skelpy. `Front` is the same compiled views alone, on the server of the three, in a page written by hand: what comes to who takes Skelpy Front alone. Until 1 January the first column was the window that interprets its screen, a module of WebAssembly of 383 KB: a first visit was 403 to 410 KB, painted on a phone after 2.5 seconds, and a tab held 20 to 22 MB.
- **A screen of Skelpy is the lightest to download, alone and with its server.** Alone a first visit is 7.4 to 7.6 KB, 5.8 to 6.3 of them its script. With a Skelpy server it is 14.2 to 14.8 KB, 12.3 to 12.6 of them script, since the connection of Skelpy comes with it, which sends a lost call again, says the server is lost, and keeps what a window set; it was 16 to 16.5 KB before its module was written with short names and carried only what its screens reach. Svelte is sent 18 to 19, Vue 23 to 25, and React 62. Unpacked the two are 16 to 17 KB and 34 to 36, where the three are 47 to 51, 63 to 68, and 226 to 227.
- **It is painted first on a phone, alone and with its server.** With a Skelpy server a screen is painted after 0.48 to 0.50 seconds: its page opens its socket as it is read, while its module is on its way, where the other four open theirs once their script runs. Alone it is painted after 0.58 to 0.59, where Svelte is painted after 0.63 to 0.64, Vue after 0.67 to 0.68, and React after 0.86 to 0.87. On the machine itself the five are painted in the same frames, 44 to 64 ms after the page is asked for.
- **A visit again is the port's for the four, and lighter with a Skelpy server.** The four are sent the page and the data the port sends, 0.48 to 0.81 KB, since the script is kept. A Skelpy server sends 0.42 to 0.69 KB, less than each of the four in each of the three programs, by 0.02 to 0.12 KB: the browser keeps its page, and is answered that it did not change in 0.14 KB where a port sends its page again, and its first frames are 0.16 to 0.26 KB more than a port's. It sent 1.2 to 1.4 KB before the browser kept the page. On the machine the five are painted 36 to 52 ms after, and on a phone a Skelpy server's page after 0.42 to 0.44 seconds, the first of the five in each program, where the four take 0.43 to 0.47.
- **A click that changes only the page takes 5 µs alone and 7 with a Skelpy server**, where Svelte takes 14, Vue 20, and React 35.
- **Alone a tab holds the least, and with a Skelpy server the most, as React's.** Alone it holds 12.4 to 12.7 MB more than a tab that shows nothing, where Svelte holds 13.1 to 13.4, Vue 13.5 to 13.6, and React 13.5 to 14. With a Skelpy server it holds 13.6 to 14: 0.9 MB of what it holds over the same screens alone is the browser's own code that a page with a session and a socket has it run, and no part of the page holds the rest alone ([where it goes](design/compiled.md#with-a-skelpy-server)).
- **A compiled screen works the least for a change alone, and less than the three for a row more in a long list with a Skelpy server.** One row of a small screen costs its main thread 0.59 to 0.65 ms alone, the least of the five at each of the four changes, and 0.67 to 0.68 with a Skelpy server, where Svelte spends 0.64 to 0.68, Vue 0.74 to 0.87, and React 0.79 to 0.88. In a list of a hundred rows a row more costs 1.55 ms alone and 1.80 with a Skelpy server, where React spends 1.99, Vue 2.00, and Svelte 2.12, and a row changed 1.94 alone and 2.10 with a Skelpy server, where Svelte spends 2.08, Vue 2.29, and React 2.34. Each part of a compiled screen knows what it reads, and a change draws the parts that read it and looks at no other; [a list reads none of the rows that stand](design/compiled.md#what-a-compiled-screen-is), and the session of a page none of those a server did not send. The machine moves these from one whole run to the next by more than the sides differ, React's row changed by 0.57 ms between the two runs of this day, so a side is read beside the others of its run.
- **A screen of a hundred rows costs its main thread 6.0 ms alone and 6.6 with a Skelpy server**, where Svelte and Vue spend 7.7 and React 10.2. When it was painted, 17 to 18 ms after the click, is which frame of the browser it fell in, 16.7 ms apart, and changes from one run to the next.
- **What a person waits for is shortest with a Skelpy server on a small screen.** From a click in one window until the last of seven others had painted it, `booking` and `courses` take 7.2 to 8.7 ms with a Skelpy server, whose server is Skelpy, and 7.6 to 10.3 with the compiled screens alone and 7.3 to 10.7 with the three, the server of the comparison behind the four: less than each of the four at each of their four changes. On the hundred rows of `teams` it is 11.2 to 13.2 ms with a Skelpy server, 10.5 to 11.9 alone, and 12.2 to 14.6 with the three.
- **Alone, a page is 11 lines longer to write than Vue's, and shorter than the other two.** The three pages are 428 lines with what feeds them, where Vue's are 417, Svelte's 442, and React's 553. Of them 225 are the views and the pages they are put in, and 203 the socket, the order of the lists, and the addresses, 63 of which only make what a port says the values a screen reads: what step H1 writes from the program. With a Skelpy server the same screens are 141 lines, and nothing is written for the socket.
- **A frame of a Skelpy server is most of twice the bytes.** A watching window is sent 200 to 253 bytes for a change, where the JSON of a port is 115 to 120, and the first frames of a visit are 0.16 to 0.26 KB more than a port's for the same reason: a value says the name of each field. They were 244 to 297 bytes and 0.24 to 0.35 KB more before [a message said only what there is](design/compiled.md#with-a-skelpy-server).

Taken alone, the compiled screens of Skelpy Front are ahead of the three in what a browser downloads, in the first paint on a phone, in a click, in the memory of a tab, in the work of a window for a change, of a small screen and in a list of a hundred rows, and in the work to draw a screen of a hundred rows; level with the three in a visit again, which is the port's, and in what a person waits for; and 11 lines longer to write than the shortest of them, until step H1 writes what feeds a screen. With a Skelpy server a page is the shortest to write, does what no page of a framework does ([what a framework's page does not do](#the-sides)), is lighter to download than the three at a first visit and at one again, is the first painted on a phone of the five, is quicker at a click than the three, is shown soonest to the others on a small screen, and works less than the three for a row more in a list of a hundred. It is behind in three things, each with what was found of it in [the limits](limits.md#the-screens-beside-others): the memory of a tab, the bytes of a change, and the work of a window for a change of a small screen, up to 0.03 ms more than Svelte's.

### What the screens changed in Skelpy

Each was found by the tools and changed before the numbers above were taken ([changelog](../CHANGELOG.md)):

- **The script of a page was asked for again at every visit.** It was at `/runtime.js`, which no browser could keep, since the next version would be at the same address: a person who came again was sent 13.6 KB. It is at an address that holds the hash of its bytes, as the window is, and kept for a year: what comes again by HTTP is the page, 1.2 KB.
- **The window was asked for when the script of the page ran.** The page now says it wants it as it is read, with a `preload`, so the module and the script come together.
- **The window was made for speed, and is made for size.** It was 488 KB on the network and is 381 KB, which a first visit on the phone's network sees as half a second, 3.1 seconds to the first paint where it is 2.45 now. The work of a window for a change is a third to a half more for it, well under a millisecond on these screens, which is counted in the tables above.

What it found and did not change then was changed after, or is being. A window walked its whole screen at each change, and [a paint now draws only what changed](design/views.md#what-a-paint-draws), which the column of Skelpy above counts. The size of the window, the screen sent again at every visit, the time of a click, and the memory of a tab come from a page that interprets its screen, and step E6 compiles the screen instead, which the column of Front counts. A change in a list of a hundred rows had every row asked its key, by the list and by the session of a page, and [neither reads the rows that stand](design/compiled.md#what-a-compiled-screen-is) since. The bytes of a frame are left ([limits](limits.md#the-screens-beside-others)).

## How to run it again

```sh
compare/run.sh all
```

builds the four stacks of the three programs, checks each, loads each, and writes the tables; `compare/run.sh stores` measures the stores and writes theirs, into `compare/store/results.jsonl`, with KurrentDB among them when `KURRENTDB` says where its `kurrentd` is, and the files of PostgreSQL counted when who runs it may read the folder of its data; and `compare/run.sh pages` builds the pages of the three frameworks and the page of [the compiled screens alone](design/compiled.md#the-screens), checks that every side shows what Skelpy's window shows, which `compare/run.sh same` does and no more, measures each in the Chromium of the Playwright that `scripts/` installs, and writes the tables of the screens, into `compare/pages/results.jsonl`. It needs `cargo`, `node` with `npm`, `mix`, `python3`, `curl`, and `psql` with a PostgreSQL it may make databases in, told as `psql` is told (`PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`). `compare/run.sh` alone says the rest: one program or one stack, how many visitors, how long. What a load measured is a line of JSON in `compare/results/<program>.jsonl`, with every step, the counts, and whether the run kept its promises; the lines of the tables above are in the repository.
