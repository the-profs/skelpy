# Roadmap

Version 0.1 is one process and one log. An effect runs on a snapshot of that log and appends one event, or nothing. That is the guarantee this repository holds, and the tests pin it down.

Nothing below is part of 0.1. None of it weakens `allow`, views, secrets, or personal data.

## Now

One machine. Hundreds of people on a shared screen, not tens of thousands of sockets and not thousands of commits a second. Commits already waiting share one `fsync`, and the acknowledgement is sent after it.

## Next

These come before any second machine. They are what the first people who run a program will hit, and they do not change the transaction.

**The same thread.** Commits that are ready in the same turn share one `fsync`, and the answer is sent after that `fsync`. A crash loses only the group that was not acknowledged. The meaning of `effect` is unchanged: one event, or nothing. Building the patch for each session is still the larger cost, and it happens after the append.

**The first measurement.** At 300 sessions the commit itself is about 0.3 ms. A patch that only changes shared data, and does not touch presence, is about 1.6 ms for all of them. It was about 10 ms when every session scanned every other session. A `flow` with no `where`, and a `where` that reads only the row, are calculated once per commit. A `where` that reads `caller` or a local still runs per session, because those values differ. What remains is the record sent to each session, and any filter that really depends on that session.

**What a first user needs.** An account that survives a new device. A copy of the log that lives outside the process. An install that is not "clone this repository and install Bun". Login, backups, and installation stay outside 0.1.

## Milestone: many domains

A domain is the unit that has one log and today's transaction. Adding domains is how the model grows. It is not, by itself, survival of a dead machine: if the node that holds a domain stops, that domain does not answer. Replication and failover are not this milestone.

### Where a domain is

A scalar name is one domain. `stock` does not split.

A collection is partitioned by the row `Id`. Each row is its own domain. A hot collection does not stay on one machine just because it has one name.

An effect that touches two row identities is a crossing, including a transfer from one row to another. It does not compile as one transaction. The same rule as today: an effect is either a transaction on shared state, or a call that waits on the outside, never both. A call that waited across domains would hold the transaction open for the whole trip, and a crash between the reply and the append could run it twice.

Queues and locks on a single identity are a second concurrency level inside a domain. They stay specified. On one thread they are not something a program can watch. They are not how domains scale. The unit that serializes a transaction is the domain.

### Delivery

Crossing is a later effect. The first domain commits the intention. A following effect, on the other domain, applies the result. Inside a domain the guarantee stays the one from 0.1: one commit, or none. Between domains the outcome is eventual. A window reads the latest commit of its own domain. It does not read a draft from another machine.

The pieces that already exist are the ones this will use: `after` and `stop` for a later effect, an idempotency key of the same kind as a gate key, and `pending` on the screen while there is no outcome yet. They are not yet the protocol. The milestone has to name all of these before it can be built:

- delivery at least once
- the idempotency key on the receiving effect, so a duplicate does not append a second event
- an order between the messages of one intention
- a compensating effect on the first domain if the second rejects
- how `pending` ends: the later effect committed, or the rejection arrived

Until those are named, "a later effect applies the result" is the shape, not a proof.

### Reference data

An effect does not read a second domain. A price list that every domain needs is an explicit replica, copied in, not a live read. The type says the replica may lag. A program cannot use it where the current value of the other domain is required. A stale copy must not look like the latest commit.

### What may be copied

A value allowed onto a device, through a view, is not thereby allowed onto another node. A message between domains is its own type, with its own `allow`. The protocol carries only what that type lets out.

A `personal` value that is copied keeps its mark. It enters the personal index of the domain that receives it. Otherwise `forget` cannot see the copy. `forget` is then an operation across the domains that hold a mark for that person, and the language has a way to know when it has finished. A `secret` still does not appear in a message, any more than it appears in a patch.

`allow`, views, secrets, and personal fields do not get looser because there are more machines.

### Tests

0.1 is held in place by tests. Domains need the same. A simulated network, deterministic: delivery delayed, duplicated, dropped, and reordered, and a crash between the two commits. Without that, "eventual" is a sentence, not a behavior.

This is not absolute consistency at an unbounded scale. The absolute consistency stays inside the domain. The scale grows by adding domains, not by making one log pretend to be many.
