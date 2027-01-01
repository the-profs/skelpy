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

- **A `forget`.** It waits for no checkpoint and takes none away ([below](#a-forget-that-writes-nothing-again)): one that a thread is writing is of the state before the forget, with the person's values sealed in it, and a log opened from it reads them as `forgotten`, and then the forget, among the events after it.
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

Writing the file takes half as long again, 33 to 49 ms where it took 23 to 31. A server's checkpoints, and what is beside a full segment, are written by a thread nothing waits for. A command writes a checkpoint when its commit returns: that waits half as long again, so that the other logs of the disk, those of a server's other cores among them, wait for none of it. Pieces of 256 KiB make the commits wait no less and the file take twice as long; with pieces of 4 MiB the slowest commit took 4 ms.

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

Opening a log whose last segment has room reads its zeros too, about 10 ms more for a segment of 64 MiB. So does whatever else reads the last segment whole, as a copy does; and a server that starts reads the room a server before it left for the next segment, on the thread that makes room, to see that it holds nothing but zeros.

**A log looked at while it is written.** What only looks at a log holds no lock, and may read the last segment while a server writes a turn over its room: the first frames of the write not yet there, a later one whole, which reads as a write a crash cut, or, with the next write begun, as damage. A file that only grew never showed that. So what looks at a log reads it again, twice, before it says damage; what opens it to write holds its lock, so no one writes beside it, and reads it once.

**A segment the disk refuses to begin.** Beginning a segment in its room is several steps, the head, the name, the folder. When the disk refuses one of them, what `segments/` holds is not known to the store, and it takes no more until it is opened again, as after a write the disk refused: a server reads its log again and goes on with what the disk holds.

## A forget that writes nothing again

Found by [the comparison](../compare.md), step E4, while its load had one visit in ten end with the person asking to be forgotten, where it now has one in a hundred. A built server of `projects/booking` then answered 206 to 220 visits a second, where it answered about 2,000 with no forget, and each forget stopped it for 60 to 70 ms. What the thread of the world did in one was looked at with `strace` and `gdb`:

- It read the last segment whole, its 64 MiB of room with it, to write it again without the person's values, in the room made ahead, and a new room of 64 MiB was then written for the next segment.
- It wrote a checkpoint of the whole state, and took the others away.
- It waited for the checkpoint a thread was writing, most of the time it took once the two above were set aside.

None of it was needed. A person's value is sealed with their key wherever the log writes it, in an event, in a checkpoint, in the archive, and a value whose key is gone is read as `forgotten` by everything that reads a log. That was already all a forget did for the archive, for a log that removes its old events, and for every copy and backup, which no forget can write again; and it was already what a store held after a process stopped between a forget's event and its writing again, which opening never took up again. So a forget now does that everywhere: once its event is on the disk it deletes its people's keys, written over where they were, and writes nothing of the log again. A segment only grows, a full one is never written again, and a checkpoint is never taken away for what it holds.

What changes is what the files hold after a forget. The person's values were written over with `forgotten` in the segments not yet archived, and are now left there as they are left in the archive: bytes sealed with a key that no longer exists. They go when the log removes its old events, `log keep`, and a checkpoint goes when two newer ones are kept. What the program reads, what `skelpy person`, `why`, and `check --log` say, and what a copy put back holds are the same as before.

The same server, the same load, before and after by turns, 6 seconds each:

| One visit in ten ends with a forget | Before | After |
| --- | --- | --- |
| Visits a second, 32 guests at once | 206, 208 | 1,626, 1,470 |
| Visits a second, 128 guests at once | 220 | 1,885 |
| A forget, the median, 32 guests | 63 to 70 ms | 7.6 to 8.6 ms |
| A forget, 99 in 100, 32 guests | 199 to 207 ms | 15 to 17 ms |

A forget still changed the disk 19 times. Beside its event and its keys it wrote a file of the forgets begun twice, before and after, each time written whole, made durable, and renamed, and then the root, which named every person the log forgot. None of that was needed either. The event of a forget is on the disk before a key is deleted, and it says who is forgotten: a log opened after a stop between the two reads the event, finds the keys still there, and deletes them, as it deletes a key put back from a file kept from before ([the keys that are not there](../spec/log.md#the-keys-that-are-not-there)). So a forget is its event and its keys deleted, and nothing beside them: 4 changes of the disk, whatever the log and the state hold (`crates/skelpy-runtime/tests/archive.rs`), the event written and made durable as the event of any commit is, and the keys written over and made durable. The root says who the log forgot since when it is next sealed, before a segment goes to the archive. The file of forgets is gone, and one a build up to 0.6.0 left is removed when the log is opened to write.

A person of ten values, forgotten on a store that does nothing else, the two builds by turns: 1.8 to 2.1 ms before, and 0.6 to 0.9 ms after.

### What a forget costs the memory

Found by [the stores side by side](../compare.md#the-stores-side-by-side). Once a forget wrote nothing again, what it took was the memory: a person is taken out of the rows of the state, of the events not yet archived, of the messages and the calls that wait, and of the places that say where all of those are. A person of 10,000 notes, in a collection of 100,000, took 93 ms, on the thread of the state. Four things were in it, and none was needed.

- **A row was replaced, where it can be changed.** One rule says what is put in the place of a person's value (`forgetting`, in `crates/skelpy-core/src/value/personal.rs`), and a value is read once with it. What nothing else holds is changed in its own memory (`Value::change_all`). What something else holds too, as the thread that writes a checkpoint holds the state, is made again only down to the values that change, and shares the rest with what it was. A row was made again each time, with the path of the list down to it.
- **The rows of a collection are changed in one pass.** The rows a person's places name are found together, through the index of the list in the order of its keys, and then changed in one descent of its tree (`List::find_each`, `Tree::change`). When they are one row in twelve or more, every row is read instead, which costs less from there: reading a row that is not theirs takes a tenth of a microsecond, and finding one of theirs by its name about one. The indexes of the fields and of the orders a list was asked by, which every list a window shows sorted has, are carried for each row that changed, and no longer made again around it: a window that shows the collection costs a forget nothing more.
- **What the windows were shown is let go of first.** A window keeps the rows it was sent, to say later what changed of them, and so held the collection beside the state: every row of the person was copied to be changed. It is let go of before the person is cleared and worked out again after, so the collection is changed where it is.
- **The places in the log are left where they are.** A person's places in the events were taken out of the log's list one by one, 7 ms for 10,000 events. The list keeps them now, and says beside them the event of each person's last forget: a place at that event or before it is nobody's, for a checkpoint that writes the places and for a log that is kept (`LogMarks::holds`). They go when the archive takes their events, as every place does. That part takes 0.08 ms.

A person erased, by how many notes they wrote, each among ten times as many, with the tool of the comparison, the builds and SQLite by turns on 1 January 2027:

| Notes | Before | After | SQLite, and what then takes the bytes away |
| --- | ---: | ---: | ---: |
| 1,000 | 13 ms | 3.9 to 5.8 ms | 2.3 to 3.2 ms + 3.4 to 4.1 |
| 10,000 | 93 ms | 19 to 34 ms | 27 to 39 ms + 4 to 7 |
| 100,000 | 730 ms | 230 to 400 ms | 246 to 290 ms + 30 to 37 |

What is left is what memory costs. The values of a person are each in a row and in an event, apart from one another, and each is read where it lies: 2 to 5 µs for each, most of it waiting for memory that no cache holds. With 100,000 notes among a million the person holds one row in ten, so every row is read, and that is the whole of the time ([limits](../limits.md#the-store-beside-others)).

Two things `skelpy dev` says were wrong beside it, and are mended. What a change wrote over, which a patch says under `dev` as the value before, was kept from before the people of the commit were forgotten: it is cleared of them as all the world holds is, and is kept under `dev` alone. And a forget that another node asked for was said to the windows as the effect before it, with that effect's caller: what a clock event says to the windows is now said in one place (`World::note_clock_event`), for a forget as for a message that falls due.

## A message that stays in the log waits for no disk of its own

The same load found the other thing. A guest's request writes the booking and sends a message to the slot, `after 0.ms take(...) key attempt`, which takes the seats and sends one back to confirm. A message was delivered only once the commit that sent it was on the disk, so that nothing would be delivered that the log might not come to hold. The commits of a turn share one wait for the disk, but each message delivered after it was written and made durable alone: with 32 requests in a turn, one wait for the turn and 64 for its messages, and the server answered about 2,000 visits a second whatever it was asked.

That rule is for what leaves the log. A write to a database, and an effect that asks a model, a service, or a database, do something outside that a log cut short would not know of, so they go out once the commit that sent them is on the disk, as before. A message to an effect that asks nothing outside does nothing but commit to the same log, after the commit that sent it, and a log never holds the later of two events without the earlier: a write cut by a crash is cut at its last whole frame. So such a message does not wait:

- The messages a turn sent to effects of its log are delivered when the turn ends, round after round with nothing written, for as long as a round delivers one, and what they committed is written with the turn: one write, and one wait for the disk, for the turn, its messages, and theirs.
- What waited for the disk then goes out, and what it commits shares a wait in the same way.
- The messages of one intention are still delivered in their order, and a window is still told nothing, and a call answered nothing, before its turn is on the disk.
- A program whose messages send each other without end is written every 1,024 messages, as it goes.

So a kiln that fires twelve pots, each of which cools by a message and is then glazed by another, changes the disk twice, as one that fires two does: the write, and the wait for it (`crates/skelpy-runtime/tests/disk.rs`). And a turn the disk refuses writes nothing to a database and runs no effect that asks one (`crates/skelpy-runtime/tests/sqlite.rs`).

| Visits a second, no forget | A wait for each message | A wait for each round | With the turn |
| --- | --- | --- | --- |
| 32 guests at once | 2,015, 1,926 | 2,797, 2,736 | |
| 128 guests at once | 2,250, 2,279 | 3,606, 3,604 | |
| A booking, one guest alone, the median | | 0.74, 0.67 ms | 0.54, 0.60 ms |

The first two columns and the last two were measured in two sessions, each by turns. The disk of this machine makes a write durable in a tenth of a millisecond, so the waits saved count for little here once they are shared; on a disk that takes a millisecond or more, a booking waits once where it waited three times.

## What a write costs its thread

Found by the comparison of the stores, and done at the recheck of stage E. A commit of Skelpy's store cost its thread about nine times what an insert costs SQLite in the same process, and the recheck asked where that went.

**What was counted.** A world was written to as [the comparison](../compare.md#the-stores-side-by-side) writes its store, a call that makes a row of five fields, sixteen calls to a turn, under a counter of instructions, which says the same thing at every run where a clock does not. A commit took 71,300 instructions of the world's thread, where an insert of SQLite takes 8,300. No one place held much of it: the call was 52,900, of which the commit 27,200 and the statements of the effect 14,800, and the turn's write 16,400 for each commit. What was found was work done more than once.

**An event is written in one pass.** To write an event the world made a value of it, a record of its fields; walked that value for each person's value, to seal it, which copied what held one; walked the sealed value again for what finds the event, who called it and what it wrote; and then wrote its bytes. And the events of a turn were copied before any of that. Now the bytes of an event are written from the event as the log holds it, field after field in the order of their names: a person's value is sealed when the writing comes to it, with its own key and, inside it, another's with the other's; whose each sealed value is is kept as it is written, which is what finds the event; and nothing is copied. The bytes are those the value of the event has, and a test holds the two to each other, a nesting too deep refused by both alike. A checkpoint, a copy, and a log taken over still seal a value whole, since theirs is made for more than being written. The turn's write went from 16,400 instructions a commit to 7,500.

**A record's marks are asked once.** Whether a field is a person's was asked of the program for each field of each record a call wrote, sealed, or filed, by the record's name and the field's, eleven times a commit. The program now says the fields of a record that are a person's, once for the record, and a record that has none, as most have, is passed whole.

**A record of names the code writes keeps no name of its own.** An event, a patch, and the change of a row are records of names the code writes, and each made its names again to find the shape such records share. The shape is found by the names as they are written, and a name is made one a record holds only the first time.

**What a commit notes is read where it is.** The world copied the event it had just committed to note it in its marks, its messages, and its releases; it reads it in the log. The place of a row, the name of its collection and its `id` written out, was made before the row was looked through for a person's value, and is made now when it holds one.

| A commit, in instructions of the world's thread | Before | After |
| --- | --- | --- |
| the call | 52,900 | 45,200 |
| of which the commit | 27,200 | 21,100 |
| the turn's write, for each commit | 16,400 | 7,500 |
| all of it | 71,300 | 54,700 |

In time, the build before and this one were run one after the other three times on the same machine: with one writer that waits for each commit, 11,200 to 11,600 commits a second became 12,100 to 12,700, and with sixteen calls that share a wait, 42,300 to 51,200 became 48,200 to 55,000. A clock gains less than the counter, since what is left of a commit touches memory the counter does not time: a call takes 11 to 13 µs of its thread, and the write of a turn of sixteen 150 to 200 µs, about 100 of them the wait for the disk.

**What is left, and why.** A commit is still more than six times the instructions of an insert, and most of that is what it does that an insert does not. The effect is run by the evaluator, and its rule is asked before the call may wait and again when it runs: 8,800. The row is put in a list that every reader shares with the version before, and in its index by `id`, each a tree of which a path is made again: 6,400, which is what keeps a reader from ever waiting for a writer. The rows the call changed are found and said in the event with what they were and what they are, which is what `why` and a window read: 5,800. Each value of the event is looked through for a person's, which is what a `forget` finds them by: 2,700. The event's bytes are written with the names of its fields: 7,500. The rest is spread over what a call is: its arguments held to their kinds, what it writes counted against what a commit may write, its caller's session, and the version before let go of. The first of these is what [step J3](../foundation-roadmap.md) compiles. The others are the store's promises, and a smaller event is the bytes of a value made smaller, which the log, a checkpoint, and a window share ([limits](../limits.md#the-store-beside-others)).

## What a read of one event costs

Found by the comparison of the stores, and done at the recheck of stage E. A server reads one event by its number to answer again a call it has answered, when the event is no longer in its memory, and a program that takes the store alone reads its events so. It took about 4 µs with everything it reads in memory, where SQLite reads a row by its key in 2 to 3.

**What was counted.** The calls of the system, in a log of a million events: ten for each read. The index beside the segment was opened, asked its length, read twice, its first entry and the event's, and closed; the segment was opened, read twice, the length of the frame and then its bytes, and closed. An event of a full segment that is not yet archived cost an index opened and read more for each newer segment, to learn that the event is not there. Making the value of the event from its bytes took 11,700 instructions besides.

**A store keeps open the files it reads from.** Opening a file and closing it costs more than reading a frame from it. A store now keeps open the segment and the index of the segments it read an event from last, 32 of them at most, which is 2 GB of log, and a read of one of them opens nothing. A process has a few hundred files to give to everything it does, its windows too, so the number is small and fixed, and the segment asked for longest ago gives its place. Only the store that writes the log keeps them. It alone moves a segment into the archive, writes an index again, or writes again a segment of the archive that events are removed from, and it lets go of the files it has open before it does each, so what it reads is what the disk holds. What only looks at a log, as `why` and `person` do beside a server that writes it, opens what is there at each read, as before: the server may have moved or replaced the file since.

**One read of the index, one of the segment.** The index that is kept open says once how many events it holds and which is the first, so a read asks it one thing, the entry of the event, and reads with it the entry after, which says where the next event begins. The frame is then read in one read with the few bytes between the two, where it was read as a length and then as many bytes. A frame of 64 KiB or more, the last event of a segment, and an entry after that is not what it should be are read by the length as before. And a segment whose index said once where its events begin is passed over, for an event before them, without a look at its index.

| One event read by its number, a log of a million | Before | After |
| --- | --- | --- |
| calls of the system | 10 | 2 |
| half of the reads, µs | 3.8 to 4.0 | 1.8 to 2.2 |
| 99 in 100, µs | 6.6 to 8.5 | 2.7 to 4.4 |

The times are of the tool of the comparison, the build before and this one run one after the other three times, with SQLite after each: its row took 2.0 to 2.8 µs for half of the reads and 6.6 to 11.2 for 99 in 100. Where a system reads at a place of a file without moving it, which Unix and Windows do, one open file serves readers at once.

**What is left.** Two reads of the system, which alone take 0.8 to 1.0 µs on this machine, two fifths of the time, and the value made from the bytes, the rest: an event is a record of records, each field with its name, some 575 bytes for what a row of SQLite says in 190, and making it is some thirty-five pieces of memory asked for. Half of the reads are ahead of SQLite's in two runs of three and level in the third, and the slow ones ahead in each. An event of fewer bytes, which [the limits](../limits.md#the-store-beside-others) name first, makes both parts smaller, and is what is done next. Holding the index of a segment in memory would spare one of the two reads for 1.9 MB a segment as the index is written today, and the first read of a segment would wait for it to be read whole: it is weighed once an event is smaller, and not before.

## What still costs the world's thread

- **The wait for the disk.** The commits of a turn are written and made durable by the world's thread, 0.3 ms a turn here, and nothing runs meanwhile. It is the wait for the turn's own bytes now, and it is kept on that thread on purpose. A server was measured with its log on the disk and with its log in memory, where making it durable costs nothing: 90 windows that each wait for their answer, a thousand calls each, the best of two rounds.

  | Calls a second, a call that | The log on the disk | The log in memory |
  | --- | --- | --- |
  | writes a value | 43,500 | 53,800 |
  | makes a row | 36,900 | 46,600 |
  | computes, 2,000 turns of a loop, and writes | 15,900 | 16,000 |

  A thread that made the turns durable while the world ran the next ones could give no more than that: about a quarter more calls that only write, and nothing for calls that compute. It gives no call its answer sooner, since an answer is not sent before its turn is on the disk, nor is anything a later turn shows of it. The turns already share the wait: every call that came while one was made durable is of the next turn, which is written once, so the more a server is asked, the smaller the part of its time the disk takes. And it would cost what the log is surest of. The world would run on commits the disk has not taken, so a disk that refuses would be known a turn or more late, and each of those turns undone; and a write would begin before the one before it is durable, so it could no longer say that all before it was on the disk, only how far the log was durable when it began. It is not built. A disk that takes ten times as long to keep a write would make it worth measuring again.
- **A forget.** It ends the turn it is in, with a wait of its own, and waits a second time for its keys: 4 changes of the disk where a turn takes 2. It also costs each value of the person that the world holds in memory, 2 to 5 µs for each, on the thread of the world ([what a forget costs the memory](#what-a-forget-costs-the-memory)).
- **A commit that the disk keeps waiting.** A few times in 10,000 turns a commit waits 5 to 19 ms for the disk, and once in some runs the end of a turn takes 28 to 45 ms. Nothing the server does was found to cause those that no other write is near.
- **Taking the state.** What a checkpoint is of is taken in a moment, but the calls answered lately and the last times of the jobs of `every` are read for it, 1 to 3 ms with 200,000 rows, and the keys of 200,000 people are shared with the thread that seals it in 1 to 5 ms, the first time.
- **Moving to a checkpoint.** The events a world keeps in memory are moved to the front of their list when the ones before a checkpoint are let go of, 1 to 5 ms for 10,000 events once every thousand or more.
- **The keys that change while a checkpoint is written.** They are kept beside the shared map and put in it at the first change after: 3 ms for some tens of thousands of new people between two checkpoints.
