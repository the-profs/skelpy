# Roadmap

Release 0.3.0 is one process and one log. An effect runs on a snapshot of that log and appends one event, or nothing. That is the guarantee the release holds. The [changelog](../CHANGELOG.md) separates that release from the work on `main`.

The domain work below is in this repository. It is in 0.3.0. None of it weakens `allow`, views, secrets, or personal data.

## Now

One machine. Hundreds of people on a shared screen, not tens of thousands of sockets and not thousands of commits a second. In 0.3.0, beyond 0.2.0:

- Commits that are ready in the same turn share one `fsync`, and the answer is sent after it. A crash loses only the group that was not acknowledged. At 300 sessions the commit of a scalar is about 0.3 ms; a row write records that row, about 473 bytes; a patch that does not depend on who is looking is built once, about 0.8 ms for 500 rows.
- `skelpy copy` writes the log to another file, and a released command runs a program without this repository. A second device is linked at `/account` with a code.
- One clock owned by the server stamps every event and wakes for the earliest `after`, `every`, or delivery; `now` is the stamp of the event, and `Time` has arithmetic with durations.
- One writer per log: a lock on the log, and a signed route on the server that `call`, `forget`, and `copy` use while it runs.
- `sum` and `count` over a collection, which `declassify` publishes.

## Next

These come before any second machine. They are what the first people who run a program will hit, and they do not change the transaction. The first three are designed in [docs/design](design/), and are built in this order.

**1. A program in many files.** A file is a module, a folder a namespace, and a program a folder with a `sky.json` that names its entry. `import orders`, `import billing.invoices { Invoice }`, and `import ... as` for the program's files, the same forms with `use` for packages, and a front file for a folder; `export` on any named declaration, `export import` to re-export, and `internal` folders. Only a module's own effects write the state it declares. No cycles, nothing runs on import, and an unused import does not compile. Stored names carry their module, and `was` names what the log knew when a declaration moves. See [modules](design/modules.md).

**2. Where the log is kept, and checkpoints.** The log stays the model. A `Store` interface goes between the journal and the medium, and a SQLite store is measured against the file of today: SQLite becomes the default only if a grouped commit costs at most twice as much and opening and `forget` stop growing with the history. Checkpoints are built in the store that wins. See [storage](design/storage.md).

**3. Connections to databases.** PostgreSQL first, then MySQL and SQLite, then MongoDB. A read is checked row by row against a record; a write is a message sent after the event is on disk, and runs once by its key in the same database transaction. See [databases](design/databases.md).

**The operator in a window.** A person becomes the operator in a window by a one-time code that `skelpy operator link` prints, as devices are linked. From I-37. Keeps rules 3 and 9.

**Checkpoints.** Part of item 2. `bench/open.ts` shows why a snapshot alone is not enough: decoding the events is about half of the opening, and a snapshot saves only the fold and the index of marks. A checkpoint therefore comes with a history read when it is needed, which a store that reads events by `seq` gives. The compaction that replaced the events was removed for rule 4 (I-66).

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

The key is a literal `Text` or `Int`, `caller`, a parameter of the kind `Text`, `Int`, or `Id`, or a name bound by `let x = Id.new()`, kept with a hash of the canonical argument bytes. Delivery is at least once. The same key and the same arguments do not append a second event. The same key with different arguments fails and runs `else` once. The hash is stored, so a reload does not forget the mismatch. Messages from one effect run in source order, and a later one waits until the earlier one has an outcome. `else` also runs when the later effect rejects, and that event carries the same key, so a duplicate does not compensate twice. `pending` on the first effect stays until the later effect commits, or the `else` effect commits. `stop` removes a message that has not run. A crash after the first commit reloads the message and delivers it again.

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

## Ideas from the audit

These came from the problems in [issues](issues.md) and from six programs written as a user would write them. They are not promised. Each says which problem it comes from and which [design rule](design-limits.md) it must keep. An idea that is built is moved up, and one that is turned down is written in design limits with the reason.

