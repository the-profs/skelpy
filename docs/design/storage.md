# Design: where the log is kept

Status: built, released in 0.4.0. Measured on 2026-12-06; SQLite meets the gate (see "The measurement") and is the store. Checkpoints are built, with the four steps of the plan: a `forget` reads and writes back only the events that hold the person.

## What is decided, and what is open

The log stays the model. Every effect appends one event or nothing (rule 3), only `forget` and a retention the program declares remove anything (rule 4), a state can be read at any instant the log holds, and a copy can be checked against the log. Those rules are what `allow`, views, personal data, crossings, and `--at` stand on. A store that keeps only the current state in tables, as an ordinary CRUD application does, would drop them, and it is not proposed. A program that needs to work with an existing database reaches it through a connection ([databases](databases.md)), not by making that database the log.

What is open is the medium: the file Skelpy writes today, or a database engine that holds the same events.

## What the store must do

1. Durability: a commit is answered after it is on disk, and a crash loses only what was not answered. Commits share an `fsync`.
2. Opening in a time that does not grow with the history. When this was written it was about 30 µs per event (the first build's `bench/open.ts`), so a million events take about half a minute.
3. Reading the history when it is needed: `--at`, an answer to a call sent again, a `forget`, `skelpy copy`.
4. `forget` that clears a person's values where they are, without rewriting the whole log. Today a forget on disk rewrites the file.
5. One writer per log, and a copy or a backup taken while the server runs.
6. One binary, no service to install, for `skelpy dev` and for a small deployment. Linux, macOS, and Windows.
7. Later, many domains on many machines (roadmap, step 5.3).

## The options

**A. The file of today.** An append-only file of CRC-framed events, with a salt, a lock, and a header. It works, and it is tested on three systems. Points 2, 3, and 4 are ours to build: an index of the frames, a checkpoint, reads by position, and a forget that rewrites only the frames it changes. Each is a piece of storage engine that we would write, test against crashes, and keep.

**B. SQLite, through `bun:sqlite`.** It was part of Bun, which ran the first build, so the binary stayed one file and nothing was installed. The log is a table of events, `seq` as the key and the event as bytes in our codec. A checkpoint is a row in another table. A commit is a transaction, and a group of commits shares one. Opening reads the last checkpoint and the events after it. `--at` and a call sent again read events by `seq`. `forget` updates the rows that the index of marks names and nothing else, with `secure_delete` on so the old bytes are overwritten. A copy while the server runs uses SQLite's backup. The engine has decades of tests against crashes and power loss. The costs: the file is SQLite's format and not ours, a commit is a transaction where it is an append today, and its speed must be measured.

**C. PostgreSQL.** The same tables on a server. This is the store for a deployment that wants managed backups, replication, and several machines. It needs a server, so it is not the default for `skelpy dev`, and every commit pays a round trip.

**D. A store of our own beside SQLite.** Rejected: it is option A with more work.

## Proposal

1. A `Store` interface between the journal and the medium: append a group of events, write a checkpoint, read events by `seq`, rewrite the events of a person, open, lock, copy. The file of today is its first implementation, so nothing changes for users while the interface is made.
2. A SQLite store behind it, measured against the file with the same benchmarks of the first build: `bench/disk.ts` (a commit alone and in a group), `bench/open.ts` (8000 and 32000 events), and a forget on disk. **Decision gate:** SQLite becomes the default if a commit in a group is no more than twice the cost of the file's, and opening and forget no longer grow with the history. Otherwise the file stays the default, and checkpoints are built on it.
3. Checkpoints, in the store that wins. A checkpoint is the state after one event, with the schema version of each record, written every N events or M megabytes. Opening reads it and the events after it. `--at` before it reads the events from the store. A migration reads a checkpoint as it reads the events. A `forget` writes the checkpoint again with the person cleared. Rule 4 holds, since a checkpoint removes no event.
4. `skelpy copy` converts: a `.sky.log` into the new store, and back, for as long as the file format is supported. A log of 0.3.0 is opened by the next release.
5. PostgreSQL as a second store, after the connections of [databases](databases.md) bring a PostgreSQL driver into the codebase. Then the store of a deployment is chosen by the address: `skelpy serve app.sky --store postgres://...`.

## Checkpoints: the plan

Opening reads the whole history because the server keeps it in memory and derives from it what it needs. A checkpoint saves what is derived, so opening reads the last checkpoint and the events after it, and the events before stay in SQLite until something asks for one.

What the server derives from the history today, and where each goes:

| Derived from every event | In the checkpoint | Asked of the history later |
| --- | --- | --- |
| the state, `foldShared` | the state, with the schema version of each record | `--at` before the checkpoint folds from the start |
| the last `seq`, time, and identity handed out | yes | |
| jobs waiting, `replayPending` | yes | |
| messages to deliver, their hashes, and their order (`foldCrossings`) | yes | |
| gate keys already used, and crossings done | yes | |
| the index of marks of personal values | the marks of the events before it | `forget` reads the events it names, by `seq` |
| the last run of each job of `every` | yes | |
| what each `declassify` published, by key | yes, instead of reading every event at each one | |
| deliveries to other logs, for `forget` | yes | |
| answers to calls, by call id | no | a call sent again is looked up by its id in an index of SQLite |

The steps, each with its tests:

1. Each row above is kept as the server runs, so no commit reads the whole history: `declassify` and `forget` read what they keep, not every event.
2. The checkpoint: written every 1000 events, in SQLite beside the frame it follows, as one value in the codec, with its sum. Opening takes the last one, applies the renames of `was` and the migrations to it as to an event, and replays the events after it. A checkpoint that cannot be read is skipped, and the history is read whole: it is never needed for correctness. A test opens every log both ways and compares the two worlds.
3. The history read when it is asked for: the events before the checkpoint are not decoded at opening. An event is read by its `seq`; a call id by an index.
4. `forget` in SQLite rewrites the rows of the events it clears, and the checkpoints, and not the whole log.

The file of 0.3 has no checkpoints; it is read whole, as it is today.

## The measurement

The first build's `bench/store.ts` wrote 32000 events with a personal field through the server (17.2 MB), then stores the same frames in the file and in SQLite (WAL, `synchronous = FULL`, so a commit answered is on disk in both) on the same disk, and measures each. Two runs on a Linux machine of the cloud:

| | file | SQLite |
| --- | --- | --- |
| a commit that waits for its own sync | 0.18 ms | 0.13 to 0.37 ms |
| a commit that shares a sync with 49 others | 0.006 ms | 0.006 to 0.010 ms |
| reading every event back, as bytes | 23 to 26 ms | 18 to 19 ms |
| reading one event by its number | 19 to 21 ms (the whole file) | 0.007 ms |
| clearing a person from 20 events | 53 to 61 ms (the whole file) | 0.19 ms |

A grouped commit costs the same, well inside twice; reading one event and clearing a person stop growing with the history, which is what checkpoints, `--at`, and `forget` need. So the gate is met, and SQLite becomes the store. The frames are stored as they are, with their sums and salt, so a damaged row is found as a damaged frame is today: SQLite does not check its pages by itself. The figures of the disk change with the machine; the bench is in CI so the comparison is run again on each change.

## Why measure first

The choice touches every commit. The measurement is a few days of work and it gives the answer. Building checkpoints on the file first would be work that option B makes unnecessary, and building on SQLite without measuring would risk the commit cost that the group `fsync` won. So step 1 and 2 come before checkpoints.

## What does not change

The language, the rules in [design limits](../design-limits.md), the event, the codec, and the guarantees of a commit. A program does not know where its log is.

## The store of the Rust build

Status: decided on 15 December 2026, for the foundation, and built on 15 December 2026 ([roadmap](../foundation-roadmap.md), step B5); the store of `skelpy` since the switch.

The Rust build keeps the log in a store of its own, option A grown into an engine, and reads the log of SQLite and the file of 0.3 to take them over. What decided it is what the foundation is for ([design](foundation.md)): the code that opens a log in twenty years is code the project owns; a commit is an append, which the disk does best and `io_uring` does without a call for each write; the bytes of a value are read where they are, without copying them (step E3 measured these two, and built neither: [what the disk costs](disk.md)); and a log too long to keep whole is archived a segment at a time, each sealed in a chain (step C5). SQLite in Rust is a library in C, whose format is not ours and whose every commit is a transaction. Option D was rejected for the first build because SQLite came with Bun; in Rust nothing comes for free, and the pieces option A lacked, an index, a checkpoint, a read by position, and a forget that rewrites only what it changes, are each written once, with tests against crashes at every byte.

A log is a folder, `app.sky.log`, which holds the root, the frames after it in segments of 64 MiB, with an index of the events of each full one, the last two checkpoints, the people's keys in slots of fixed size, the lock, and the archive; [the specification](../spec/log.md#the-store) gives their bytes.

The archive, `archive/`, holds the segments whose frames all come before the oldest checkpoint kept, never the last, moved there whole, and `archive/chain`, a record for each with the SHA-256 of its file and a link to the record before; the root holds the last link and how many there are. A server that opens the log reads none of its segments, and of the chain only the last record the root counts, whose link the root holds, and those after it, which a stop left unsealed: opening costs the same with 4,000 archived segments as with 16,000. The rest of the chain is read, its links checked, the first time the server asks of a segment, and kept in memory as a summary, so finding an archived event is a binary search of the records and one index. `check --log`, `copy`, and `--at` read the archive whole, and hold each segment to its hash as they read it and the chain to the root. `why` and `person` look a few events up, and read the log as a server opens it, from its last checkpoint: beside each full segment, live or archived, is its finder, its events by who called them and by the names and rows they wrote, each a hash and the event's number in the order of the hashes, so of the events before the checkpoint they read the ones that may be theirs, each alone where its index says, and of a segment that holds none of them only the head of its finder and a stretch of it. With 4,000 archived segments, a `why` or a `person` costs a look at each finder, and not every event of the log decoded, opened, and renamed. A `forget` does not write it again: the person's values there are sealed with the key it deletes. A program that declares `log keep 2.years` has the events of the archive older than that removed, those that hold nothing of a person's that still opens, each segment written again without them and the chain saying it, and keeps a checkpoint in the archive from which `--at` works out an earlier state ([the archive](../spec/log.md#the-archive)). A segment a retention looked at and removed nothing from is noted in `archive/kept` with what its kept events depend on, the keys of the values that still open in them and the first end of a day among them, and is not read again until one of those keys is deleted, that day ends, or a forget names it; so the work of a retention at each checkpoint is of the segments archived since and of those to look at again, and never of the whole archive. It runs in the server's turn, at a checkpoint: moving it to a thread of its own would have the thread and the turn share the chain and the root, which the turn writes, and the cost it would take off the turn is already of the new segments only.

A checkpoint says where each person's values are only in the events the archive did not hold when it was written, and the world keeps in memory where they are only in those and in the events it holds: a `forget` clears a person's values on the disk by deleting their keys, in the archive as in the segments and the checkpoints ([what the disk costs](disk.md#a-forget-that-writes-nothing-again)), and `archive/kept` says which segments a retention looks at again, so what is kept of the people's places is of the events since the archive, and does not grow with the history. Checkpoints are spaced by the bytes the log grows, as many as the last checkpoint less its places of people's values: those are of the events since the archive, and counted they would space checkpoints further apart the further apart they were, which kept more segments out of the archive, which made the next checkpoint larger again. Measured on 18 December 2026, with segments of 2,000 bytes and a checkpoint each 20 events, fifty people writing their notes again and again: at 4,000 events the live segments were 77 and the last checkpoint 121,702 bytes, both growing with the history, and they are now 4 and 9,007 bytes from the first thousand events on. The live segments hold about twice the state, whatever the history.

A checkpoint holds the ids of the calls whose answers are on their way, and not of every call answered. A window sends a call again, by its id, when it did not hear the answer, and the call is then answered from its event and not run twice; so the id of each call was kept, in memory and in each checkpoint, for the thirty days a window may stay away. A server that took 450,000 calls of a program whose state is one number held 273 MB and wrote checkpoints of 23.8 MB, and the thread of its world spent a fifth to a third of its time writing them. Now a window says which answers it heard, with the next thing it says or a second later ([protocols](../spec/protocols.md#what-a-window-sends)), and the id is let go of then, here and on the node the call ran on: the same server holds 82 MB after 450,000 calls and 84 MB after 720,000, and its checkpoints are 10 KB. One whose program holds 500 rows and a sorted flow, under 90 windows, answers 24,455 calls in a second where it answered 20,181, the slowest in 121 ms where it took 264. Only an id no window says it heard waits its thirty days: of a tab closed with the answer on its way. A server that stopped reads the calls since its last checkpoint from their events, their ids with them, so a window that connects says once more the last 64 it heard, and what stays is of the windows that do not come back.

The checkpoints the archive keeps cost disk. One is kept when segments are archived, at most one a day, or one each sixty-fourth of the time the log is kept when that is longer, so a log kept two years keeps about 64 and one kept thirty days about 30, each a state whole; the ones older than the newest one older than the time the log keeps are deleted. Each is the file of `checkpoints/` linked under a second name, `archive/<n>.<time>.ckp`, since a checkpoint is never written again where it is: while it is also among the last two it costs no byte more, and it is copied only where the system makes no link. Its name says its time, so none is read to learn when it was, and those `--at` reads are read the newest first, only until one is at or before the instant. A `forget` takes no checkpoint away: what one holds of the person is sealed with the key the forget deletes.

A commit appends its frames to the last segment and makes it durable; the commits of one turn share it. The frames are the file's, so a write cut by a crash, at the end of the last segment, is told from damage by what follows it, no later write reading after it ([what the disk costs](disk.md#a-commit-that-waits-for-its-own-bytes)), and cut away; anything else that does not sum is damage. Opening reads the root, the last checkpoint that reads, and the frames after it; the index of the last segment, which is not full, is made by reading it. A `forget` is its event and nothing beside it: once the event is on disk the keys of its people are deleted where they are, and nothing of the log is written again, so what was sealed with them reads as forgotten wherever it is ([what the disk costs](disk.md#a-forget-that-writes-nothing-again)). An index a stop left out of date is made again from its segment. A copy is the root, the checkpoints, and the segments up to the last frame that sums, which a running server only appends to.

A log of SQLite or the file is taken over when it is opened: it is read, by a reader of SQLite's format of our own that reads its pages and its write-ahead log, and by the reader of the file, and its frames are written to a new folder beside it, which is then renamed into its place; the old log is kept beside it as `app.sky.log.<format>`, and its keys are moved into the new store. A log of an earlier format is written in today's as it is taken over: with a salt of its own, each person's value sealed with their key, and each device by the hash of its token, so a copy of the store holds no person's value and no token as they are. Nothing is lost if this stops half way: the old log stays where it was until the new one is whole.

Every change the log makes to the disk goes through `skelpy_runtime::disk`, one function for each kind of change, which a test counts and refuses: `crates/skelpy-runtime/tests/stops.rs` stops a log at each step of its beginning, of a segment begun and archived, of a `forget`, and of a restore, and refuses each step alone, as a disk full for a moment does, and holds that the log opens again with every commit that was answered. What makes it hold is one rule: a thing of several parts is made whole where nothing reads it, and becomes the log's by one step, the root of a new store written last, a segment moved into place with its head, a copy renamed into the folder it takes the place of.

The boundary between a commit, its event on disk, and a key deleted is decided once. A key is on disk before any event sealed with it, and deleted only after the event that cleared its values is. The commits of a server's turn share one wait for the disk, so a `forget` ends the turn: what came before is written with it, its keys go, and what the person writes after has a new key. A key says the first event it seals, so a value sealed with an earlier key of the same person, in a segment, a checkpoint, the archive, or a copy, is read as forgotten and not as damage. And the log says, of each person it ever forgot, the event of their last forget, in its root, its checkpoints, and the events themselves, so a key from before that event, which a stop left or a backup brought back, is told from the one the person came back with and deleted, however long after ([the bytes](../spec/log.md#the-keys)). A day that ended never has a key made for it: what is still held of it is written as forgotten.
