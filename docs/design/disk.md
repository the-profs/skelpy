# What the disk costs

Status: built, on main and not released yet, step E3 of the [foundation roadmap](../foundation-roadmap.md). [What still costs](#what-still-costs-the-worlds-thread) says what the thread of a world still waits for, and why it does. The bytes of the log are in [its specification](../spec/log.md#the-store), and the figures are in [the limits](../limits.md#reading-the-log).

The roadmap said two things of this step: the log written through `io_uring` on Linux, and values read without copying their bytes. Both were measured before anything was built, and neither is where the time goes. What the measure found instead is what this step does: a log costs less to read, the thread of a world does not stop for the slow work of its log, what is large beside the log is written, taken away, and let go of a piece at a time, and a commit waits for its own bytes and not for what the file system writes of a file that became longer.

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

The 115 to 150 ms of the second row were not the checkpoint: they were what the next part takes away.

## Where the people's values are

A world keeps, for each person, the places of their values: a `forget` goes to those and reads nothing else. The places in the events of the log are among them, `log:<seq>` and the rows under it, and a checkpoint writes the ones in the events the archive does not hold, so a log opens without reading its events for them. They were kept as texts in a set for each person, in no order. Three things read every one of them, on the thread that runs the calls:

| With 200,000 events that each hold a person's value | Read every place |
| --- | --- |
| choosing those a checkpoint writes | 30 to 48 ms |
| copying them to the checkpoint the world moves to | 16 to 45 ms |
| letting go of those of a segment the archive took | 26 to 45 ms |

The places in the log are now kept apart from the others, twice. For each person they are a list in the order of the events, which is the order they are made in, so a new one goes at the end. And for the log as a whole they are a persistent tree in the same order, the event first; the two hold one text for a place. What each of the three costs is then what changed:

- **A checkpoint takes the tree as it is**, which copies nothing, as it takes the state. The thread that writes the checkpoint makes of it what the file says, the people in order and the places of each in order, the same bytes as before.
- **Moving to a checkpoint copies none.** The checkpoint a world stands on kept a copy of its places, to say again in the next one those of the events it no longer held. The tree holds them, so that copy is gone.
- **Letting go of a segment's places is cutting the tree** where the segment ends, and dropping the same events from the front of each person's list. When the people are fewer than the places to drop, the people are looked through; when they are more, as with 200,000 people of one value each, the part of the tree that goes says whose they are. A person with nothing left is let go of whole. A server does the cut at once and the lists [over the turns after](#what-is-done-a-piece-at-a-time).

Two more things were found by timing what was left, and neither was the disk's:

- **Waiting for a thread to end.** The world asked the thread that wrote a checkpoint for its answer by joining it. A thread that ends gives back to the allocator what it held, and the join waited for that: 18 to 27 ms after a large checkpoint. The thread now says its answer through a channel and then ends by itself.
- **Freeing.** Of the 20 ms that letting go of a segment's places took once nothing was read, 13 were freeing them. What the world lets go of, events or places, is freed by a thread.

The keys of the people are taken for a checkpoint too, since the thread seals with them. They were copied, each one, at every checkpoint. They are now shared: the world and the thread hold the same map, and what the world does with a key meanwhile, making it, changing it, or deleting it as a `forget` does, is said beside the map until the thread is done, and put in it then. A thread never sees a key change under it, 200,000 keys cost a checkpoint nothing, and a key deleted while a checkpoint is written costs that key.

A world of 200,000 rows and then 10,000 turns of 25 commits, 450,000 events that each hold a person's value, the build before and this one run in turn, four times each, on two occasions:

| The worst end of a turn | Before | Now |
| --- | --- | --- |
| the values of 500 people | 88 to 153 ms | 17 to 30 ms |
| the values of 200,000 people | 384 to 578 ms | 17 to 31 ms |

No turn ends in more than 100 ms, where up to six did. Opening the log takes the same as before: the places a checkpoint says are sorted once as they are read.

## What is done a piece at a time

The turns that still ended in 17 to 31 ms were timed, call by call of the system. None of them was a commit waiting for its own bytes. They were three large things, each done at once.

**A large file written beside the log.** A checkpoint of 200,000 rows is 30 to 80 MiB. It was written whole and then made durable, and a disk given that much to write makes the commits of the log beside it wait until it is done. A file is now written a megabyte at a time, each made durable before the next (`disk::write_file`): a checkpoint, the index and the finder of a full segment, a segment written again. Each piece is a change a test stops the log at, as the whole was.

**A checkpoint taken away.** The third checkpoint takes the first away. A file system gives back the room of a file when its name goes, all of it in one change, and the next commit waits behind that change. A checkpoint is now held open while it loses its name, and a thread of its own then makes the folder durable, so the name is gone on the disk, and the file shorter a megabyte at a time, each made durable (`disk::remove_in_pieces`): what took it away waits for its name to go and no longer. Whoever holds such a file open sees it end early, so only a checkpoint goes so, which is passed over when it does not read: the one the third replaces, those a forget takes away, one the archive kept and keeps no more, and what a stop left of one as it was written, which the next one written takes away. One that another name still holds, as the archive's does, is left whole. A segment is not passed over when it ends early: one written again, and one the archive deletes, give their room back at once, and so does the log before a change, thirty days after.

Both are done on Linux, where they were measured. Making a piece durable asks more of macOS and of Windows, everything the disk holds unwritten and not the file's own, and neither was measured: there a file is written whole and taken away at once, as before.

| A file of 32 MiB beside a log that commits | Commits over 5 ms | The slowest commit |
| --- | --- | --- |
| written whole | one for each file | 16 to 19 ms |
| written a megabyte at a time | none | 1 to 3 ms |
| the file before it taken away at once | one for each file | 9 to 14 ms |
| taken away a megabyte at a time | none | 2 to 5 ms |

Writing the file takes half as long again, 33 to 49 ms where it took 23 to 31. A server's checkpoints, and what is beside a full segment, are written by a thread nothing waits for. A forget writes its checkpoint and the segments it clears on the thread that runs the calls, and a command writes a checkpoint when its commit returns: those wait half as long again, so that the other logs of the disk, those of a server's other cores among them, wait for none of it. Pieces of 256 KiB make the commits wait no less and the file take twice as long; with pieces of 4 MiB the slowest commit took 4 ms.

**The places of a segment the archive took.** With the values of 200,000 people in the log, the turn that sent a segment to the archive took 25 to 29 ms more: 100,000 places dropped from the front of 100,000 lists. The tree is still cut at once, and from then on those places are nobody's: asking whether a person is anywhere, or which events hold their values, passes over them. The lists let go of theirs as the part of the tree that was cut is gone through at the end of each turn: a thousand places, a quarter of a millisecond, and as many more as the turn added, so a turn goes through no more than a thousand and its own work, and those left never grow. A segment taken before the places of the one before are all gone through joins them, and nothing is hurried; a server with no call to answer takes its turns until they all are; and what they were is freed by a thread then. A command has no turn after, and does it all when its commit returns. A thousand people or fewer, when they are fewer than those places, are looked through at once, as before.

The world of [the part before](#where-the-peoples-values-are), 450,000 events that each hold a person's value, the build before this part run eleven to fifteen times and this one thirteen to twenty-nine, the two in turn:

| Of 10,000 turns | Before | Now |
| --- | --- | --- |
| the values of 500 people: turns that end in more than 5 ms | 6 to 12 | 0 to 7 |
| and the worst end of a turn | 19 to 37 ms | 4 to 15 ms, and 22 to 41 ms in one run of five |
| the values of 200,000 people: turns that end in more than 5 ms | 11 to 19 | 1 to 7 |
| and the worst end of a turn | 19 to 57 ms | 5 to 27 ms, once 45 ms and once 173 ms |

`cargo run --release -p skelpy-runtime --example turn_ends` is the measure. A machine that is shared takes its cores away now and then, and a turn that ends meanwhile is slow whatever the program does: a thread of the measure that only sleeps says when it woke late, and a turn that ended then is left out and said apart. In 42 runs it left out two turns, of 5 and 6 ms.

The ends that still take 15 ms or more are one or two a run, and no longer at the same turns of each. The one that was timed call by call was the wait of the turn's commits for the disk, 18 ms while no other thread of the server wrote anything. [The part after this one](#a-commit-that-waits-for-its-own-bytes) timed every step of the end of a turn inside the world, and found that not all of them were.

## A commit that waits for its own bytes

**What a commit waited for.** A commit appended its frames to the last segment, which made the file longer, and a file system writes the new length of a file, and the room it took, in a journal of its own, with whatever else changed on the disk meanwhile: the commit waited for all of it. Measured apart from Skelpy, on the disk of the measures above, 16 KiB written at the end of a file and made durable take 0.15 to 0.2 ms, and 16 KiB written over a part of the file that is already there 0.05 ms; with other files written and taken away beside it, a megabyte at a time, 0.36 to 0.44 ms and 0.17 to 0.18 ms. Room that is only set aside for the file, and not written, costs as much as none: the file system still has to say that it now holds bytes.

**Room made ahead.** So the frames of a server are written over bytes the disk already holds ([the room of a segment](../spec/log.md#the-room-of-a-segment)). A thread of its own writes the next segment before it is needed: zeros, as long as a full segment, a megabyte at a time, each made durable before the next, as any large file beside the log is. That takes 60 to 90 ms, and nothing waits for it. A segment is begun in that file: its head written over the first zeros, the file given the segment's name. That is 0.3 to 0.7 ms on the world's thread, and the room of the segment after is then made. A segment that a `forget` writes again, when it is the last, is written in the room too, so the commits after a `forget` wait no longer than those before it. Room is made on Linux, where it was measured, and by a server: a command runs once and ends. A log whose segments take less than a megabyte, none of them moved to its archive, has none, since room is as long as a segment whatever the log holds: the last segment and the room of the next are 128 MiB of disk. When the disk refuses to make room, what was written of it is given back at once, the next segment is begun without it, as a command begins one, and room is asked for again then.

**Where the frames end.** A segment with room does not end where its frames do, and a reader has to find where. The bytes after the last frame are zeros, and no frame begins with four of them, so the frames end where nothing but zeros follows. What is harder is a write a crash cut. A log told one from damage by what followed: a frame that does not read, with nothing after it that reads, was cut by a crash, and with a frame after it that reads, was damaged, and the log is not opened. That held while every write made the file longer, since the disk kept nothing after a write that it had not kept of it. Written over room, the parts of one write reach the disk in any order: the first frame of a write may be lost and its third be there, whole.

**Each write says where it begins.** The first frame of a write has the highest bit of its length set, and the store begins a write only once the one before it is durable. So a frame with that bit says that every frame before it was on the disk when it was written. Where a frame does not read, the frames after it that have no such bit are of the same write, and were never answered; one that has it, and reads, says that the bytes that do not read were once on the disk, which is damage. The bit is of the sum of the frame, so it is not put on or taken off without the frame no longer reading, and it costs no byte. A count of the frames of a write, written before them, was the other way: it costs a frame for each write, and says nothing the bit does not.

Two things are not told. Damage to the last write alone reads as a write a crash cut, as it always did. And frames at the end of the log that became zeros read as a log that ends before them, where the log before said it trimmed them: nothing that follows the last write says it was there.

**The segments of a build before.** A segment written with this rule begins `SKS2`. One that begins `SKS1` has no bit on its frames, and is read by the rule it was written with; the first frame written after it begins a segment, so no segment holds frames of both. The `format` of the log is the same: its frames hold what they held.

**What else the measure found.** The ends of a turn were timed step by step inside the world, in runs of 10,000 turns, and two of the slow ones were not the disk's.

- *A wait for a thread that had nothing to give.* The index and the finder of a segment that became full are written by a thread of their own, some tens of milliseconds. The first checkpoint after it asked which segments were full, and that waited for the thread: 17 to 43 ms, at the same place in every run. Only what reads or moves that very segment waits for it now: archiving it, reading its index or its finder, a copy of the log, a `forget` that clears events, the next segment becoming full, and the store closing.
- *Two lists that grew by doubling.* The places and the finder's words of the frames of the last segment are kept in two lists, begun empty with each segment and made twice as long, 1 to 2.6 ms, three times a segment. A segment's lists begin as long as those of the segment before.

Of 10,000 turns, with the values of 500 people and of 200,000, the build before this part and this one run in turn, three times each:

| The end of a turn | Before | Now |
| --- | --- | --- |
| at the median | 0.42 to 0.52 ms | 0.29 to 0.35 ms |
| turns that end in more than 5 ms | 0 to 7 | 1 to 4 |
| the worst | 5 to 17 ms | 5 to 13 ms, once 28 ms |

The median is the wait for the disk, a third shorter. The rare long ends are as they were. Where each step was timed, they were waits of 5 to 19 ms of the commit itself, most of them while the thread of a checkpoint or the one that makes room wrote its megabytes to the same disk, and some with no write near them that was found; two longer ones, of 35 and 45 ms, came in runs where the timing did not say what they were.

Opening a log whose last segment has room reads its zeros too, about 10 ms more for a segment of 64 MiB. So does whatever else reads the last segment whole, as a copy and a `forget` that writes it again do; and a server that starts reads the room a server before it left for the next segment, on the thread that makes room, to see that it holds nothing but zeros.

**A log looked at while it is written.** What only looks at a log holds no lock, and may read the last segment while a server writes a turn over its room: the first frames of the write not yet there, a later one whole, which reads as a write a crash cut, or, with the next write begun, as damage. A file that only grew never showed that. So what looks at a log reads it again, twice, before it says damage; what opens it to write holds its lock, so no one writes beside it, and reads it once.

**A segment the disk refuses to begin.** Beginning a segment in its room is several steps, the head, the name, the folder. When the disk refuses one of them, what `segments/` holds is not known to the store, and it takes no more until it is opened again, as after a write the disk refused: a server reads its log again and goes on with what the disk holds.

## What still costs the world's thread

- **The wait for the disk.** The commits of a turn are written and made durable by the world's thread, 0.3 ms a turn here, and nothing runs meanwhile. It is the wait for the turn's own bytes now, and it is kept on that thread on purpose. A server was measured with its log on the disk and with its log in memory, where making it durable costs nothing: 90 windows that each wait for their answer, a thousand calls each, the best of two rounds.

  | Calls a second, a call that | The log on the disk | The log in memory |
  | --- | --- | --- |
  | writes a value | 43,500 | 53,800 |
  | makes a row | 36,900 | 46,600 |
  | computes, 2,000 turns of a loop, and writes | 15,900 | 16,000 |

  A thread that made the turns durable while the world ran the next ones could give no more than that: about a quarter more calls that only write, and nothing for calls that compute. It gives no call its answer sooner, since an answer is not sent before its turn is on the disk, nor is anything a later turn shows of it. The turns already share the wait: every call that came while one was made durable is of the next turn, which is written once, so the more a server is asked, the smaller the part of its time the disk takes. And it would cost what the log is surest of. The world would run on commits the disk has not taken, so a disk that refuses would be known a turn or more late, and each of those turns undone; and a write would begin before the one before it is durable, so it could no longer say that all before it was on the disk, only how far the log was durable when it began. It is not built. A disk that takes ten times as long to keep a write would make it worth measuring again.
- **A commit that the disk keeps waiting.** A few times in 10,000 turns a commit waits 5 to 19 ms for the disk, and once in some runs the end of a turn takes 28 to 45 ms. Nothing the server does was found to cause those that no other write is near.
- **Taking the state.** What a checkpoint is of is taken in a moment, but the calls answered lately and the last times of the jobs of `every` are read for it, 1 to 3 ms with 200,000 rows, and the keys of 200,000 people are shared with the thread that seals it in 1 to 5 ms, the first time.
- **Moving to a checkpoint.** The events a world keeps in memory are moved to the front of their list when the ones before a checkpoint are let go of, 1 to 5 ms for 10,000 events once every thousand or more.
- **The keys that change while a checkpoint is written.** They are kept beside the shared map and put in it at the first change after: 3 ms for some tens of thousands of new people between two checkpoints.
