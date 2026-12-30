# What the disk costs

Status: built in part, on main and not released yet, step E3 of the [foundation roadmap](../foundation-roadmap.md): what reading costs and what the world's thread is spared are built, and [what still costs](#what-still-costs-the-worlds-thread) says what is left of the step. The bytes of the log are in [its specification](../spec/log.md#the-store), and the figures are in [the limits](../limits.md#reading-the-log).

The roadmap said two things of this step: the log written through `io_uring` on Linux, and values read without copying their bytes. Both were measured before anything was built, and neither is where the time goes. What the measure found instead is what this step does: a log costs less to read, and the thread of a world does not stop for the slow work of its log.

## What was measured

**`io_uring`.** A commit is a `write` and an `fdatasync`. `io_uring` gives both to the kernel in one call, the sync linked after the write. Each was timed on the machine the benches run on, Linux 6.18, 600 commits each way, one after another and with 2 ms between two, as the turns of a server leave, and the median taken:

| A commit of | `write` and `fdatasync` | `io_uring`, the two linked |
| --- | --- | --- |
| 4 KiB, 2 ms apart | 0.32 ms | 0.38 ms |
| 32 KiB, 2 ms apart | 0.34 ms | 0.50 ms |
| 128 KiB, 2 ms apart | 0.54 ms | 0.67 ms |
| 4 KiB, one after another | 0.15 ms | 0.19 ms |
| 128 KiB, one after another | 0.23 ms | 0.38 ms |

It is not faster. The time of a commit is the time the device takes to say the bytes are kept, and the call it saves is a few millionths of a second of it. A log is one file appended to by one thread, a turn at a time: there are not many writes waiting at once for `io_uring` to take together. It also asks for code the compiler cannot check, which the workspace forbids outside the C interface, or for a library that holds it; and the default seccomp profile of Docker refuses its system calls, so a server in a container would not have it. The log is written with `write` and `fdatasync` on every system, and `io_uring` is set aside until a measure says otherwise.

**Bytes that are not copied.** A log of 32,000 events was opened under an instruction counter. Copying the bytes of the texts was 1.3% of it and checking that they are UTF-8 1.1%. A value that kept the bytes of the file instead would hold the whole file in memory for one text of it, and every text would be of two kinds. The rest of the time was the reading itself, which is below.

**Where the thread of a world waits.** A world was given 100,000 rows and then 4,000 turns of 25 commits each, and the end of each turn was timed, where the commits of the turn are written. The median was 0.3 ms, the wait for the disk. The worst were not the disk's:

| What happened at the end of the turn | Rows of plain values | Rows that hold a person's value |
| --- | --- | --- |
| the checkpoint that cost most | 190 to 250 ms | 700 to 920 ms |
| each of the two others | 60 to 140 ms | 340 to 720 ms |
| a segment became full | 36 to 48 ms | 38 to 40 ms |

A checkpoint is the state written whole, and it was written by the thread that runs the calls, when the commit that made it due returned: no call ran until it was on disk. It grows as the state does, so a larger state stopped for longer. The one that cost most for the plain rows also moved a full segment to the archive, 95 ms of reading it.

## What reading costs

Opening a log reads the last checkpoint and the frames after it, and a server that looks up an old event reads its frame. Four things made it cost more than the bytes are:

- **The lengths.** Every text, name, list, and record begins with a length of four bytes. Reading one was a call of a function each time, left so by the compiler: a tenth of the instructions of an open. What reads a few bytes is now always put where it is called.
- **The names of a record.** A record is written with the names of its fields, and each name was looked up among the names the thread knows, to share one copy of it. The rows of a collection are records of one shape, one after another: the reader now holds the shape of the last record it read at each depth, and a record whose type, count, and names are the same bytes takes that shape as it is, with no name looked up and no shape made.
- **A text.** Its bytes were copied out of the frame and then checked. They are checked where they are and copied once, into the text.
- **A list whose rows all change.** A checkpoint holds the people's values sealed, and opening one opens each. A list was given its opened rows one by one, each a path of the tree made again. When a row in four or more changes, of a list nothing was yet found in, as one just read is, the rows are put in a copy of the tree in place. A list of the state that was found in by a key, by a field, or in an order keeps what finds its rows, and is changed row by row as before.

What a reader takes of the stack was measured with it. A value nests up to 512 deep, and bytes from a window or a file may say so: what a level takes is what a thread must have. Putting the readers of a few bytes where they are called made a level a third larger, since the one function that read every kind of value held all of them. A value that holds values is now read by a reader of its own, the last thing the reader of a kind does, so nothing of that one is on the stack while the values inside are read:

