# Known limits

**What this file is.** The limits of Skelpy as it is today, each one checked against the code or measured. They are temporary: each is a thing the project would like to do and does not yet. When one is lifted, its line is deleted here and the [changelog](../CHANGELOG.md) says so.

**What it is not.** It is not the list of rules the language keeps on purpose. Those are in [design limits](design-limits.md), and they are not lifted. It is not the list of mistakes either: a bug, a hole, or a doc that disagrees with the code is in [open problems](issues.md).

| File | What it holds | Is it ever lifted? |
| --- | --- | --- |
| [`design-limits.md`](design-limits.md) | Rules that make Skelpy what it is | No. A change needs a change to the language, and a reason written there |
| `limits.md` (this file) | What is not built yet or not fast enough yet | Yes, and the line is deleted |
| [`issues.md`](issues.md) | Known mistakes | Yes, and the entry is deleted |

## One machine, one log

- All commits of a program go through one log, one after the other, unless it runs on many nodes ([Many nodes](reference.md#many-nodes)). There a node keeps the copy of the others in memory; a copy a node holds may keep a person's value that the node it came from already forgot, until that node's next copy, which comes after its forget. A list of nodes changed under a log is a move, which a node does not make, and a node that stops is not taken over by another (roadmap 5.3). `skelpy copy` makes a file, not a replica.
- Commits that are ready at the same time share one `fsync`. The bench of the world measures a commit that waits for its own sync, with the log of the Rust build on disk: about 0.09 ms, on a disk that syncs as a fast one does (`cargo bench -p skelpy-runtime --bench world`, `disk`). The figures depend on the disk. CI holds only that the log gives back every commit, and that a call that only reads writes nothing.
- A message from one node to another is held to what its effect takes on the node that receives it, and nothing checks beforehand that the programs of two nodes agree on it while they are updated one by one: arguments that no longer fit send it to its `else`. An effect whose parameters change is given another name for as long as two versions run. A device signed out by `skelpy operator unlink` on the log of a node that is stopped is signed out at that node alone.
- An address holds at most 512 connections, and nothing bounds those of every address together but what the system lets the process open.

## Cost of a commit

Measured by the bench of the world, `cargo bench -p skelpy-runtime --bench world`, which CI runs, on the programs of the first build's benches, each at a small and a large state, without a log on disk, so their figures hold no write and no `fsync`; its part `disk` is the one that does. `personal` measures a commit, a drop, and a `forget`; `fanout` a row update that reaches 300 windows; `mine` a commit that reaches 300 windows that each show another person's rows. Each fails when the large state costs more than its bound times the small one.

- A row update reaches 300 windows in about 0.3 ms, with 500 rows or with 8000, each window sent 236 bytes. The patch is built once for the windows that see the same thing, and a window that is shown nothing of what changed is sent nothing.

- A call that reads every row of a collection costs each row it reads: a report of a sum, a count, and a list of each row of 100,000 takes about 20 ms, and one of 10,000 about 1.3 ms (`compute`).

- A flow whose `where` holds `field == something` that depends on the caller, a parameter, or shared state, such as `flow mine(bookings) ... where id == caller`, finds its rows by that field and does not test the others. The index is built once for a list and serves every session. 300 people each watching their own row cost 0.75 ms a commit, with 500 rows or with 8000 (`mine`). Other conditions in the `where`, the `sort`, and the `limit` are applied to the rows found. A flow whose `where` has no such equality, or a collection of fewer than 64 rows, reads every row. The index goes from one list to the list that a write makes, with the places of the rows, so a row written, added, or dropped changes it and a commit does not build it again. A write that puts a row in the middle, or changes many rows, builds it again at the next read, which is one pass over the list.
- A scalar commit does not depend on the length of the log: about 0.0015 ms at 200 events and at 6400 (`commit`).
- A commit with a `personal` field costs about 0.007 ms with 8000 rows (`personal`): the sealing, the row patch, and the marks look only at the rows written.
- A write by index, `orders[id] <- row` or `orders[id].total <- ...`, a read `orders[id]`, and a `drop orders[id]` find their row by a place kept beside the list, so they do not read the other rows. A drop and a new write of a row cost about 0.013 ms at 8000 rows (`personal`). A list is persistent, so a write makes a new version that shares the rows it did not change, and nothing is copied whole.
- A `forget` clears a person where the index of marks says they are: the events that name them, the rows that hold them, and the messages that carry them. It reads neither the other events nor the other rows. With 8000 rows it takes about 0.005 ms (`personal`). On disk it writes again only the events that hold the person.
- An effect that `locks` a collection holds it alone while it runs, so a fold over it reads every row and no other write to that collection runs meanwhile. That is what the lock is for. Use it for a total or a `declassify`, not for a write to one row.

## Reading the log

- A log is read in one pass, with each collection followed by id. `skelpy dev --at` reads the state at an instant the same way.
- A server opens its log from the last checkpoint and the events after it. A checkpoint is the state and what the server derives from the history, written when at least 1000 events and as many bytes as the last checkpoint have been added, so opening reads at most about twice the state. The bench's `open`, which CI runs, adds a row with a `personal` field at each event, so its state grows as its history: 8000 events open in about 21 ms and 32000 in about 130 ms, about 3 to 4 µs an event: the frames the checkpoint stands for are only summed and skimmed for the number of their event, and the sums are worked out with the processor's instructions for CRC-32. A program whose events change rows more than they add them opens in the time of its state. A server that runs holds in memory its state and the events since the last checkpoint that is at least 10,000 events old, and not every event since it started: a window that comes back within them is sent what it missed, and one that comes back later its screen whole; a call made again whose event is older is answered from the store. The history before the checkpoint is read when something asks for all of it: `--at` and `skelpy copy`. A `forget` reads and writes back only the segments that hold the person's events and are not archived, each frame it does not change kept as its bytes are, and the root, and deletes their key, and the checkpoints go with it, since they hold what it cleared, after one of the state after the forget is written.
- The archive of a log, `<file.sky>.log/archive`, stays on the disk the log is on, beside it. Skelpy does not move it to other storage, and a program that says no `log keep` keeps it whole, so it grows as the history does. A program that says `log keep` keeps in it checkpoints of its state too: at most one a day, or one each sixty-fourth of the time it keeps its log when that is longer, so about as many as the days kept, up to about 64, each the size of the state; one that is also among the last two of `checkpoints/` is the same file under a second name and costs nothing more. Opening a log reads none of its archive and of its chain only the end: it costs the same however long the archive is. The first time a server asks of a segment of the archive, finding an event or removing old ones, it reads the chain whole, 144 bytes a segment, and checks its links, once; a retention at each checkpoint reads only the segments archived since and those whose kept events depended on a key deleted or a day that ended.

## Personal data

- The file of keys, `<file.sky>.log/keys`, is a file on the disk the log is on. A backup of it taken before a forget still holds that person's key until it is put back beside a log that forgot them, which deletes it again; and so does a disk that keeps what was overwritten. A key held by a separate service, which forgets at once wherever it is, is to come.
- A value written to a database the program connects to is that database's, and `forget` does not reach it there: the program clears it with its own statement.
- A copy on another log is deleted only after that log confirms. A node that never answers leaves `forgotten` false.
- A value made from two people's values, as `a.name + b.name`, is no one's the compiler can name, and is refused where it would be filed: a field is one person's.
- What the log keeps of a call that wrote of several people is all of theirs, so a `forget` of one clears the arguments and the result of the call for all: `skelpy why` then shows them `forgotten`. The rows of the others stay.
- A pure that calls itself is not followed to whose the value is that it reads from a row by itself: `note` read in it is refused where it would be filed, and given to it as an argument is not.
- A call that stops on a mistake made from another person's value, a division by their number of 0, or a loop with more turns than its steps for a number of theirs, tells its caller that it stopped. Every other thing a condition on such a value could tell is refused when the program compiles.
- A log of 0.6.0 or before with something of a person's in it is written again whole the first time this version opens it to write, and needs room on the disk for a second one meanwhile. The copies made before it hold what a call was given as it was, where no forget reaches: they are to be made again.
- A model or a service is sent a person's data only when the program says it keeps nothing of what it is sent, or, for a service, where it deletes a person, which `forget` asks. Both are the program's word: that a system keeps nothing, and that its delete deletes everything it holds of the person, are not checked.

## The language

- A widget gives an event a number, a `Text`, a `Bool`, an `Id`, a `Time`, a `Duration`, a `Date`, or `Bytes`, and not a record, a list, a tuple, a map, a set, or a `Result`. Its frame is as high as what it draws, which a widget that fills what it is given, as a map does, says by its own height. The contrast that `skelpy dev` checks is the page's, and not what a widget draws in its frame.

- The contrast of a page is checked under `skelpy dev`, in the window a person opens, and only of the screens it opens: a screen nobody opens there is not checked, and an agent that only compiles does not see it. Text is checked, and not the edges of a control or a picture; a text over a picture or a gradient is not. A focus that shows nothing is found when the keyboard gives it.

- A model is asked one prompt through the Messages API: no conversation, no tools, no streaming, and no other protocol yet. A service is asked by `GET` and `POST` with JSON. An answer is read as text, or from JSON as a kind of the program. A post that fails is not sent again, since it could be done twice; whoever called sends it again. One answer is at most 1 MiB, the most any effect commits, and the effect's `commits` bounds what its event keeps of all of them.

- A program reads and writes PostgreSQL, MySQL, and SQLite, and `skelpy check --db` checks their statements. MongoDB is to come: see [databases](design/databases.md).
- A `DATETIME` of MySQL has no zone and is not read as a `Time`; a `TIMESTAMP` is. A key of a write to MySQL is at most 760 characters.
- A `Time` in SQLite is kept as milliseconds; a column of text dates is not read as a `Time`.
- `skelpy check --db` knows whether a column may be NULL only when the query reads it straight from a table; a column the query computes is left to the row check when the program runs. A `Time` goes to a database as milliseconds, so a `timestamptz` value is written `to_timestamp($1 / 1000.0)`, as the check says.
- A write's `then` is given the values the effect chose when it committed, not what the statement returned: an `insert ... returning` gives nothing back. A program makes its own `Id` with `Id.new()` and writes it.
- A key of a message, `after 0.ms charge(id) key id`, is remembered for a year from when its message was last sent or taken: the same call made again within it sends nothing twice, and one made later sends it again. A program for which that would be a mistake says in its state that it was done, as `if not order.charged`. It bounds what a server holds of its messages to those of a year, each by its hash, 37 bytes in a checkpoint.
- A queue of messages drains in a time that grows as its length: a delivery finds its message by its key and its intention, and a pass reads the writes a database can take now, not the whole queue. 500 writes queued at once are sent and recorded in about 6 ms, 2000 in 22 ms (`query`, which fails when four times the writes take more than eight times as long). `connect("memory://name")` keeps its rows in memory, as a stand-in for tests; they are not in the log and are gone when the server stops.
- A flow chooses its rows by the row's own fields, never by a copy that may be old, and by a [relation](reference.md#relations), whose rows it reads as they are. A relation names the record it ties people to, so it is declared in a module that sees that record: `projects/courses` keeps its courses in `catalog`, which imports `enrolments`, so the class of a teacher cannot be a relation of the course there, and it writes the teacher into each enrolment, which would not follow a change of teacher. An effect reads the other row through a copy (`reads`), and a view shows a field of it.
- A gate has the same identity on every node of a cluster, but in a log written before 0.6, which gave each gate one of its own: the nodes of a cluster whose logs began then call a gate's message as different identities.
- `then` runs with the values the sender chose; it is not given what the effect it follows gave back.
- The database a test gives to a connection of PostgreSQL or MySQL is of SQLite, so a statement that only the other reads, `to_timestamp($1)`, fails in a test; `skelpy check --db` asks the real one about each statement.
- A window draws a view whole at each paint and changes only what differs on the page: a screen of 100 rows of a component is drawn again in about 1 ms in Chrome on a laptop, measured by hand with `scripts/fixtures/views` and 100 notes. A flow may hold up to 1000 rows, `limit 1000`, which is not measured. A `for` over a list has no window as a flow has, so a long list is drawn whole.
- A view imports modules, other views, files, stylesheets, fonts, icons, and the texts of each language of its program; a component of a package is a `.skyview` of the package, whose look is the package's one stylesheet, so a package's view imports no file, font, or texts of its own, and a package gives no icons yet. A file a view imports is at most 8 MiB, and a built server carries every one in its binary.
- `skelpy dev` looks at the files of its program five times a second and is not told of a change by the system, and does not run a node of a cluster as its files are written: it is stopped and started. A program that changes opens its log anew, in the time a server that starts takes, and nothing else runs meanwhile.
- A `match` has at most 198 cases, since each is an `if` in the `else` of the one before and an expression has 200 levels; `a | b` in a case is one for both.
- A pure is run by the machine of Skelpy and is not made into machine code yet ([foundation roadmap](foundation-roadmap.md)): ten million turns of a loop that adds take about 0.1 s, and `fib(30)`, 1.3 million calls, 0.12 s.
- What a call holds while it computes is bounded by its steps, and by no number of its own: a list of texts takes about 80 bytes a step, so a call of 10,000,000 steps may hold most of a GB, and one that says `steps 100_000_000` ten times that. A server whose machine has less is given effects that say fewer.
- An effect has no loop but its `for`, over at most 100 items, and no `var`: a pure works out, and the effect writes. A pure has no `for` over what changes as it goes: the list is the one it was at the first turn.
- An `s-model` binds a control to one value. A person's choice of many in a `<select multiple>`, and a file, are not values a window holds, and neither is a list, whose items a page changes by its actions. An amount and a `Decimal` are typed with a point; with `type="number"` a browser takes the comma of its language too.
- A failure is said to a person in English, Italian, French, German, Spanish, Portuguese, or Dutch, and in English on a page of another language; what a program refuses with is in the words it writes, in whatever language.
- The kinds of a program are checked when it loads, and every kind is known, from what the program writes and declares. The kinds the first step of a `migrate` says it reads are held to the log when it opens: to the fields its header keeps, and, in a log written before the header kept them, row by row.


## Organisations

- A call reads the rows of its organisation through an index, and a window of an organisation is worked out again only after a commit that touched its rows; a call writes its collection as a new version that shares the rows of every other organisation. Among 20,000 rows of 100 organisations with a window in each, a call and the patches of every window take about 0.4 ms, as among 2,000 (`tenant`, which fails past three times). On many nodes an organisation is one domain, with all its rows on one node ([Many nodes](reference.md#many-nodes)), so a node copies only the organisations it holds.

## People

- A person is a cookie, and a second device is linked to it at `/account` with a code. A person who loses every device they were signed in on is a new person: there is no email or password, and no way back in. A program that needs that builds it with a `secret` and an effect.
- A person has no name that the operator can give: a teacher in `projects/courses` reads their number on the screen, `{caller}`, and the office opens the course with it. A short form, `caller.short()`, is for reading and does not name a person; a role is data, the row of a [relation](reference.md#relations) that ties a person to a row.
- Why a window's call was refused, `refusal name`, is kept by the window, as `pending` is: a reload, or a move to another screen, forgets it.
- A `for` in an effect is not in another `for`, and does not call an effect: a call runs in the same commit, once. A list of lists is walked by a message for each outer item.
- A screen's address holds the screen and its arguments, and not what the window keeps: a reload, a link, or the browser's back gives the screen its `local` values as they start, and an open `layer` closed.
- A module named `live`, `operator`, `account`, `screens`, or `styles` cannot have a screen, since its address would start with a path the server answers itself. The module is renamed.
- A screen that takes something has no address at `/`: it is at `/Name/...` even when it is the first screen, and `/` opens it only when it takes nothing.
- `/account` lists a person's devices by a short name made from the hash of each device's cookie, with when this server last saw each, which it keeps in memory: a device not seen since the server started says so. A device has no name the person gives it.

## Where it runs

- A release has the command for Linux on x64 and on ARM, built against glibc 2.28, so a distribution of 2018 or later runs it, and not one with musl, as Alpine; for Windows on x64; and for macOS on Intel and on Apple's chips. CI runs every test on Linux and Windows, and the release runs the tests and the conformance suite on each of the five, so what breaks on macOS alone is seen when a release is tried, and not at each commit.
- `skelpy test --simulate` runs one server: a message is delayed, reordered, delivered twice, or held across a stop of the server, and never lost by a network, since a sender keeps it until it is taken. With `--nodes` it runs a cluster, whose network loses, repeats, and reorders what goes between the nodes, and leaves a node without answer for a while ([reference](reference.md#commands)); a node is never taken over by another, as none is on a real cluster. A simulation of a test that gives a database of SQLite makes the database again for each run, so it costs about 7 ms a run, where one without costs about 1 ms. CI runs each test of each program 500 times.
- The browser client is checked on Chromium, Firefox, and WebKit, on Linux: each check in `scripts/` and each project's `browser.ts` runs in CI in the three, and `node scripts/browsers.ts` runs them where Playwright is installed in `scripts/`. A phone or a tablet is not checked.

## Packages

- A program's lock holds one version of each package, so two packages that need different majors of a third cannot be used together.

## Moving a declaration

- `skelpy move` keeps the name: a rename is written by hand with `was`.
