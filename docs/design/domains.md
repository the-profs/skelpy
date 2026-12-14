# Many domains on many machines

Status: built, on main and not released yet: the plan, `skelpy place`, a message handed to the node of its domain, calls routed to the node of their domain, the copy of the other nodes' rows that windows read, a person known on every node, `forget` across nodes, and `skelpy test --simulate --nodes`, checked in one process over a network that loses, duplicates, reorders, restarts, and goes silent, between two processes over HTTP, and with three nodes and a browser (the three steps below). For [roadmap](../roadmap.md) 5.3. The choices below were made with the owner on 14 December 2026: the rows of a collection are spread over the machines by a hash of their `Id`, with what must stay together kept together; the operator gives the list of machines, and they talk over HTTPS, each message signed with a key of the cluster; and each machine keeps a copy of the rows of the others, which its windows read. The domains themselves, their delivery, and `forget` across logs are in the roadmap, and built for one process since 0.3.0: this is where each domain runs.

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

An effect touches one domain: one row, one row with a scalar, or one group (rule 1 of the [design limits](../design-limits.md)). The domain of a call follows from its arguments: `take(course)` touches `seats[course]`, so it runs on the node of `course`. A call that touches only rows it makes runs on the node it was called on.

A message is a crossing. The node that sends it keeps it in its outbox, as today; when its effect's domain is on another node, the node hands it there, and keeps it until the other node says it took it, or already had its key. A duplicate there appends nothing; a message held because an earlier one of the same intention has not been taken waits. A `forget` is sent to every node that took a copy, and `forgotten` is true when each has confirmed.

## The network

The operator gives the list: `SKELPY_NODES="a=https://one.example:8080,b=https://two.example:8080"`, the node's own name in `SKELPY_NODE`, and a key the nodes share in `SKELPY_CLUSTER_KEY`, which is a secret as any other. A node takes a message at `POST /cluster/accept`, signed with an HMAC, under the key, of the sending node's name, its time, a word used once, the route, and the body; a request not signed so, too far from the receiving node's clock, or with a word already taken, is refused, and says nothing of why. A message received twice is taken once, by its key, so a replay changes nothing. A node that does not answer is tried again, longer each time, and its messages wait in the sender's outbox, which a restart reloads. A node does not open a log that holds rows the plan places elsewhere: a list changed under a running cluster is a move, and moves are not this milestone.

## What a window reads

A person is the same at every node: a device's account is on the node its token's hash falls on, as a row is, and the others ask that node when the device comes to them; when it does not answer, the window waits and asks again, as when the connection drops, and is never another person. A window is on one node. Each node keeps a copy of the rows of the others, sent after each of their commits, and a window's flows read its node's own rows and the copy, node by node in the order of their names, so every node lists them alike: what is another node's may be a moment old, as a replica is. A call goes to the node of its domain, whose commit the window sees when its copy arrives. A person's value in a copy keeps its mark, and enters the index of the node that keeps the copy, so `forget` clears it there and waits for the confirmation, as for a message.

## What is built, in order

1. The plan: the groups from the program, the hash, `skelpy place`; a message handed to the node of its domain over a network that delays, duplicates, drops, and reorders, in one process; two processes on one machine that hand each other a message over HTTP, signed, in CI. Built.
2. Calls routed to the node of their domain, and the copy of the other nodes' rows that windows read. Built.
3. A person known on every node, so a browser is one person at any node; `forget` and `forgotten` across nodes, with the copies; a node that does not answer in `skelpy test --simulate`; and a cluster of three processes in CI. Built: an account is on the node its token's hash falls on, and the windows of each node are shown to the others for `presence`.

Not in this milestone: moving domains when the list changes, a node that takes over a dead one's domains (replication and failover).
