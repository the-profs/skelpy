# Design: where the log is kept

Status: measured on 2026-12-06; SQLite meets the gate (see "The measurement"). The store is built behind an interface in the steps below.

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
7. Later, many domains on many machines (roadmap, "Milestone: many domains").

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
