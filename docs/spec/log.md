# The log

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). Every build of Skelpy reads a log that another wrote, and writes one that another reads: what is here is the
bytes of the log in each of its forms, of its checkpoints, and of the keys kept beside it, and what each field of them
holds. What an event does to the state, when one is written, and when a message is sent are the
[reference](../reference.md)'s and the [design](../design/storage.md)'s; the values the log holds are written as [the
bytes of a value](values.md) says.

## Where a log is kept

A program `app.sky` keeps its log in `app.sky.log`, beside it, or a built server beside itself or in its folder of data,
in one of three forms: the store, a folder, which the Rust build makes a new log in and takes the others over into
([the store](#the-store)); a database of SQLite, which the first build made a new log in; or the file of 0.3, which
that build read and wrote in its own form until it was copied. A form is told by the file's first bytes: `SQLite format 3` and a byte 0 is SQLite, and
any other is the file. Beside the log are its keys, `app.sky.log.keys`, which a copy of the log does not take; the lock
of its one writer, `app.sky.log.lock`; and, while SQLite holds it open, `app.sky.log-wal` and `app.sky.log-shm`.

## A frame

A log is frames, each a value, which is always a record:

| Bytes | What |
| --- | --- |
| 4 | The length of the value's bytes, a `u32`. In a frame of a log, its highest bit is not of the length, so a value there has fewer than 2 GiB of bytes: it is set in the first frame of each write to a segment of [the store](#the-store), and nowhere else |
| the length | The bytes of the value, whose first byte is 7, a record |
| 4 | The sum, a `u32`: the CRC-32 of the salt, then the length and the value's bytes, as they are written |

Numbers are little-endian. The CRC-32 is the one of zlib and PNG: polynomial `0xEDB88320` reflected, started at
`0xFFFFFFFF`, and its last value inverted. The salt is the root's, below, as its 16 bytes: the root itself, the first
frame, is summed with no salt, and so is a checkpoint. Text a person typed can hold the bytes of a whole frame, but not
one that sums right without the salt, which no window ever sees: a frame found inside a damaged one is never taken for
the one that follows it. A frame whose first byte is not 7, whose value is not a record a log holds, or whose sum is
wrong, is not a frame. The root of a store and a checkpoint are kept beside the frames of the
segments, each a frame alone: their length is the whole `u32`. A record the log makes, a frame and what it says of an event, has its fields in the order of
their names, compared by their characters; a value of the program is written as it is. A field is read by its name,
wherever it is.

What a frame holds is told by the text of its field `k`:

| `k` | Frame |
| --- | --- |
| `skelpy-log` | The root: the first frame, and only the first |
| `account` | A person who came after the log was last written whole |
| `key` | A person's key, in a log of format 3, which kept them in itself |
| none | An event |

## The file

| Bytes | What |
| --- | --- |
| 4 | `SKL3`: the bytes `53 4B 4C 33` |
| 4 | How many events the log has committed, a `u32` |
| | The root, then each frame after it, in the order they were written |

A commit appends its frames, and then the number of events, in place, and the file is made durable before the commit is
answered. The commits of one turn are made durable together. A log written whole, as a `forget` does, is written to
`app.sky.log.tmp`, made durable, and renamed over the log, with a new salt: frames of the old file then never sum.

The file is read from its root, frame after frame. A frame that is cut short at the end is a write a crash cut, never
answered: it is not a commit, the file is cut before it, and the server says so in its log, `log: trimmed 13 bytes, lost
1 event`. The events lost are the frames cut, or, when more, how many the count says were committed and are not there. A
frame that is not one, after which another one is found, is damage: the log is not read, and nothing is cut. A root that
is not one is damage at the start.

A file that begins with `SKL2`, `53 4B 4C 32`, as an earlier build wrote it, has no count: its frames follow the magic.
One that begins with neither is values one after another, with neither length nor sum, the root first, as a build
before 0.1.0 wrote a log, and as a log is given whole in one value. Each is read, and one of a format before today's is written again in
today's.

## The root

| Field | What |
| --- | --- |
| `k` | `skelpy-log` |
| `salt` | The salt, as 32 small hex digits; empty in a log of format 2 |
| `sealed` | Whether a person's value was ever sealed in the log, `true` or `false`: when it is `true`, the store's file `keys` names the log ([the keys that are not there](#the-keys-that-are-not-there)). It is said before the first event that holds one. Absent in a log of a format before 6 |
| `format` | The log's format, an `int`. A build that reads a log of a format newer than it knows stops and says which version to open it with, and does not read it as a damaged one |
| `header` | The records of the program that wrote the last event, or the first of a new log, that the log may hold a row of: those that its shared values are made of, and those that its effects take. A log of a format before 6 has every record. Each is `{name, version, hash, fields}`: its name, its version, the hash of its migrations ([below](#the-hash-of-a-migration)), empty for a record with none, and its fields, each `name: Kind`, after `personal ` for a person's; one that takes kinds has their names too, `kinds`, a list, and its fields say them, `rows: List[T]`. A kind taken is known by its place: one of another name in the same place is the same |
| `kinds` | The kind of each name the program shares, by the name, in a log of format 6: the first 32 small hex digits of the SHA-256 of the kind as it is written, then, for each record and enum it reaches, in the order of their names, a line feed, the name, `: `, the names of the kinds it takes in `[` and `]`, `, ` between them, and a space when it takes any, and, of a record, its version, a space, and its fields, each its name, a space, and its kind, `, ` between them; of an enum, its tags, ` \| ` between them, each that holds values with their kinds after it, `(` and `)` around them and `, ` between them |
| `next` | The next identity to hand out, an `int` |
| `seq` | The number of the last event as the log was last written whole |
| `time` | The time of that event, in milliseconds since 1970 |
| `accounts` | Empty in a log of format 6, whose people of the devices are frames ([a person who came](#a-person-who-came)). In one before, the people of the devices, a record: each field is the SHA-256, as 64 small hex digits, of `skelpy-account`, a byte 0, and the device's token, and holds the person's `Id`. A log written before tokens were hashed holds tokens of 32 characters, which are hashed when it is read |
| `gates` | Each gate's identity, by its name |
| `events` | The events, when the log is given whole in one value, as a server gives it to the one that takes its place; empty in a log on disk |
| `every` | When a server first had each job of `every` that the log said nothing of, by the job's key, in milliseconds since 1970: it is first due a period, or a time of day, after. Absent in a log of a format before 6, where a job that no event says it ran is taken to have run when the clock last ran its effect |
| `forgotten` | The people the log had forgotten and not found again when the root was written, each as `[person, event]`: the 32 small hex digits of their `Id`, and the number of the event of their last forget, which is none after the root's `seq`. A root of a format before 6 names each by the digits alone, which is read as forgotten by the root's `seq`. A `forget` does not write the root: whom the log has forgotten since is said by its events ([the keys](#the-keys)) |
| `returned` | The people the log forgot and found again since, in the same form: the event is still that of their last forget, which no key of theirs from before outlives. Nobody is in both lists. A root of a format before 6 does not have it |
| `keys` | In a log of format 3, the people's keys by the hex of their `Id`; in no other |
| `snapshot` | In a log of 0.1, `none`. One that holds a value is a log compacted, which no command made, and is not read |
| `node` | The node of a cluster whose log it is, by its name, or `none`. A process that is no node of the cluster does not write to it |
| `archive` | `none`, or, in a store with an archive, `{records, link}`: how many records its chain held, and the link of the last, as 64 small hex digits, when the root was last written ([the archive](#the-archive)). A root of a format before 6 without an archive does not have it |

The root is written again when what it says changes: when segments are archived, when a server has a job of `every` for
the first time, which changes nothing else it says of the program, and before the first event
a program writes in a log whose root says another format, other records, other kinds, or no identity of one of its gates.
So no event is of a version the root does not say, and a program that only opens a log, as while a `migrate` is being
written, changes nothing of it. The build of 0.6.0 wrote it only for a `forget` and for a person who came: a log whose
events are at a version after the header's has its rows of that record held to the program's, as one whose header does not
say its fields.

A server opens a log, and `check --log` accepts it, when nothing it holds would be lost: each name an event or a
checkpoint holds is one the program shares, under the name it has now, or gives up with `retired`; and each value is of
the kind the program says. A name whose kind is the one `kinds` says is not read to know it; of one that changed, or of a
log that does not say, each value is held to its kind.

### The hash of a migration

A log is not opened by a program whose steps up to the version of its rows say something else than those that made them.
The `hash` of a record is `3:` and then a hash of each step, from the first, `.` between two: the first 16 small hex
digits of the SHA-256 of what the step says, as JSON. It says the fields the step gives something else than they had, each
name with its value, in the order of their names, so a step that says every field and one that says only what changed are
one, whatever order they say them in. A step whose body is not a record, as an `if` between two, is its whole value, after
a `~`; it can only be the last, and is not held to what the program says of it once another step comes after it, as it is
then written as a record. A log of a format before 6 holds `2:` and 32 bits of a hash of the text of every step, and one of
a version before 0.4 no `2:`; a program of the same version is held to it.

## An event

| Field | What |
| --- | --- |
| `seq` | Its number: 1 for the first event, and one more for each after it |
| `time` | When it was committed, in milliseconds since 1970: never before the event before it |
| `caller` | Who called, an `Id`: a person; the clock, whose sixteen bytes are 0; the operator, whose first byte is 1 and the others 0; or a gate, whose identity the root names |
| `name` | The effect called, or what the clock did: `keep`, a person's values cleared at the end of their day; `close`, the rows of an organisation taken away; `forget`, a person forgotten; `ack`, a message marked taken; `signout`, a person's devices signed out, on a cluster; and `sent`, a job handed to the node of its domain |
| `args` | Its arguments, a `list`, in the order of its parameters. A `secret` one is left out. When the call wrote, sent, or gave back something of a person's, in it or in an effect it called, or took a `personal` parameter, each of them is a value of the people of the call, below |
| `result` | What it gave back, a value of the people of the call when it has any |
| `reads` | The replicas it read that may be old, each `{name, seq}`: the name, and the event it read them as of |
| `writes` | What it changed: a record, each field a name of the state and how it changed, below |
| `schema` | In an event written before format 6, the version of each record when it was written, by its name: a row says its own since |
| `schedule` | What it sends, below, in order |
| `gate` | The key of a gate's call; or `cross`, a byte 0, and a message's key: then, for an event that runs the message, a byte 0, the event that sent it, a byte 0, and its place among what that event sent, for one that runs a message of another log, a byte 0 and the hash of its arguments too, by which one sent under the same key with others is told apart, and for an `ack`, nothing more |
| `declassify` | What `declassify` let out of a person's values, or none |
| `next` | The next identity to hand out after it, so that none is handed out twice after a restart; -1 in an event written before it was kept |
| `call` | The id the window gave the call, so that a call sent again after a restart is answered and not run again; absent when there is none |
| `answers` | What came back to an effect that asked a database, a model, or a service and then wrote, a list in the order asked of `{from, answer}`: the name of the secret, and the answer as the program read it, a value of the people of the call when it has any, and none for a call that was sent a person's data, whose answer the log holds only where the program wrote it under its person; absent when the effect asked nothing |

The people of a call are each person whose value it newly wrote, sent, or gave back, and each a `personal` parameter it was given names, over every effect it called. What the event keeps of the call is a [person's value](#a-persons-value) whose subject is that person, or the list of them when they are several, and which is kept until the first of the days those values are. The writes hold what a server reads again; these are for who asks why.

A field that holds nothing, `none`, an empty text, or an empty list or record, is left out, and one that is not there
holds nothing; but a `result` that is an empty list, which a call may give back, is written. A log written before format 6
has them all. A field a build does not know is kept, and read as nothing. Of two fields with one name, the first is the
one read.

### A write

A value of the state that is not a list, a map, or a set is written as `{before, after}`, the value before the event and
after it.
A collection whose rows each have an `id` is written as the rows that changed, `{k: "rows", rows}`: each is `{id,
before, after}`, with `before` none for a row made and `after` none for a row taken away: first each row changed or
taken away, in the order of the hex of their `id`, then each row made, in the order the collection holds them after the
event. A row patch is applied to the rows as they are, in its order, each found by its `id`, the first row of it: a row
changed keeps its place, a row taken away leaves the others in theirs, and a row made goes after the last, so the rows
are in the order they were in when the event was written, and a server started again holds the rows in the order it
held them, which a flow keeps for rows of one value, and `from end` and a `for` read. A write whose rows a patch would
not put in their order, as one that moves a row, puts a row with another `id` in another's place, makes a row before
others, or leaves two rows of one `id`, is written by its items, as below. A log an earlier build wrote put the rows made among the
others, in the order of the hex of their `id`, and they are read back in that order: the order they were made in is
not in it. A row put in
the place of another, as such a log may say, keeps its place.

Any other list, when what was before is a list too, is written as the items that changed, `{k: "items", at, before,
after}`: three lists of one length, one place for each part of the list that changed. `at` is where the part begins in the
list before the event, counted from 0, the parts in the order of their places and none next to another; `before` is the
list of the items that were there, and `after` the list of those that are there after the event, either of which may be
empty: an item put after the last of 3 is `at` 3, `before` `[]`, and `after` the item. The patch is applied to the list as
it is, from its last part to its first, so each place is still the one the list before had: the items of `before` leave
it, and those of `after` take their place in their order. So a list of texts, of numbers, or of records without an `id`,
and a collection one of whose writes a patch of rows does not say, as one that moves a row, costs in the log what
changed of it. A list that shares nothing with the one before, as one sorted another way, is one part from its first item
that changed to its last. Two writes of the same lists may say their parts differently, as one made by taking an item
away and one made again without it do: each gives the list after from the list before.

A map and a set are written, when what was before is a map or a set too, as the entries that changed, `{k: "entries",
keys, before, after}`: three lists of one length, the keys in their order, and in the place of each what it held before
and what it holds after, `some` of it, `some(true)` in a set, and none where it is not there, since an entry of a map may
hold none.

The first event the log holds of a name says the value it began from: one that writes rows, items, or entries has
`from` beside them, the value before the event, and one written whole has it as `before`. So what the log holds stays as it was when the
program gives the name another start, and is held to its kind when it gives it another kind. A log of a format before 6 has
no `from`, and its rows are applied to the start the program gives the name now.

### What an event sends

Each item of `schedule` is a record whose `op` says what it is:

| `op` | Fields |
| --- | --- |
| `after` | `name`, the effect; `args`; `at`, when it is due, in milliseconds since 1970; for one without a key, `job`, its place among those the event sends; and, for a message with a key, `key`, the effect and the key the program gave it, `name\|key`; `hash`, which tells two messages with one key apart, the SHA-256, as hex, of the bytes of the list of its arguments, each person's value in them written as a text, the HMAC-SHA-256, as hex, of the bytes of the value it holds, keyed with the 64 hex digits of the person's key, and, wherever in them they are, a person's among them, each `Time` written as an `int`, its milliseconds since 1970, and each `some` as what it holds, unless that is a `none` or a `some`, so that a message sent by a build before format 6 is known by its hash, or by that of its arguments with each `some` the program wrote then, which is tried when the first is not the one kept; `by`, which call sent it, the first 16 hex digits of the hash, made in the same way, of the name of its effect and the list of what the event keeps of its arguments; `from`, the log that sent it; `undo` and `undoArgs`, its `else`, or `settles`, `true`, when that is `nothing` and the message is done once it is refused; and `then` and `thenArgs`, its `then`, when it has one. A write to a database adds `db`, the connection, and `sql`, the statement. `tenant`, in a program with a tenant, is the organisation it runs in |
| `again` | `key` and `by`: a call that wrote something names a message sent before with the same arguments, which is not sent again, and is the last to have used the key. A call whose `by` is that of the last to use every key it names is that call made again, is answered as it was, and has no event |
| `ran` | `seq` and `ord`: this event ran, or handed to another node, the job of `after` without a key that the event `seq` sent as its `job` `ord` |
| `stop` | `name` and `args`: the jobs of `after` without a key, of that effect with those arguments, are not run |
| `then` | The `then` of a message the event took, as `after` with a key: `name\|` and the message's key |
| `forget` | `name` `forget`, `args` the person's `Id`, `at`, `key`, `hash`, `from`, and `node`, on a cluster, the node it is for: a forget sent to another log |
| `signout` | As `forget`, with `name` `signout`, and `args` the person's `Id`, the hash of the token of the device that stays, or none, and of the only one that goes, or none |
| `forgot` | `args`: the people the call forgot, each their `Id`. It sends nothing: it is what says who was forgotten, which the root says only when it is next written ([the keys](#the-keys)) |
| `every` | `job`: the key of the job of `every` this event of the clock ran: the effect, ` every `, and its period in milliseconds, or the effect, ` at `, the minute of the day, ` in `, and the zone; and, of the second job of a program with one key, and each after, ` #2` and so on. A log written before format 6 says it only of a job at a time of day |

An event of the clock written before format 6 does not say which job it ran: it ran those due of its effect with its arguments.

Each argument in `args`, `undoArgs`, and `thenArgs` that a `personal` parameter of its effect takes is that person's value, and so is each personal field of a record in them; one whose effect keeps what it takes for a time is kept until the end of that time after `at`.

A message is settled by the event that runs it, or an `ack`: its `gate` says the message's key. A message with a key and
other arguments than one before it of that key is a conflict, and settled under `~`, the hash, `:`, and the key.

### The times and the options of a log written before

A build before format 6 wrote a `Time` as an `int`, its milliseconds since 1970, and a log it wrote keeps them so: it is
not written again for them. What an `Option` holds it wrote as itself, `4`, where `some(4)` is written now, as well as
`some`. Each time it is read, an `int` is read as the `Time` it is where the program says one is, and a value that is
not `none`, `some`, or `forgotten`, as `some` of it where the program says an `Option` is:

- in the arguments of an event, and of what it sends, its `undoArgs` and `thenArgs` among them, by the kind of each
  parameter of the effect; and in `result`, by the kind of what the effect gives;
- in a value of the state, before and after, and in the rows of a collection, by the kind of the name;
- in a field of a record, by the kind the record says at the version of the value, which its type says, or else the
  `schema` of the event: the version the program declares, or an earlier one whose fields a step of a `migrate` says, as
  the first does of what it reads, or makes, as each does of what it writes;
- in what a list, an `Option`, a copy, or a person's value holds, by the kind of what it holds;
- and in a checkpoint, in `shared`, `pending`, and `outbox`, in the same way.

A value of a field of a version the program knows nothing of stays as it is, and so does each time the log itself says:
`time`, `at`, and the hours of `gateHours` are `int`s in every format.

### A person's value

A `personal` value is written as `locked`: whose it is, and its bytes sealed with that person's key, or their key for
the day it is cleared after. The seal is AES-256-GCM. The key is the SHA-256 of `skelpy personal value`, a byte 0, and
the 32 bytes of the person's key; the additional data is the text of the key's subject, below; and the sealed bytes are
the 12 bytes of the nonce, a new one for each value, the 16 bytes of the tag, and then the bytes of the value. A value of several people has the list of their `Id`s as its subject, in the order of their hex: its key is the SHA-256 of `skelpy people's value`, a byte 0, and the 64 hex digits of the key of each, in that order; the additional data is the text of each key's subject, joined with `+`; and it opens only while the key of every one is there, so a `forget` of any of them clears it. What
a person's value holds of another's, a row in a field of theirs, is written as `locked` within it first, so it opens only
with both keys, and a `forget` of either clears what is theirs. A value
written before its subject was known, whose subject is `none`, has no key, and is kept as it is. A value
whose key is gone, as `forget` deletes it, is read as `forgotten`. One whose key is there and which does not open is
damage, and the log is not read.

### A call kept as it was

A build before format 6 wrote what a call was given, gave back, and was answered as they came, but an argument that one
of its writes named. A log of an earlier format, when the program that opens it to write says something is personal or
the log has a key, is written again whole, once, in a store beside it that takes its place as [a copy put
back](#a-copy-put-back) does, with a salt and a chain of its own and a root of this format:

- the people of an event are the subjects of every value in it, and its `args`, its `result`, and each `answer` are
  written as theirs; an event that holds a value whose key is gone has them `forgotten`;
- what an event sends is written with the values its effect takes as personal, by the program that opens the log, as
  their person's, and the `hash` of its message made again;
- the key of a message that holds a text of a person's is written as the effect, `|x:`, and 32 random hex digits, the
  same in the `gate` of each event that says it;
- an event of the clock is given its `ran`, or a `stop`, for the jobs it ran.

A log no person's value is in stays as it was, and so does one that is only read.

## A person who came

`{k: "account", token, id, next}`: the hash of the device's token, the SHA-256 the root of an earlier format names it by,
the person's `Id`, and the next identity to hand out after it. A device that is a person's no more, signed out, is the
same frame with `id` none, in a log of format 6. A person who comes costs one frame, on the disk with the commits of the
turn they came in; a checkpoint holds those there are, and a reader takes each frame after it in order. In the store of a
format before 6 the root held them, and was written whole for each: a server writes a frame for each of them before it
first writes the root again.

## SQLite

The database holds the same frames, each with its sum and salt, in three tables:

```sql
CREATE TABLE root (id INTEGER PRIMARY KEY CHECK (id = 1), frame BLOB NOT NULL, committed INTEGER NOT NULL);
CREATE TABLE frames (n INTEGER PRIMARY KEY, frame BLOB NOT NULL, seq INTEGER);
CREATE INDEX frames_seq ON frames (seq);
CREATE TABLE checkpoints (n INTEGER PRIMARY KEY, seq INTEGER NOT NULL, frame BLOB NOT NULL);
```

`root` holds the root's frame and how many events were committed. `frames` holds every frame after it, numbered from 1
in the order they were written, with `seq`, the number of the event a frame holds, or null for a person who came. The
log in the form of the file is `SKL3`, the count, the root, and the frames in order. It is kept with `journal_mode` WAL,
`synchronous` FULL, so a commit that is answered is on disk, and `secure_delete` on, so what a `forget` clears is
overwritten and not left in a free page. The commits of one turn are one transaction. A `forget` changes the frames of
the events it cleared and the root in the transaction of its own commit, and empties the write-ahead log once it is on
disk. A log written whole into a new database leaves it with `journal_mode` DELETE, its write-ahead log in it, and one
file. A database of the first build of SQLite, whose `frames` has no `seq`, is given it, from each frame, when it is
opened.

## The store

A folder, `app.sky.log`. Numbers are little-endian, and a frame is a frame of the file, summed with the root's salt
unless said otherwise.

| File | Bytes |
| --- | --- |
| `root` | `SKR1`, `53 4B 52 31`, then the root, one frame summed with no salt. It is written whole to `root.tmp`, made durable, and renamed over `root` |
| `segments/<n>.seg` | `SKS2`, `53 4B 53 32`, then `n`, a `u64`, the number of its first frame, counting the frames after the root from 1, then frames. `<n>` is `n` in 16 digits. Frames are appended to the last segment until it holds 64 MiB, and the next is begun; the frames of one segment continue the last of the one before it. The file of the last segment may be longer than its frames, zeros after them ([the room of a segment](#the-room-of-a-segment)); no other is. One that begins `SKS1`, `53 4B 53 31`, is of a build that set no bit in the first frame of a write: it is read, and no frame is appended to it |
| `segments/ahead`, `segments/ahead.tmp` | The room of the next segment, which a server makes on Linux: zeros, as long as a full segment, under the second name while it is made. Neither is a segment, and neither is of a copy of the log |
| `segments/<n>.idx` | Of each segment but the last: for each event it holds, in order, its `seq` and the place of its frame in the segment, two `u64`s |
| `segments/<n>.find` | Of each segment but the last, its finder ([a finder](#a-finder)): what finds each event it holds without reading it |
| `checkpoints/<n>.ckp` | `SKC1`, `53 4B 43 31`, then `n`, the last frame it is of, and its last event, two `u64`s, then the checkpoint, one frame summed with no salt. It is written whole to `<n>.ckp.tmp`, made durable, and renamed; what a stop left under that name is no checkpoint, and the next one written takes it away. The last two are kept, and none is needed: a folder that is not there holds none. One that is taken away may end early for whoever holds it open, and is then one that does not read |
| `lock`, `holder`, `handing` | The lock of its one writer, who that is, and the lock a server holds while it gives the log to a new version ([the lock](#the-lock)) |
| `forgets` | Only in a store that a build up to 0.6.0 wrote: the forgets it had begun. Nothing reads it, and a server that opens the log deletes it |
| `keys` | Slots of 128 bytes. A slot that holds a key: a byte 1, the subject's bytes and zeros after them to 79 bytes, the key's 32 bytes, the `seq` of the first event it seals a value of, an `i64`, 4 bytes of zeros, and the CRC-32 of the 124 bytes before it. A slot whose subject is `log `, with the space, and the log's salt as its root says it, says that the file is that of the log's keys, its key being zeros and its `seq` the first event whose keys it holds; a file may be that of several logs. A slot that holds none is zeros. A key is written into a slot that holds none, or after the last, and deleted by writing its slot over with zeros, then made durable. A slot lies in one sector of the disk, so it holds a key whole or not at all; one cut short at the end holds none |
| `before/` | The log as it was before a changed program wrote in it ([the log before a change](#the-log-before-a-change)); not there when none did, or thirty days after |
| `restored/` | A copy put back in place of the log, whole, which a stop left there ([a copy put back](#a-copy-put-back)); not there in any other log |

A commit appends its frames to the last segment in one write and makes it durable; the commits of one turn share it.
The first frame of a write has the highest bit of its length set, and a write is begun only once the one before it is
durable: a frame with that bit says that every frame before it was on the disk when it was written. Opening reads the
root, the last checkpoint that reads, and the frames after it: a full segment whose frames all come before the
checkpoint is not read.

Where a frame of the last segment does not read, and nothing but zeros follows to the end of the file, the frames end
there: the zeros are the segment's room, however few are left of it. Otherwise what was written ends at the last byte
of the file that is not zero, or at the end of the file when fewer than 8 zeros end it, which what a crash left of a
frame may. When no frame after the one that does not read begins a write and reads, at any byte up to where what was
written ends, it is a write a crash cut, never answered: the segment is cut before it, room and all, and the server
says so in its log, `log: trimmed 13 bytes, lost 1 event`, the bytes being those that were written. A disk writes the
parts of one write in any order, so the frames of that write that follow may be whole, and they are cut with it.
When a frame that begins a write does read after it, the bytes that do not read were once on the disk: that is damage,
and the log is not read. So is a frame that does not read in any segment but the last. In a segment that begins `SKS1`
no frame says where a write begins, the bit, should one be set, says nothing, and no zeros follow the frames: there a
frame that does not read is a write a crash cut only when no frame at all reads after it, and one that its length says
is cut short, with a whole frame after it, is one whose length was changed.

What only looks at a log, without its lock, may read the last segment while a server writes over its room, and find
the first frames of a write not yet there and a later one whole. It reads the log again, twice, before it says
damage; what opens a log to write holds its lock, and reads it once.

What this cannot tell is damage to the last write alone, which reads as a write a crash cut, and a log whose last
frames became zeros, which reads as a shorter one: the first was so before, and of the second a build before said that
it trimmed them.

A new store is made in its folder under its lock, its root written last, so a folder is a store from the moment it holds
a `root`: one without it that holds nothing but what a stop left of a store begun is made again, and one that holds
anything else is refused. A segment is begun whole beside its place, its magic and its number, and moved there, or in
[the room made for it](#the-room-of-a-segment). When the disk refuses any step of that, what `segments/` holds is not
known: the log takes no more until it is opened again, as after a write it refused. The build
of 0.6.0 wrote both in place: a last segment of fewer than 12 bytes is one it had not begun, and the one before it is the
last; a store with a root at event 0 and no segment is given its first.

A write the disk refuses, as when it is full, is cut away again, so the segment ends at the last frame that was whole,
and so is one written that could not be made durable: the commit it was of is answered `unavailable`, and the log takes
no more until it is opened again, as a server does by itself ([a disk that refuses](../reference.md#the-log)). A `forget` writes no frame
again: once its event is on disk it deletes its people's keys ([the keys](#the-keys)), and what was sealed with them, in
the segments, in the checkpoints, and in the archive, is read as `forgotten` by every reader from then on. So a segment
only grows, and a full one is never written again. A build before this one wrote each segment that held an event a
`forget` cleared again, whole, with `forgotten` where the value was, and took the checkpoints away: a store it wrote is
read by the same rules. An index that is not there, or does not say where an event is, is made again from its segment.
A copy is
the root, the checkpoints, the segments, the last up to its last frame that reads, and the archive, whose chain it
holds and whose links a reader checks. A copy made while a server writes lists and reads `segments/` before the archive,
then the chain and the archive's files, each held to the length and hash the chain's last record of it says; the archive
it copied must end where the first segment it copied begins, a segment moved before its record copied into its archive.
A copy that a write cut across is made again.

It is made whole beside its place, to its name and `.copy`. A copy that is there is then renamed to its name and `.old`,
or, when it holds an event the new one does not, is of another log, or does not read, to its name and `.replaced`, or
`.replaced-2` and so on when that is there; the new one is renamed to its place, and `.old` is deleted.

### The room of a segment

A commit that makes its file longer waits for more than its own bytes
([what the disk costs](../design/disk.md#a-commit-that-waits-for-its-own-bytes)), so a server, on Linux, writes its
frames over bytes the disk already holds. A thread of its own makes `segments/ahead.tmp`, zeros, as long as a full
segment, a megabyte at a time, each made durable before the next, and renames it `ahead` once it is whole. The next
segment is begun in it: its magic and its number are written over the first 12 zeros and made durable, the file is
renamed to the segment's name, and the folder is made durable. What follows the last frame of such a segment is the
zeros not yet written over.

Room is made once the segments of `segments/` take a sixty-fourth of a segment together, a megabyte, or frames before
them were moved to the archive. The last segment and the room of the next then take two segments of disk, 128 MiB,
however few frames the log holds. When the disk refuses to make it, what was written of it is taken away, the next segment is begun without
it, and room is asked for again then. A last segment whose file ends where its frames do, as one a command wrote, is
left for the next when room is ready, though it is not full, unless it holds frames that take less than a sixty-fourth
of a segment. One that begins `SKS1` is left at the next write whatever it holds, with room ready or without. A segment
left with room it did not use is cut to its frames before the next is begun, so only the last segment is longer than
its frames. A file `ahead` that is
not as long as a segment, or holds anything but zeros after its first 12 bytes, where a stop may have left the head of
a segment, is taken away and made again; one beside a store that makes no room is left as it is. A copy of the log and
[the log before a change](#the-log-before-a-change) hold the last segment up to its last frame, and neither `ahead`
nor `ahead.tmp`.

### The log before a change

A program whose root would say another `format`, other `records`, or other kinds of the names the log holds than the
root there says writes frames that the program before does not read. Before the first of them, and before the root is
written again, the folder `before` is made: `root`, and each file of `segments`, `checkpoints`, and `archive`, as they
are, the last segment up to its last frame. A file never written again where it is, every one but the last segment, `chain`, and `kept`, is a second name of
the log's own where the system gives one, and a copy where it does not. It is made whole as `before.tmp`, made durable,
and renamed over the `before` that was there. It holds no `keys` and no `lock`, so it is a copy as any
other, which [a copy put back](#a-copy-put-back) takes. A log opened to be written thirty days after it was made
deletes it.

### A copy put back

A copy is made whole beside the log, `app.sky.log.restoring`, with an empty file `no-archive` when it holds no archive.
Its root says whom the copy forgot, as the copy's own root, last checkpoint, and events after say it, and whom the log
forgot since: each person the log ever forgot, found again or not, is said forgotten by the event of their last forget,
or by the copy's last event when that is earlier, unless the copy itself says a forget of theirs at that event or after.
So what the copy holds of someone forgotten after it was made reads as `forgotten`, whether or not they came back to
the log since, and a key from before their forget opens nothing of it. Of a log that does not read, what its root says
is taken. A copy in the first build's form is held to the same rule as it is taken over. The keys a forget of the log
left are deleted first, as when a log is opened
([the keys](#the-keys)). When the copy lacks an event of the log, is of
another log, or the log does not read, a file `aside` in it names the folder beside the log that the log's own parts are
kept in: `app.sky.log.replaced`, or `.replaced-2` and so on when that is there. It is then renamed to `restored` in the
log's folder, in one step: before it the log is as it was, and after it the log is the copy. `segments`, `checkpoints`,
`archive`, and `root` of `restored` each take the place of the log's own, which moves to the folder `aside` names, or is
deleted when there is no `aside`; the log's archive goes the same way when `no-archive` is there, the keys a copy in the
first build's form was sealed with as it was taken over go into `keys`, and `restored` is taken away. The keys stay the
log's, so what is kept aside is a copy without its keys, as every copy is. A stop
in between is finished by the next process that opens the log to write to it; what only looks at the log says that a copy
was being put back, and reads nothing. The build of 0.6.0 moved the log's own parts aside instead, each to its name and
`.old`: a log it left without its root or its segments is finished from the copy beside it, or, when that is gone, given
its own parts back.

### The logs of several nodes

A server that hosts several nodes, as one alone on several cores does
([where a domain is](protocols.md#where-a-domain-is)), keeps a store for each in a folder of the node's name inside its
own, `app.sky.log/core-1`, and is not a store itself: it has no `root` and no `segments`. A server alone on several
cores writes the file `cores` beside them, the count as digits and a new line, once its program is known to be placed on
many nodes and before the first store is made; one of a cluster of many that hosts several of its nodes writes no such
file. A folder inside is the log of a node when it holds a `root` or `segments` and its name is a
node's, letters, digits, and `-`, and not that of a file of a store, as `before` and `restored` are, which are in the
log of a server of one node too. So a node is not hosted with others under such a name, nor as `cores`, and what is
kept beside the log of a node, `core-1.restoring` and `core-1.replaced`, is the log of none.

A copy of them is a folder that holds a copy of each under its node's name, and `cores` as theirs says it. Copies put
back are each made whole beside its log, `app.sky.log/core-1.restoring`, before any takes its place as
[a copy put back](#a-copy-put-back) does, so what stops the making of one leaves every log as it was. When the copy of
any lacks an event of its log, is of another log, or the log does not read, every log that is there is kept, one with no
event too, and they are moved together to `app.sky.log.replaced` beside the server's folder, or `.replaced-2` and so on,
each under its node's name, with `cores` when theirs has one: a copy of the server as it was.

### A finder

What finds the events of a full segment without reading them, so `why` and `person` read of a long log only the events
they look up. `SKN1`, `53 4B 4E 31`, then `n`, the segment's first frame, and how many entries follow, two `u64`s; then,
for each stretch of 256 entries, the hash of its first, a `u64`; then the entries, each a hash and the `seq` of an event,
two `u64`s, in the order of the hashes and then of the events, each once. An event is found by the FNV-1a hash of 64
bits, offset basis `0xcbf29ce484222325` and prime `0x100000001b3`, of the bytes of: `c` and the hex of its `caller`; for
each name it writes, `w` and the name as the event holds it; of a name it writes whole, `W` and the name; `p` and the hex of each person whose value it holds, wherever in it; and of a name it
writes by its rows, for each row, `r`, the name, a byte 0, and the row's `id` as `why` writes it, or `W` and the name
when that `id` is sealed; and of a map or a set it writes by its entries, for each, `r`, the name, a byte 0, and its key as
a text shows it. Two things may have one hash: a reader holds each event it finds to what it looks for.

A finder is written beside the segment's index when the segment is full, of the events the store read as they were
written. A segment a server opened from a checkpoint inside it, which did not read the events before, has none until it
is archived, when it is made from the segment; a server gives one to each archived segment that has none, as one a
build before finders archived, a segment's bytes at each checkpoint. A finder that is not there, is of another segment,
or whose length is not what its count says, is not read, and its segment is read whole instead. A retention that removes
events leaves the finder as it is, its entries of the events removed found nowhere, and deletes it with a segment it
deletes; a `forget` changes no caller, name, or row, and leaves it as it is.

`why` and `person` open a store as a server does, from its last checkpoint, without its lock and writing nothing, the
archive's chain read whole and its links checked. Of the events before the checkpoint, they read those a finder names,
each alone where its segment's index says, and of a segment without one, as the last, each event; those after it are
read as a server reads them. A store whose checkpoint does not read is read whole, as `check --log` reads it.

A log in another form is taken over when it is opened: its frames, its checkpoints, and its keys are written to a store
in `app.sky.log.new`, which is then renamed into its place. The people who came after it was last written whole go into
its root, each device by the hash of its token, and the identity handed out next is past theirs. A log of a format before
today's is written again in today's, as the first build did once it had read one: with a salt of its own, without the
keys a log of format 3 kept in itself, each person's value sealed with their key, made when they have none, and none of
its checkpoints, which hold its values as they were; the old log is kept beside it as `app.sky.log.sqlite` or
`app.sky.log.file`, and its keys, now in the store, are deleted, so a `forget` clears a person from the old log too. The
key of a person whose forget the log holds is not taken. A store left half made, as when the process stopped, is made
again from the old log, which stays where it was until the store is whole; a store whole whose old log was set aside, or
old keys that were not yet deleted, are finished by the next process that opens the log.

## The archive

A store whose log grew past its checkpoints moves its old segments to `archive/`, where nothing appends to them. A
segment is archived once each of its frames comes before the oldest checkpoint kept, so a server that opens the log, from
either checkpoint, reads none of it; and once it is full, never the last. It is moved whole, `archive/<n>.seg` beside
`archive/<n>.idx` and its finder `archive/<n>.find`, the same bytes, made durable, and its record is appended to the chain. The chain is begun, its magic
written and made durable, when the archive is made; a chain of fewer than 4 bytes that are the start of its magic is one
a stop cut as it was begun, holds no record, and is begun again.

`archive/chain` is `SKA1`, `53 4B 41 31`, then records of 144 bytes, one for each archiving of a segment and one for each
time a retention removed events from it, in the order they were made:

| Bytes | What |
| --- | --- |
| 0 | `kind`: 1, a segment archived; 2, events removed from one |
| 1–7 | Zeros |
| 8 | `first`, the number of the segment's first frame, a `u64` |
| 16 | `frames`, how many frames it held when it was archived, a `u64`, at least 1: the next segment begins at `first + frames` |
| 24, 32 | The `seq` of its first and of its last event when it was archived, `u64`s; 0 when it held none |
| 40, 48 | The `time` of its first and of its last event when it was archived, `i64`s |
| 56 | `events`, how many events it held when it was archived, a `u64` |
| 64 | `kept`, how many it holds now, a `u64`: `events` in a record of kind 1, and no more than `events` in one of kind 2 |
| 72 | `bytes`, the length of its file now, a `u64`; 0 when every frame was removed, and the files are deleted |
| 80 | `hash`, the SHA-256 of its file now, 32 bytes; of no bytes when the files are deleted |
| 112 | `link`, the SHA-256 of the link of the record before, 32 zeros for the first, then bytes 0 to 111 of this record |

The link of the last record seals the archive: each record holds the hash of its segment and the link of the one before
it, so a segment changed, removed, or put back in another order, and a record changed or taken away, are told by the
links. The root holds the link of the last record and how many there were when it was last written, so a chain cut back
is told too: the records the root counts must be there, and the last of them have its link. A record after them is one
whose root a stop did not write, and is kept. A root of format 5 holds the anchor, and one of format 6 the anchor or `none`; one of format 4 holds none, and its
chain's records are all of them unsealed. A server that opens the log reads only the last record the root counts and
those after it, each held to the link of the one before; the rest of the chain is read, its links checked, when it first
asks of a segment. What looks at the log as evidence reads the chain whole. The segments of the records follow each other, the first at frame 1 and
each at the `first + frames` of the one before, the last segment of the archive followed by the first of `segments/`. A
segment whose file is in the archive with no record is one a stop moved before its record was written, and its record is
written when the log is next opened to be written; a file of no frame is damage. What a removal left half done is
finished from the records the root does not count, the only ones a stop can leave unfinished: a segment whose last
record says no bytes is deleted with its index, and one for which `pending/<n>.seg` is what the record seals takes its
place, its index deleted before and written after; any other file of `pending` is taken away. Every file of the archive
is written in its folder `pending`, made durable, and moved to its place, so what a stop left half written is found by
listing that folder alone, empty when nothing stopped, and opening costs nothing more as the archive grows. A log only looked at, by
`check --log`, `why`, `person`, `--at`, finishes the same in memory and writes nothing. A record of a segment whose file
is not there, while its `bytes` say one is, is damage.

A `forget` changes nothing of the archive, as it changes nothing of the segments: a person's values there are sealed
with their keys, which it deletes, so nothing of them is read. The chain holds as it was.

A program that says how long its log is kept, `log keep 2.years`, has the events of the archive that are older removed,
and only those that hold nothing of a person's that still opens: no sealed value whose key the log still holds. Once the
last event of an archived segment is older than that, the segment, held first to the length and hash its last record
says, is written again without those events, its frames other than events kept, to `pending/<n>.seg`, made durable and
moved over it, with its index; the record of kind 2 says what it holds now. A segment that changed in the archive is
damage, and is never sealed again. A segment from which every frame is removed is deleted with its index. Removing events breaks
the count of frames inside a segment, and nothing reads it there: the chain says where each segment begins. A
segment from which a retention removed nothing is not read again until what its kept events depend on changes: a key of
a value in them that still opened is deleted, the first end of a day of a value kept for a time in them passes, or a
`forget` names it; one from which it removed events is read once more. `archive/kept` notes it: `SKK1`, `53 4B 4B 31`,
then frames summed with no salt, each `{first, hash, subjects, until}`, the segment's first frame, the hex of the hash its
last record says, the subjects of those keys, and that end of a day or none; the last note of a segment stands while its
hash is the one its last record says. A note cut short at the end is cut away, and a note lost has its segment read
again: nothing of the log is read from it. When a server first runs a retention it holds each note to the keys, so a
forget a stop cut between its keys and its removal is finished, and when it opens a log whose forget a stop cut, it runs
one.

Such a program keeps a checkpoint in the archive too: when segments are archived, the oldest checkpoint kept is linked,
or copied where the system makes no link, to `archive/<n>.<time>.ckp`, `<time>` its `time` in 16 digits, as it is, and
stands after them, unless the newest the archive keeps is less than a day older, or less than a sixty-fourth of the time
the log is kept, when that is longer. A name `archive/<n>.ckp`, which the first archives wrote, says no time, which is read from it. The checkpoints of the archive that are older than the newest one
older than the time the log keeps are deleted. A log is read from the newest checkpoint that reads, of `checkpoints/` and
then of the archive, and the frames after it; from no checkpoint only when no event was ever removed. A checkpoint after
which events were removed is not read from, and the log of such a program whose checkpoints do not read is refused,
with what to do. The state at an instant is worked out from the newest checkpoint at or before it, and is refused when
events between were removed.

## A checkpoint

What a server works out from the events, at one event, so that opening a log reads the last checkpoint and the events
after it, and not every event. The store keeps it in `checkpoints` ([the store](#the-store)), and SQLite in its table
`checkpoints`: `n` the last frame it is of, `seq` the last event, and `frame` one frame, summed with no salt. A checkpoint is written when the commits it is of are on disk, in a
transaction of its own, when the log has grown by 1000 frames and as many bytes as the last checkpoint had, whichever
processes wrote them, but for its `marks`, which
are of the events since the archive and would space checkpoints further apart the further apart they are; the last two
are kept. A
log written whole takes them all away, and so does a `forget` in SQLite, since they hold what was cleared. A `forget` of
a store leaves them as they are: a person's values in a checkpoint are sealed with their keys, as in an event, so a log
opened from one taken before the `forget` reads them as `forgotten`, and then the `forget`, among the events after it. A
checkpoint that cannot be
read, or does not fit the log, is passed over, and the log is read whole: none is ever needed to be right.

Its value is `{k: "checkpoint", ...}`; a map is a list of pairs, each a list of its key, a text, and its value:

| Field | What |
| --- | --- |
| `format` | The format of the log it was written in, 6; a checkpoint of one before does not have it |
| `seq`, `time`, `next` | The last event's number and time, and the next identity to hand out |
| `events` | How many events come before it |
| `schema` | In a checkpoint of a format before 6, the version of each record its values are at, a map |
| `shared` | The value of each name of the state an event wrote, a map: one no event wrote is as the program starts it. A checkpoint of a format before 6 holds those too, and one of them that is `none`, 0, false, or empty is passed over when the program no longer has it |
| `accounts`, `gates` | The people of the devices, each device's `Id` by the hash of its token, and the gates' identities, as maps |
| `forgotten`, `returned` | The people forgotten, and those found again since, as the root's, by the events up to the checkpoint's |
| `pending` | The jobs of `after` without a key that wait, each `{name, args, at, owner, tenant}`: `owner` the hex of who sent it, or none |
| `outbox` | The messages not yet settled, each `{intent, ord, source, callerKey, from, name, args, key, elseName, elseArgs, at, hash, kind, thenName, thenArgs}`, with `db` and `sql` for a write, `settles`, `tenant`, and `node`: the event that sent it and its place among what it sent, the effect that sent it and its caller's hex, and `kind`, empty, `forget`, `exec`, or `then`. An ask to a service to delete a person has the `name` `<service>.forget` and a `key` that starts with `<service>.forget|`; a build up to 0.6.0 that opened the log again wrote its `name` as `<service>.exec`, and it is read by its key |
| `sent` | The messages sent and taken, a map by the name each key starts with ([the messages sent](#the-messages-sent)) |
| `crossHash` | Empty; in a checkpoint of a format before 6, the hash of the arguments of each key of a message, a map |
| `gateHours` | The keys of the gates' calls already run, of the time each gate keeps them, thirty days unless it says, by gate and by the hour each was taken in: each `{gate, start, keys}`, the gate's name, when the hour starts in milliseconds since the epoch, a multiple of 3600000, and the keys taken in it, each an `Id` of the first 16 bytes of the SHA-256 of what its sender keyed it with, `evt_1` of the key `evt_1` of the gate `stripe`; the hours in the order of the gates' names and of their starts, the keys of each in order. A reader takes each key as taken in its hour, and lets it go of once the whole hour is older than its gate keeps its keys |
| `gateKeys` | Empty; in a checkpoint of a format before 6, every key of a crossing taken, `cross\0...`, as its text. One written before `gateHours` holds here the keys of the gates' calls too, `<gate>\0<key>`, without their times; a reader takes each as taken at the checkpoint's time |
| `released` | What each delivery let go of, a map of lists of lists of texts |
| `deliveries` | Each message this log took from another, `{key, subjects}`, the people in its arguments by hex |
| `marks` | Where each person's values are in the events before it that the archive did not hold when it was written, `log:<seq>` and the rows under it, a map by the hex of the person: a `forget` clears them in the events a world holds, and every one on the disk by deleting the person's keys, and `archive/kept` says which of its segments a retention looks at again |
| `answered` | The event that answered each call by its key, a map, of the calls answered in the thirty days before it whose window has not said it heard the answer ([protocols](protocols.md#what-a-window-sends)); one before that, or heard, is let go of |
| `answeredHours` | The hours those calls were answered in, each a list of its start, a multiple of 3600000, and the `seq` of the first event that answered one in it, in order, so a reader lets an id go thirty days after it was answered, within the hour, and not thirty days after it read the checkpoint. Without it, as in a format before 6, each is taken as answered at the checkpoint's `time` |
| `everyLast` | When the clock last ran each job of `every`, by `job:` and its key, and each effect that no event says a job of, by `clock:` and its name, a map |

### The messages sent

What a log remembers of each key a message was sent with or taken by, for a year of 365 days from the end of the last hour
it was sent or taken in: in that time the same key with the same arguments is the same message, which is not sent again
and runs once, and with others it is a conflict; after it, the key is a new one. `sent` is a map by the name a key starts
with, what comes before its first `|`, or no text for a key without one; a conflict's key, `~<hash>:<key>`, is under the
name of the key it holds. Each value is `Bytes`, 37 for each key, in the order of the first 16:

| Bytes | What |
| --- | --- |
| 0 | The first 16 bytes of the SHA-256 of the rest of the key, from its first `\|` on, after `~<hash>:` in a conflict's |
| 16 | The first 8 bytes of the hash of the arguments it was sent with; 0 when it was only taken |
| 24 | The 8 bytes of the `by` of the call that used it last; 0 when none is known |
| 32 | The last hour it was sent or taken in, counted from 1970, a `u32` |
| 36 | The sum of 1 when it was sent from this log, 2 when it was taken, and 4 when the call that used it last is known |

A checkpoint of a format before 6 does not say when, and a reader takes each as of its `time`.

A checkpoint of 0.5.0 also holds `nextOrd`, the next place among the messages of each sender that this log took, which
is read as nothing: the order of an intention's messages is kept by the sender, which hands each once the one before it
was taken.

## The keys

`app.sky.log.keys` is a database of SQLite, readable by its owner only, with `journal_mode` DELETE, `synchronous` FULL,
and `secure_delete` on, so a key deleted is overwritten where it was and no journal keeps it:

```sql
CREATE TABLE keys (subject TEXT PRIMARY KEY, key TEXT NOT NULL);
CREATE TABLE forgets (subject TEXT PRIMARY KEY, seq INTEGER NOT NULL);
```

The keys of a store are its file `keys` ([the store](#the-store)), and work in the same way.

### The keys that are not there

A log without its keys reads as one whose people were all forgotten, and a server that went on with it would give each
who came back another key. So a log is not opened to write to it when its root says `sealed` and its file `keys` is not
there or does not name the log, as after a disk was lost or a copy was put back on another machine: what opens it says
so, makes no file, and changes nothing. A log of a format before 6, whose root does not say `sealed`, is not taken over
when an event of it holds a sealed value and its file of keys is not there or never held a slot. What only reads the log
reads those values as `forgotten`, and `check --log` says why.

The file comes back from where it was kept, or its keys are given up as lost: `skelpy forget lost-keys` writes the slot
that names the log, with the number of the event after the last, and each value sealed before reads as `forgotten` from
then on. A file kept from before some of the people came opens the log, and `check --log` says how many have a value
in it that no key opens and no `forget` cleared.

A file kept from before a `forget` holds the key that was deleted, and so does the file a stop left between the event of
a `forget` and the deleting of its keys. So whom a log has forgotten is read from it before anything of it is unsealed,
when it is opened, when it is only read, and when a copy is put back in its place. Of each person it ever forgot, a log
says the event of their last forget, and whether a value of theirs was written since: its root says it in `forgotten`
and `returned`, and so does its last checkpoint; each event after that which forgets, which
[sends](#what-an-event-sends) `forgot` or is named `forget` with a person's `Id`, says it by its own number; and an
event after a person's forget that holds a value sealed for them says they were found again. Of what those say of one
person the last event counts, in whatever order they are read, and of two that say the same event the person is found
again when either says so. A key of theirs that says an event from 1 up to that one is a key the `forget` left:
nothing is unsealed with it, and what opens the log to write to it, or puts a copy back, deletes it again. A key given
to them as they came back says a later event and stays. The log goes on saying the event of the forget however long
after, so a file of keys kept from before it opens nothing of theirs when it is put back.

A subject is the 32 small hex digits of a person's `Id`, or, for a value the program keeps for a time, those digits,
`@`, and the end of the day it is cleared after, in milliseconds since 1970. A key is 32 random bytes, as 64 small hex
digits. The keys a commit needs are written before the commit is made durable, so a commit is never on disk without
them. A `forget` is its event and nothing beside it: the event is made durable, then the keys of its people are deleted,
each for a day too. A crash between the two leaves a forget in the log whose keys are deleted when the log is opened.
The root is not written for a `forget`. It is written, with everyone forgotten since, before a segment next goes to the
archive, which a checkpoint brings, and when a log whose root says other than its events do is opened. At the
end of a day, the clock's `keep` clears the values kept until then, and their keys are deleted once its event is on disk.

A person forgotten who comes back is given a new key, while values sealed with the one deleted stay in the archive and in
copies under the same subject. So a key says the first event it seals: a value of an event before it, or of a checkpoint
of one, was sealed with a key that is gone, and is read as `forgotten`. A key is made for the event that a call would
be, and a call that commits nothing leaves its key with that number: it is after the person's last forget, whose event
the log says, so it is kept, whatever a checkpoint or a root written later names. A key a build before format 6 wrote
says 0, and no event is compared with it. It is deleted, as one a
`forget` left, when an event among those read forgets its person and no event after that one holds a value of theirs. In a
log a copy was put back in place of, a key may say an event after the last: it is taken to seal from the next, and is
written so when the log is opened. A server that shares one wait for the disk among the commits of a turn ends that turn
at a `forget`: the commits before it and its own are on disk and its keys deleted before anything is written after it.
No key is made for a day that ended: a value kept until then that is still held as an event is written, as the value
before in the event of the `keep`, is written as `forgotten`.

## The lock

A log has one writer. A store is held by the system's lock of its file `lock`, which the system lets go of when the
process that holds it ends, however it ends; beside it, `holder`, readable by its owner only, says who holds it, in JSON:
`pid`, the process that writes the log, and, for a server, `port`, where it listens, `token`, which its operator's route
takes on this machine, and `control`, the port of this machine alone on which it answers that route and gives the log to
a new version. Another process that wants the log reads `holder` and asks that server; a holder without a `port` opens the
log, or writes to it, and is waited for, ten seconds at most, and so is a server whose `control` answers no request: it
was killed, and the system has not let go of its lock yet. A process that only looks whether the log is held takes the
system's lock shared, a moment, and writes nothing.

A server that gives the log to a new version holds the system's lock of the file `handing` from before it lets go of
`lock` until the new version has it, or it has it again. Who takes `lock` while `handing` is held lets go of it at once
and waits, but the new version, which was given it: so no other process has the log between the two. When either of them
ends meanwhile, the system lets go of its lock, and the other goes on.

The first build kept the same JSON in `app.sky.log.lock`, made only if it was not there, readable by its owner only, and
took over a lock whose process was gone.

## The formats

| Format | What it added |
| --- | --- |
| 1 | The log of 0.1 and 0.2, whose root says no format |
| 2 | The people of the devices, the ids of calls, and the tokens hashed |
| 3 | The salt, which makes a frame sum right in its place only; the people's keys kept in the log, and their values as they are |
| 4 | Each person's value sealed with their key, which is kept apart, in the keys; a value kept for a time sealed with the key of its day |
| 5 | The archive of a store, sealed by its chain, which the root anchors |
| 6 | The numbers of the kinds besides `Int`, bytes 17 to 19 of [a value](values.md), and the kinds of time and of data, bytes 20 to 27, 31, and 32: a `Time`, a `Duration`, a `Date`, a `Zoned`, a `TimeOfDay`, a `Zone`, `Bytes`, a tuple, a map, and a set, whose earlier times are whole numbers ([how they are read](#the-times-and-the-options-of-a-log-written-before)); the people of the devices as frames; the kinds in the root; the first event a key seals; and what a checkpoint says of its format, of the hours calls were answered in, and of the messages sent; what a call was given, gave back, and was answered kept as the values of the people it wrote of, which a log written before is written again for ([how](#a-call-kept-as-it-was)); the job each event of the clock ran; the entries a write of a map or a set changed, and the items a write of a list changed; and an event without the versions of the records, nor what holds nothing. A build writes a log in it from the first event it writes there, and a build of an earlier format then refuses the log as newer |