| A value 512 deep, read | Before this step | Now |
| --- | --- | --- |
| lists | 238 KiB | 127 KiB |
| records | 349 KiB | 190 KiB |
| tuples | 333 KiB | 111 KiB |
| tags that hold values | 317 KiB | 143 KiB |

The test of it reads each kind of value that holds values, and the bytes that are no value but nest as deep, on a stack of 256 KiB, an eighth of the 2 MiB a thread has unless it asks for more. It says so only of an optimised build, which CI now runs it in.

Opening the same log of 32,000 events, before and after, the two builds run in turn on the same machine:

| The log | Instructions | Time |
| --- | --- | --- |
| rows of plain values | 387 M to 300 M, 22% fewer | 47 ms to 38 ms |
| rows that hold a person's value | 920 M to 652 M, 29% fewer | 139 ms to 85 ms |

## What the world's thread is spared

A server calls `World::log_off_world`, and four things are then done by threads of their own. A command and a test do not call it: for them each is done when the commit that made it due returns, as before, so what they read after a commit is on disk.

- **A checkpoint is of a state that is held, and not copied.** Collections are persistent since step E1: holding the state as it is at a commit costs nothing, and what a later commit changes is made beside what it does not. The world's thread takes the state and the people's keys as they are, and a thread seals the state and writes it. The world runs calls meanwhile, however large the state. One checkpoint is written at a time, and the next is due only once it is there. A thread that would seal a person's value with a key the log does not hold writes nothing: the world writes that checkpoint itself, as it makes the key and keeps it.
- **What archiving reads, the thread reads.** A segment goes to the archive with its index, its finder, and a record of its SHA-256. Making them reads 64 MiB. The thread that wrote the checkpoint reads the segments that checkpoint lets go of, and works out the record of each and, where they are not there yet, its index and its finder. It writes nothing beside a segment, which only the store does, so no two threads write one file. The world then writes what was missing, renames the files, and appends the records. The store counts the times it writes a segment again, and takes what was made ready only if it wrote none since: a record of a segment as it was before a `forget` is never put in the chain.
- **What is beside a full segment.** When a segment is full its index and its finder are written beside it. The finder is every event of the segment under what finds it, in order: 644,000 entries to sort for 135,000 events, 23 to 32 ms. The store now begins the next segment first and gives the two to a thread. Neither is needed for the log to be right, since one that is not there is made from its segment; what reads or changes them waits for the thread, so no one meets them half written.
- **The events a checkpoint stands for.** A world keeps in memory the events since a checkpoint at least 10,000 events old, and lets go of the ones before it when it moves to a newer one. Freeing them took up to 27 ms. A thread frees them.

Three things wait for a checkpoint that is being written, so that it is never there after something that should have removed it:

- **A `forget`.** It takes the checkpoints away, since they hold what it clears, and leaves one of the state after it. A checkpoint of before, still on its way, would come after: the `forget` waits for it first, and takes it away with the others. The world does not move to it meanwhile, which would let go of events the `forget` has still to write again, and would seal a root that says the person forgotten before the log holds the forget.
- **Letting go of the log**, to close it or to give it to a new version.
- **The end of the world.** A server that stops waits for its threads, so a checkpoint is whole or not there.

The same world and the same turns, with the threads and without, run in turn:

| The worst end of a turn | The world's thread does it | Threads do it |
| --- | --- | --- |
| 100,000 to 200,000 rows of plain values | 248 ms | 10 ms |
| the same rows, each with a person's value | 700 to 920 ms | 115 to 150 ms |

## What still costs the world's thread

- **Where the people's values are, read whole.** A world keeps, for each person, the places of their values, those in the events of the log among them, and a checkpoint writes the places in the events the archive does not hold. They are kept as texts in no order, so a checkpoint reads every one to choose them, moving to a newer checkpoint reads every one again, and so does letting go of those the archive took: the 115 to 150 ms above, with 200,000 events that each hold a person's value. They will be kept in the order of their events, which makes each of the three cost what changed. That is the next part of this step.
- **The wait for the disk.** The commits of a turn are written and made durable by the world's thread, 0.3 to 0.6 ms a turn, and nothing runs meanwhile. On one core that is an eighth of the thread under load; with the log on a disk that does not wait, a server on four cores answered 15% more calls. A turn will be made durable by a thread while the next one runs, with what it sends held until it is. That is the last part of this step.
- **Taking the state.** What a checkpoint is of is taken in a moment, but the calls answered lately and the last times of the jobs of `every` are read for it: up to 2 ms with 200,000 rows.