**A key per subject (crypto-shredding).** The hashes of crossings are sealed this way already (I-35). The rest of the idea: every personal value in the log is sealed under the key of its subject, and `forget` deletes the key, so every copy and backup is unreadable at once. It closes the `skelpy copy` limit. Keeps rule 14.

**`Personal[T]`, `Secret`, and `Replica[T]` as types.** The rules that work by shapes today (`leaks()`, `rejectCompare`), and `personal`, which the checker now finds by the record of each field (I-68), become type constructors that `fits` and `binop` enforce everywhere, and the syntactic passes are deleted. From I-28, I-29, I-44. Keeps rules 6, 7, and 13.

**Window names as a namespace.** A screen declares what its window may hold, with kinds, as a view declares what it may see, and the server checks every frame against it. From I-25. Keeps rules 9 and 12.

**Forms.** `form NewRoom -> open_room(title) { input title label "Room" ... button "create" }` submits once per gesture with one call id, clears its locals when the effect commits and keeps them when it refuses. A typed input (`input seats: Int`) parses on the device as a preview and on the server as the argument check. `if refused open_room { text "{refusal open_room}" }` shows the outcome in place, kept per window and not in the log. From I-45. Keeps rules 9, 12, and 13.

**`reads`: a read of a second row that may be stale.** `effect add_to_cart(product: Id, qty: Int) reads catalog[product]` reads a row of a replica, takes no lock, and records the version that it read. A role check is `reads roles[caller]`, and a price is read on the server and not sent by the client, which is what the one-row rule forces a program to do today. A view field may be a lookup into a replica (`author_name = names[author].name`). From I-44. Keeps rules 1 and 2, since the read is declared as one that may be old.

**More aggregates.** `mean`, and a `where` in an aggregate, beside the `sum` and `count` that `declassify` takes; and a screen that shows a total without receiving rows. From I-28.

**Owner-only fields in a view.** `note to author` sends the bytes only to the window whose caller is the subject, and an empty slot to everyone else. From I-28. Keeps rules 5 and 7.

**A bounded `for` in an effect, over a list value.** `for l in c.lines limit 20 { after 0.ms take_stock(l.product, l.qty) key l.id else release(caller) }` iterates a list the effect already holds, with a limit that is required, and may only send crossings or touch the same row. From the shop program, where the checkout of N lines became a recursive chain of `after`. Keeps rules 1, 2, and 18.

**An `Int` and `Text` library.** `min`, `max`, `Int.parse` that gives an `Option`, and a closed list of methods: `Text.length`, `trim`, `lower`, `upper`, `starts_with`, `List.length`, `first`, `last`. A method that is not in the list is a compile error. Money gets `amount.percent(22, round half_even)` and `amount.split(3)`, whose parts sum back, with the rounding written and never implied (rule 15: no float).

**Order and window of a flow.** `sort field desc` and `limit 50 from end`, so a chat shows its last messages. Both are bounded and the row index already keeps the order. Keeps rule 18.

**A URL for each screen.** `go Chat(id)` pushes `/Chat/<id>` with typed arguments, the server checks the screen's `allow` when it is opened by URL, and `back` is the browser's history. A reload stays on the screen.

**A package that uses another.** `require` in a package's manifest, installed and locked with it, and a file of the package that `use`s what it requires through the same lock. With it, what a package does not export is linked under a name of its own, so an exported pure may call a helper. From I-58.

**`skelpy install`.** It rebuilds `packages/` from `sky.lock.json`, compares each hash, and refuses a change, so a checkout is reproducible and `packages/` need not be committed. From I-58.

**Hand-written ids that are not sequential.** `Id.new()` today gives `...01000000`, `...02000000`, which are guessable and unreadable on a screen. An Id is random in 128 bits and the log keeps it, so a replay gives the same one. A short form is for people to read.
