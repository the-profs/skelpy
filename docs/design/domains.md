# Many domains on many machines

Status: built, released in 0.5.0: the plan, `skelpy place`, a message handed to the node of its domain, calls routed to the node of their domain, the copy of the other nodes' rows that windows read, a person known on every node, `forget` across nodes, and `skelpy test --simulate --nodes`, checked in one process over a network that loses, duplicates, reorders, restarts, and goes silent, between two processes over HTTP, and with three nodes and a browser (the three steps below). For [roadmap](../roadmap.md) 5.3. The choices below were made with the owner on 14 December 2026: the rows of a collection are spread over the machines by a hash of their `Id`, with what must stay together kept together; the operator gives the list of machines, and they talk over HTTPS, each message signed with a key of the cluster; and each machine keeps a copy of the rows of the others, which its windows read. The domains themselves, their delivery, and `forget` across logs are in the roadmap, and built for one process since 0.3.0: this is where each domain runs.

## What a machine holds

A domain is one log and its transactions. A machine, a node, holds some domains: its log has their rows, and only it writes them. Where each domain is follows from the program and the list of nodes, and from nothing else, so the same program on the same list places every domain the same way on every node, and a node knows where any domain is without asking.

The program says what must stay together, and the compiler reads it:

- A scalar, `stock`, is one domain.
- A collection is spread by row: each row is placed by its `Id`.
- Except what an effect keeps in one transaction with something else. An effect that reads a collection whole, with `locks`, or reads a relation, keeps that collection in one domain. An effect that writes one row with a scalar keeps the collection with the scalar. An effect that makes a row with its first ties keeps the row's collection with the relation's. Each of these joins two names into one group, and a group is one domain, placed by its name.
- A replica is placed as any name, and every node reads it from its copy, which may be old, as a replica is.
- In a program that keeps organisations apart, an organisation is one domain with every row of it: its rows are placed by their organisation, a `locks` reads the rows of one organisation, and so are the effects that make one with its first rows.

The rows of a collection that nothing joins are placed one by one, by a hash of the row's `Id` and of each node's name, the node with the highest hash holding it (rendezvous hashing). A hot collection is spread over every node, and a node added moves only the rows it now wins. An `Id` made by `Id.new()` for a row of such a collection is drawn until it falls on the node that makes it, so the effect that makes a row runs where the row will be, and nothing moves after.

`skelpy place app.sky --nodes a,b,c` prints the plan: each group and its node, each collection spread by row, and why each name is where it is.

## Who runs what

An effect touches one domain: one row, one row with a scalar, or one group, any rows of it when the effect holds it whole (rule 1 of the [design limits](../design-limits.md)). The domain of a call follows from its arguments: `take(course)` touches `seats[course]`, so it runs on the node of `course`; and `put(move)`, which writes `squares[move.square]`, on the node of that square, since a part of an argument is known as it is, before the call runs: a field, a place of a tuple, and what an `Option` holds. A call that touches only rows it makes runs on the node it was called on.

A message is a crossing. The node that sends it keeps it in its outbox, as today; when its effect's domain is on another node, the node hands it there, and keeps it until the other node says it took it, or already had its key. A duplicate there appends nothing; a message held because an earlier one of the same intention has not been taken waits. A node hands another at most 64 messages at once, and the rest wait in its outbox in their order. A message whose effect is another node's is never run where it was sent, nor its `else` for that: a node that is asked to run one does not refuse it, and it waits. A key is used once by the program: sent again with other arguments, the message goes to its `else`, once, by the node that sent it when it sent both, and else by the node of its effect, which keeps the hash of what it took under each key; two messages with one key whose arguments place them on two nodes, sent by two nodes, are known as such by neither, and both run. A `forget` is sent to every node that took a copy, and `forgotten` is true when each has confirmed.

## The network

The operator gives the list: `SKELPY_NODES="a=https://one.example:8080,b=https://two.example:8080"`, the node's own name in `SKELPY_NODE`, and a key the nodes share in `SKELPY_CLUSTER_KEY`, which is a secret as any other. A node takes a message at `POST /cluster/accept`, signed with an HMAC, under the key, of the sending node's name, its time, a word used once, the route, and the hash of the body, all of it in the head of the request, so nothing is read of a body no node sent; a request not signed so, too far from the receiving node's clock, or with a word already taken, is refused, and says nothing of why. A message received twice is taken once, by its key, so a replay changes nothing. A node that does not answer is tried again, longer each time, and its messages wait in the sender's outbox, which a restart reloads. A node does not open a log that holds rows the plan places elsewhere: a list changed under a running cluster is a move, and moves are not this milestone.

## What a window reads

A person is the same at every node: a device's account is on the node its token's hash falls on, as a row is, and the others ask that node when the device comes to them; when it does not answer, the window waits and asks again, as when the connection drops, and is never another person. A window is on one node. Each node keeps a copy of the rows of the others, sent after each of their commits, and a window's flows read its node's own rows and the copy, node by node in the order of their names, so every node lists them alike: what is another node's may be a moment old, as a replica is. A call goes to the node of its domain, whose commit the window sees when its copy arrives. The copy says which opening of the log it is of, so the others take a node's copy whole when its log was put back from a backup. A node keeps the rows of every node of a collection as one list, and brings it to what they are by the rows that changed, so a window's reading costs what a commit changed and not the rows there are. A person's value in a copy keeps its mark, and enters the index of the node that keeps the copy, so `forget` clears it there and waits for the confirmation, as for a message.

