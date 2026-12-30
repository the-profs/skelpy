# Updates without downtime

Status: built, on main and not released yet: the check, taking over, and the windows (the three steps below). For [roadmap](../roadmap.md) 6.1 (C3 in the [research](../research.md)). The choices below were made with the owner on 14 December 2026: a new version takes over from the running one between two processes, on the same address; the check refuses anything that would lose data; a window on a screen that changed is brought to the new one where it is; and one server comes first, the nodes of a cluster after.

## What happens today

A new version is a new program, or a new binary of it. To run it, the operator stops the server and starts the new one. The new one reads the log when it starts, and only then says what it cannot read: a record whose fields changed without a `migrate`, or one the program no longer has. By then the old server is gone, and the program is down until the operator starts the old one again. Some things it does not say at all: a stored name the program no longer declares is left in the log and read by nothing, so its rows are lost to the program without a word; a message waiting for an effect the program dropped is never delivered. Every window loses its socket, comes back to a page that may not be the program's any more, and keeps the views of the old version until it is reloaded.

## The check

`skelpy check app.sky --log shop.sky.log` reads the log, also while a server holds it, and says what the program would lose of it, each with its place and the fix. It changes nothing, and it is what a new version runs before it takes over. It refuses:

- A record whose fields changed without a `migrate`, or a record the log holds rows of that the program no longer declares, as opening the log refuses today, but not a record that the log holds no row of, as one only a pure makes; the mistake writes the step, with what each new field starts as left to say and the fields that go as the log's rows hold them, `migrate Order 1 -> 2 (price: Int) { total: ... }`. A first step that reads a field as another kind than the log holds, a row that does not hold what it reads, a step that stops on a row, and, in a log written before its header kept the fields of records, a row that is not a record of the program, are refused too.
- A stored name, a `shared`, a `replica`, or a relation's collection, that the log holds and the program neither declares nor names with `was`. A name dropped on purpose is said so in the program, `retired orders`, so the loss is written where it is reviewed; its history stays in the log, and nothing reads it.
- A message, a job of `after` or `every`, or an `else`, waiting in the log for an effect the program no longer has, or whose parameters are no longer the ones it was sent with.
- A write waiting for a connection the program no longer has, under its name or a `was`.

A program that only adds, or moves with `was`, passes. The check is the same one the server runs when it opens the log, so what passes the check opens.

## Taking over

A built server, or `skelpy dev` with `--take-over`, started on a log another server holds, takes over from it instead of stopping:

1. It reads the lock of the log, which says the process, its port, and its token, and runs the check against the log. A program that fails it stops here, says why, and the running server never knew it came.
2. It asks the old server, on a loopback port that server wrote in the lock with its token, to let go of the log. The old one serves on while the calls that asked another system wait for their answers and end, and asks nothing for a call that asked nothing yet; then it waits for the disk, closes the log, holds what comes, and says so. A call is run again with the answers of what it asked, which are in the memory of the server that asked: let go of before it ended, the new version would run it from its start, and send a payment twice. From before it lets go of the lock until the new one has it, the old one holds a second lock, which keeps every other process from the log: a command that came between the two took it, and neither server had it again.
3. The new one opens the log, as a server that starts does. If it cannot, it gives the log back, and the old one opens it again and goes on with what it held: a failed update leaves the old version running. So does a new version that is killed here: it asks every step on one connection, which the system closes with it, and the old one takes the log back when the connection closes before the last step.
4. Once the new one has the log, and has read all it is started with, the old one stops listening, and the new one listens on the same port. The old one sends what it held to the new one, closes its windows' sockets, saying that the server restarts, and ends. Each window connects again, to the new one.

A call a window made during the hand-over is answered by the new server: the window sends it again with its id, as it does after any lost connection, and a call that committed before is not run twice.

## The windows

A window says, when it connects, which version of the program and of the page it was drawn with. The version of the program is a hash of what decides what a window holds: its screens, flows, views, pures, records and migrations, and how its state starts; with the log and the window's person. A window of the same is brought up to date with a patch, also when the new version changed what an effect does. A window of another is sent its screen whole, with the new views and rows, and the values it had set there are put back, each where the new screen keeps one of its kind; a value the new screen does not keep is dropped. A window whose screen the new version no longer has, or no longer lets it open, goes to the first screen, as at an address that names no screen, and the address bar says so. A page whose runtime, stylesheets, or fonts changed is loaded again by the window itself, keeping in the browser's session the address and the values it had set, which it gives the new page.

## A program written while it runs

`skelpy dev` does the same in one process each time a file of its program changes ([reference](../reference.md#modules)): the new program is compiled and run through the check, the world that runs closes the log, and the new one opens it, or gives it back, under the lock this process holds all along. The sockets stay open: each window is asked to say again what it says when it connects, `again`, so it is brought to the new program by the same steps, and what it sent the program before and was not answered it sends again. The calls that wait for other systems are given to the new world with their answers, and run again there as they are when an answer comes: to wait for them, as a take-over does, would hold a save for as long as a model writes, and to leave them would ask a payment twice. A program with a mistake, or one the check refuses, is said in the terminal and in every window, `mistake`, and the one before goes on. The files are looked at by their size and the time they were written, five times a second: each system has its own way to be told of a change, a library that wraps them is a dependency larger than what it saves here, and asking a hundred files costs a tenth of a millisecond. A file written less than two and a half seconds before it was read is read again until it is older, since a file system may tell two writes apart by no less.

## Many nodes

A cluster is updated node by node, each node taken over by its new version as a server alone is: the other nodes keep what they send it, and send it again, and what it sent them is known by its key or its id. Two versions of a program then run side by side for a while, and what one sends the other must mean the same to both: nothing checks that yet, but that a message waits at the sender while the node it goes to has no effect of its name. A version that adds an effect, a field with a `migrate`, or a screen is safe; one that changes what an effect takes is run on every node before its windows are.

The nodes one server hosts, as the cores of a server alone ([the cores of a server](domains.md#the-cores-of-a-server)), are one process, and are taken over together: the old version lets go of the log of each, the new one opens them all, and only then is the old one done, so no two versions of the program run side by side in one server. When the new one cannot open one of them, the old one takes them all back.

## What is built, in order

1. The check: `skelpy check --log`, the rules above, `retired`, and the same check when a server opens its log. Built.
2. Taking over: the hand-over between two servers on one log and one port, and a failed update that leaves the old one running; checked by starting a server, a window, and a second version in CI. Built, with one change to the plan: the two do not listen side by side, since a port shared so would also let two programs share one by mistake. The old one stops listening once the new one has the log, and the new one listens at once after, so the port is free for about a millisecond, in which a new connection is refused and a window tries again; what reached the old one while it decided is sent on to the new one.
3. The windows: the version a window was drawn with, a screen brought to the new version where it is, and a page loaded again when its runtime changed; checked in three browsers. Built: `scripts/update.ts`.
