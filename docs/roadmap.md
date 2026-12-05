# Roadmap

Release 0.2.0 is one process and one log. An effect runs on a snapshot of that log and appends one event, or nothing. That is the guarantee the release holds. The [changelog](../CHANGELOG.md) separates that release from the work on `main`.

The domain work below is in this repository. It is in 0.2.0. None of it weakens `allow`, views, secrets, or personal data.

## Now

One machine. Hundreds of people on a shared screen, not tens of thousands of sockets and not thousands of commits a second. Commits already waiting share one `fsync`, and the acknowledgement is sent after it.

## Next

These come before any second machine. They are what the first people who run a program will hit, and they do not change the transaction.

**The same thread.** Commits that are ready in the same turn share one `fsync`, and the answer is sent after that `fsync`. A crash loses only the group that was not acknowledged. The meaning of `effect` is unchanged: one event, or nothing. Building the patch for each session is still the larger cost, and it happens after the append.

**The first measurement.** At 300 sessions the commit of a scalar such as `stock` is about 0.3 ms. That figure is not a collection. A row write records that row, not the rest of the collection: one row update encodes to 473 bytes without `fsync`, in a collection of one row or of 160. When the patch does not depend on who is looking, it is built once: about 0.8 ms for 500 rows, where it used to be about 23 ms. Sessions that share the screen, the mode, and the scroll share one encoding of that patch. A `where` that reads `caller` or a local still runs per session. The account token stays in the cookie. It is not written into the patch.

**What a first user needs.** `skelpy copy` writes the log to another file. `forget` does not rewrite that copy. Release 0.2.0 runs a program without cloning this repository. On `main`, and not in 0.2.0, a person on a second device is linked at `/account` with a code.

## Milestone: many domains

A domain is the unit that has one log and today's transaction. Adding domains is how the model grows. It is not, by itself, survival of a dead machine: if the node that holds a domain stops, that domain does not answer. Replication and failover are not this milestone.

### Where a domain is

A scalar name is one domain. `stock` does not split.

A collection is partitioned by the row `Id`. Each row is its own domain. A hot collection does not stay on one machine just because it has one name.

An effect that touches two row identities is a crossing, including a call to an effect that reads or writes a second row, and including a transfer from one row to another. It does not compile. A call on the same row is the caller's transaction: one commit for the chain, and a `reject` anywhere in the chain appends nothing. One row is one transaction, and so is one row together with a scalar. The same rule as today: an effect is either a transaction on shared state, or a call that waits on the outside, never both. A call that waited across domains would hold the transaction open for the whole trip, and a crash between the reply and the append could run it twice.

`locks orders` may still read every row and write the whole collection. That is legal, and it stays on one log. It is not a per-row domain operation, and it does not cross.

Queues and locks on a single identity are a second concurrency level inside a domain. They stay specified. On one thread they are not something a program can watch. They are not how domains scale. The unit that serializes a transaction is the domain.

### Delivery

Crossing is a later effect. The first effect commits its own writes and the message. A following effect applies the result. Inside a domain the guarantee stays the one from 0.1: one commit, or none. Between domains the outcome is eventual. A window reads the latest commit of its own domain. It does not read a draft from another machine.

```sky
after 0.ms apply(intent) key intent else undo(intent)
```

The key is `Text`, `Int`, or `Id`, kept with a hash of the canonical argument bytes. Delivery is at least once. The same key and the same arguments do not append a second event. The same key with different arguments fails and runs `else` once. The hash is stored, so a reload does not forget the mismatch. Messages from one effect run in source order, and a later one waits until the earlier one has an outcome. `else` also runs when the later effect rejects, and that event carries the same key, so a duplicate does not compensate twice. `pending` on the first effect stays until the later effect commits, or the `else` effect commits. `stop` removes a message that has not run. A crash after the first commit reloads the message and delivers it again.

This is the delivery. One process can still run both commits in one turn when nothing holds them apart. The same message can also leave one log and commit on another. The sender keeps it until the other log has the key. A duplicate there does not append again. The sender's own values stay as they were. If the node that holds a domain stops, that domain does not answer. Replication and failover are not this milestone.

### Reference data

An effect does not read a second domain. A price list that every domain needs is an explicit replica, copied in, not a live read.

```sky
replica listed of price = 5
```

`listed` can move on its own. Writing it where the current `price` is required does not compile, and neither does comparing the two. A later effect that only reads `listed` does not read `price`.

### What may be copied

A value allowed onto a device, through a view, is not thereby allowed onto another node. A `message` is its own declaration, with its own `allow`. The value that crosses keeps only the fields that declaration lists. A `personal` field keeps its mark.

A `personal` value that is copied keeps its mark. It enters the index of every place it was stored, including a message that has not been delivered. `forget` clears those places on this log, and it sends a deletion to every log that already committed a copy. `forgotten caller` is true only when the local index is empty and every delivered copy has been confirmed deleted. Until that acknowledgement, `forgotten` is false. A node that never answers leaves `forgotten` false. That is not replication and not failover. A `secret` still does not appear in a message, any more than it appears in a patch.

`allow`, views, secrets, and personal fields do not get looser because there are more machines.

### Tests

0.2.0 is held in place by tests. The domain behavior in this repository is held the same way: a deterministic network delays, duplicates, drops, and reorders a message, and a crash sits between the two commits. `skelpy dev` still opens one process. A name is not placed on one machine yet. `forget` of a copy already committed on another log stays unfinished until that log confirms the deletion. If the other node never answers, `forgotten` stays false.

This is not absolute consistency at an unbounded scale. The absolute consistency stays inside the domain. The scale grows by adding domains, not by making one log pretend to be many.