## Domains of several rows

Status: built on main, not released yet, for C3 of the [foundation roadmap](../foundation-roadmap.md), from rule 1 as [decided for the new base](../design-limits.md#decided-for-the-new-base): the compiler (`crates/skelpy-core/src/check/domain.rs`), the world, which reads a domain's collections as its rows and puts back what a call wrote among the other domains' rows as an organisation's are (`crates/skelpy-runtime/src/world/tenant.rs`), the plan of the nodes, `map`, and `place` ([its case](../../conformance/cases/flows/command/domains)).

An order with its lines, a customer with their accounts: rows that are one thing to the person who writes the program, and that rule 1 kept apart, so that adding a line and changing the order's total was a chain of messages. A program says that rows of one record belong to a row of another, and the row with its rows is one domain: one log, one commit, one place, as an organisation is.

```sky fragment
record Order {
  id: Id
  total: Money[eur]
}

record Line of Order {
  id: Id
  product: Text
  price: Money[eur]
}

shared orders: List[Order] = []
shared lines: List[Line] = []

effect add_line(order: Id, product: Text, price: Money[eur]) locks orders[order] {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, product: product, price: price }
  if orders[order] is some(o) {
    orders[order] <- Order { id: order, total: o.total + price }
  }
}
```

**`record Line of Order` says it.** Each row of `Line` belongs to one row of `Order`, by a field the compiler adds, named after the record, `order: Id`, as a tenant adds its own. `Order` is kept in one collection, the domain's roots; `Line` in as many as the program likes. A domain is one root with the rows of it: a record of a record that is of another says the root, `record Line of Customer`, and keeps the order it is of as a field of its own, so a customer's domain is the customer with their orders and their lines. A record is not of itself, nor of the tenant's records, whose rows an organisation already holds together.

**`locks orders[order]` is an effect's domain.** It holds the row of its parameter and every row of it, and reads and writes them in one transaction: `lines` read in it are that order's lines, a `count`, a `sum`, or a `for` walks them, `lines[id]` is none for another order's, and a line it writes is the order's, which it fills. `orders[order]` is the root; another row of `orders` does not compile. What else it writes, a scalar, joins the domain's collection into a group, as a row with a scalar does.

**Rows of a domain are reached through it.** An effect reaches a line in the domain of its order; `lines[id]` in an effect of no domain does not compile, since nothing would hold the line's order with it, and no effect locks `lines` or `orders` whole, since each of their rows is on the node of its root: a replica reads every line, as it may be a moment old. A window reads them through flows, as any rows. An effect of no domain may call one in a domain, `add_line(order, 5)`: it holds that domain from its start, as the effect it calls does, and runs on the node of the order; inside, `lines` are that order's, and what the call wrote is put back among the others' lines when it ends, so what the effect around it writes is always the whole.

**A domain is made with its first rows.** An effect that makes a root, `orders[o] <- Order { ... }` with `let o = Id.new()`, writes rows of it in the same commit, each with a new `Id` and built in the effect, `Line { ..., order: o }`, the one place a program writes the field, as an organisation is made with its first members: `lines[id].order <- other` does not compile, nor a line written there that a pure built. The world holds the same when the call commits: a row written outside its domain names a root the call made, or the call fails with `forbidden`. A call in the domain of a root that is not there, never made or dropped, writes none of its rows, and fails with `unavailable`.

**Dropping the root drops its rows.** A root is dropped in its domain, `drop orders[order]` in an effect that locks it; making one is free. Its rows go in events `close` of the clock of at most 500 rows each, as an organisation's do, which follow the commit at once, before anything else runs: so a commit stays bounded (rule 18) however many lines the order had, nothing reads them in between, and a restart finds what a crash left and clears it. Every commit that takes a root away is followed so, however it took it. One event that names the root alone, expanded wherever the log is read, would keep the log from growing with the order, at the price of a format that every reader of the log, the windows, and the copies of the other nodes would have to expand: not done.

**Placement.** A domain is placed by its root's `Id`, as a row of a collection spread by row, and each row of it by the field of its root, so `add_line(order, ...)` runs on the node of the order, and its lines are there. `skelpy place` says each collection of a domain and its root. Inside an organisation, a domain is one of its parts, and placed with it.

**The queue.** A call in a domain holds its root's row alone, and the collections of the domain with an intent, so calls in other domains run together; an effect of no domain that calls one holds the same from its start.

## What is built, in order

1. The plan: the groups from the program, the hash, `skelpy place`; a message handed to the node of its domain over a network that delays, duplicates, drops, and reorders, in one process; two processes on one machine that hand each other a message over HTTP, signed, in CI. Built.
2. Calls routed to the node of their domain, and the copy of the other nodes' rows that windows read. Built.
3. A person known on every node, so a browser is one person at any node; `forget` and `forgotten` across nodes, with the copies; a node that does not answer in `skelpy test --simulate`; and a cluster of three processes in CI. Built: an account is on the node its token's hash falls on, and the windows of each node are shown to the others for `presence`.

Not in this milestone: moving domains when the list changes, a node that takes over a dead one's domains (replication and failover).
