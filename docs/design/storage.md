# Design: where the log is kept

Status: built, released in 0.4.0. Measured on 2026-12-06; SQLite meets the gate (see "The measurement") and is the store. Checkpoints are built, with the four steps of the plan: a `forget` reads and writes back only the events that hold the person.

## What is decided, and what is open

The log stays the model. Every effect appends one event or nothing (rule 3), only `forget` removes anything (rule 4), a state can be read at any instant, and a copy can be checked against the log. Those rules are what `allow`, views, personal data, crossings, and `--at` stand on. A store that keeps only the current state in tables, as an ordinary CRUD application does, would drop them, and it is not proposed. A program that needs to work with an existing database reaches it through a connection ([databases](databases.md)), not by making that database the log.

What is open is the medium: the file Skelpy writes today, or a database engine that holds the same events.

## What the store must do

1. Durability: a commit is answered after it is on disk, and a crash loses only what was not answered. Commits share an `fsync`.
2. Opening in a time that does not grow with the history. Today it is about 30 µs per event (`bench/open.ts`), so a million events take about half a minute.
3. Reading the history when it is needed: `--at`, an answer to a call sent again, a `forget`, `skelpy copy`.
4. `forget` that clears a person's values where they are, without rewriting the whole log. Today a forget on disk rewrites the file.
5. One writer per log, and a copy or a backup taken while the server runs.
6. One binary, no service to install, for `skelpy dev` and for a small deployment. Linux, macOS, and Windows.
7. Later, many domains on many machines (roadmap, step 5.3).

## The options

**A. The file of today.** An append-only file of CRC-framed events, with a salt, a lock, and a header. It works, and it is tested on three systems. Points 2, 3, and 4 are ours to build: an index of the frames, a checkpoint, reads by position, and a forget that rewrites only the frames it changes. Each is a piece of storage engine that we would write, test against crashes, and keep.

**B. SQLite, through `bun:sqlite`.** It is part of Bun, so the binary stays one file and nothing is installed. The log is a table of events, `seq` as the key and the event as bytes in our codec. A checkpoint is a row in another table. A commit is a transaction, and a group of commits shares one. Opening reads the last checkpoint and the events after it. `--at` and a call sent again read events by `seq`. `forget` updates the rows that the index of marks names and nothing else, with `secure_delete` on so the old bytes are overwritten. A copy while the server runs uses SQLite's backup. The engine has decades of tests against crashes and power loss. The costs: the file is SQLite's format and not ours, a commit is a transaction where it is an append today, and its speed must be measured.

**C. PostgreSQL.** The same tables on a server. This is the store for a deployment that wants managed backups, replication, and several machines. It needs a server, so it is not the default for `skelpy dev`, and every commit pays a round trip.

**D. A store of our own beside SQLite.** Rejected: it is option A with more work.

## Proposal

1. A `Store` interface between the journal and the medium: append a group of events, write a checkpoint, read events by `seq`, rewrite the events of a person, open, lock, copy. The file of today is its first implementation, so nothing changes for users while the interface is made.
2. A SQLite store behind it, measured against the file with the same benchmarks: `bench/disk.ts` (a commit alone and in a group), `bench/open.ts` (8000 and 32000 events), and a forget on disk. **Decision gate:** SQLite becomes the default if a commit in a group is no more than twice the cost of the file's, and opening and forget no longer grow with the history. Otherwise the file stays the default, and checkpoints are built on it.
3. Checkpoints, in the store that wins. A checkpoint is the state after one event, with the schema version of each record, written every N events or M megabytes. Opening reads it and the events after it. `--at` before it reads the events from the store. A migration reads a checkpoint as it reads the events. A `forget` writes the checkpoint again with the person cleared. Rule 4 holds, since no event is removed.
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
| messages to deliver, their hashes, and their order (`foldCrossings`, `crossingOrders`) | yes | |
| gate keys already used, and crossings done | yes | |
| the index of marks of personal values | the marks of the events before it | `forget` reads the events it names, by `seq` |
| the last run of each daily job | yes | |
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

`bench/store.ts` writes 32000 events with a personal field through the server (17.2 MB), then stores the same frames in the file and in SQLite (WAL, `synchronous = FULL`, so a commit answered is on disk in both) on the same disk, and measures each. Two runs on a Linux machine of the cloud:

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

Status: decided on 15 December 2026, for the foundation ([roadmap](../foundation-roadmap.md), step B5); being built.

The Rust build keeps the log in a store of its own, option A grown into an engine, and reads the log of SQLite and the file of 0.3 to take them over. What decided it is what the foundation is for ([design](foundation.md)): the code that opens a log in twenty years is code the project owns; a commit is an append, which the disk does best and `io_uring` does without a call for each write; the bytes of a value are read where they are, without copying them; and a log too long to keep whole is archived a segment at a time (step C5). SQLite in Rust is a library in C, whose format is not ours and whose every commit is a transaction. Option D was rejected for the first build because SQLite came with Bun; in Rust nothing comes for free, and the pieces option A lacked, an index, a checkpoint, a read by position, and a forget that rewrites only what it changes, are each written once, with tests against crashes at every byte.

A log is a folder, `app.sky.log`, which holds:

| File | What |
| --- | --- |
| `root` | `SKR1`, then the root, one frame summed with no salt, written whole, to a file beside it that is renamed over it |
| `segments/<n>.seg` | `SKS1`, the number of its first frame after the root, a `u64`, and frames, each as the file's: its length, its value, and its sum with the salt. `<n>` is that number in 16 digits. A segment takes frames until it holds 64 MiB, and the next is begun |
| `segments/<n>.idx` | Of a segment that is full: for each event in it, its `seq` and the place of its frame, two `u64`s, so an event is read by its number without reading the segment |
| `checkpoints/<n>.ckp` | `SKC1`, the number of the last frame it is of and the last event, two `u64`s, then one frame summed with no salt; the last two are kept |
| `keys` | The people's keys, in slots of 128 bytes: a byte that says whether the slot holds a key, the subject in 79 bytes, zeros after it, the key's 32 bytes, 12 bytes of zeros, and the CRC-32 of the 124 before it. A key is written into a free slot, and deleted by writing the slot over with zeros where it is, then made durable, so it is left nowhere |
| `forgets` | The forgets begun and not ended, as in the keys of SQLite, written whole |
| `lock` | As the lock of today |

A commit appends its frames to the last segment and makes it durable; the commits of one turn share it. The frames are the file's, so a frame cut by a crash, at the end of the last segment, is found by its length and its sum, and cut away, and anything else that does not sum is damage. Opening reads the root, the last checkpoint that reads, and the frames after it; the index of the last segment, which is not full, is made by reading it. A `forget` writes again only the segments that hold the person's events, each to a file beside it renamed over it, with their indexes, and takes the checkpoints away; their keys are deleted where they are. A copy is the root, the checkpoints, and the segments up to the last frame that sums, which a running server only appends to.

A log of SQLite or the file is taken over when it is opened: it is read, by a reader of SQLite's format of our own that reads its pages and its write-ahead log, and by the reader of the file, and its frames are written to a new folder beside it, which is then renamed into its place; the old log is kept beside it as `app.sky.log.<format>`, and its keys are moved into the new store. Nothing is lost if this stops half way: the old log stays where it was until the new one is whole.
