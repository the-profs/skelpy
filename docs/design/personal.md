# Personal data, provable

Status: built, released in 0.4.0, as [roadmap](../roadmap.md) 4.4 says: the key for each person, `forget`, `skelpy person`, purpose, the record of processing, and retention. What a condition tells, what the log keeps of a call, and what `declassify` lets out were made whole after 0.6.0, and are not released yet.

A program already says whose each personal value is, `personal note of owner: Text`, and the compiler follows the mark wherever the value goes, and what it decides. Purpose and retention are written in the same place, on the field, so they are checked where the data is and not in a policy beside the code.

## Purpose

```sky
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

effect answer(id: Id, reply: Text) for support {
  ...
}
```

- `purpose support "..."` declares a purpose, with the sentence the record of processing says for it. A purpose that no field is kept for does not compile, as an import that nothing uses does not.
- `for support` on a personal field says what it is kept for; `for support, billing` names more than one. A field that says no purpose may be used by anything, as before.
- A use of a field is reading it, `t.note`, writing it, `Ticket { note: x }` or `tickets[id].note <- x`, and showing it or sending it, a view or a message that lists it. An effect, a pure, a view, or a message that uses a field kept for a purpose says `for` one of its purposes, after its parameters or its name; one that does not, or says another, does not compile, and the error names the field and its purposes.
- Each declaration says its own purpose, so a pure that reads the field says it, and an effect that calls the pure says nothing for it: the use is the pure's. A screen reads a field through a view, whose purpose is its use.
- A purpose follows a value into a tuple, a map, a tag that holds it, an `Option`, and a `let`, and into the choice of what is sent: a service asked only when `p.note == "ill"` is told the note, and the call says a purpose the note is kept for.
- `forget`, `skelpy person`, a test, a migration, and an invariant are not uses: they are the person's rights, the program's checks, and the program kept as it is.
- A step of a `migrate` says which fields of the rows it reads were a person's, `personal note of owner: Text`, and is held to what an effect is: what it makes from one goes into a personal field of the same person. A value read from the log is marked as the program says it is, so a row a migration made is sealed, shown, and forgotten as any other.

## Retention

```sky
  personal note of owner: Text keep 2.years for support
```

- `keep 2.years` on a personal field says how long a value of it is kept after it is written. The server clears it when that time has passed: the value is forgotten, as `forget` forgets one, and a window that showed it shows what a forgotten value reads as ([what is forgotten](../reference.md#what-is-forgotten)): the empty value of its kind, or nothing.
- Clearing reaches every copy and backup at once, as `forget` does, without rewriting them: a value that is kept for a time is sealed with a key of its subject for the day it is to be cleared, kept beside the person's key, and the server deletes that key on that day. The log is not rewritten, and a copy of it cannot open the value afterwards.
- A field without `keep` is kept until `forget`.
- `log keep 2.years`, a line of the program, is the log's own retention: it removes from the archive the events older than that, and only those that hold nothing of a person's that still opens, so a person's events stay until their `forget` or their `keep` ([the archive](../spec/log.md#the-archive)).

## A person's value within another's

A field of one person may hold a record of another: `personal kept of owner: Note`, whose `Note` has a `personal text of author`. Each value stays its own person's, however far in it is.

- **A window receives each to whom it is.** The owner's window is sent `kept`, and in it `text` sealed unless the owner is the author too. A relation that a view shows `kept` to receives the note, and not its text. The same holds of a row in a list, in a tag, or in a shared value.
- **The log seals each with its own person's key,** one inside the other. A `forget` of the author clears the text in the owner's field, and the owner's field stays; one of the owner clears the field whole.
- **`skelpy map` says each way out,** `Note.text ... only the person author names, in Page.kept`, and so do its guarantees, the record of processing, `surface`, and `why`: a field goes where the value that holds it goes.
- **What an effect gives back to a gate** is sent to another system, which is no person's window, so it holds no record with a personal field ([personal-leak](../errors.md#personal-leak)).

## What a condition tells

A value says something of a person where it is shown, and as much where it decides. `if people[who] is some(p) and p.salary > 1000 { rich <- rich + 1 }` writes no salary, and whoever reads `rich` before and after learns one. So a condition on a personal value is followed as the value is: what a branch does tells what the condition read to whoever sees that it was done.

- **The person's own value decides anything.** The caller learns nothing of themselves that they did not know, so `if me.balance < price { reject "short" }` is free to refuse, to write, and to give a result. Only `tell` stays out, since it reaches a window by a road of its own. The compiler takes a value as the caller's when the program says so before it reads it: the row is `people[caller]`, or `allow t.owner == caller`, or `if t.owner != caller { reject ... }`, or `is some(p) and p.owner == caller`.
- **Someone else's value decides only what is that person's.** Under a condition on it a branch writes a personal field of the same person, or sends it on as theirs, and nothing else: no field others see, no result, no `reject`, no row made, moved, or dropped, no message to an effect that does any of these, no `forget` of another, and no write to a database. A model or a service it asks learns that it was asked, in a line of a value too, so the call says a purpose the value is kept for. A `for` over rows chosen by a personal value is a condition too, for how often it runs is a count.
- **What a called effect does counts as done here.** The compiler looks through the calls and the messages of a branch, to every depth, so a write put in an effect of its own is found.
- **What a pure computes is followed through its lines.** What a `var` holds is of everyone whose value was put in it, at any turn. A value changed under a condition tells the condition, and so do how many turns a loop does and what follows a `return`, a `break`, or a `?` under one, wherever it is, `let x = if t.note == "ill" { break } else { 1 }`. What a function gives is made from what it holds and from what chose it ([computing](computing.md#a-persons-data)).
- **A place is a person's as long as the row there is.** `let note = t.note`, then the row written whole with another owner, then `tickets[id].note <- note` would file one person's note as another's, and does not compile. An item of a loop is another row at each turn, so what is gathered of many is no one's until the program says whose, `if t.owner == who { notes = notes + [t.note] }`. A function reads the state when it is called, and not where it is made: one that reads a person's value in a collection is not called once rows of it were written whole, as `let read = |n: Int| ...` made before the write is not. It is made after the write, or what it gives is worked out before.

The mistake names the condition and the ways that are right: write a personal field of the same person; decide by what is not personal; publish a total with `declassify`; or let the person call the effect, whose own value then decides what it likes. A condition is not a thing to mark as harmless: a program that must tell others something of a person says so where it shows it, in a view for a purpose, and there `skelpy processing` lists it.

One thing still says something. An effect that stops on a mistake made from a person's value, `100 / p.level` of a level that is 0, answers its caller that it stopped, and the caller learns that one fact. The effects that read others' values are the operator's or the clock's in most programs, whose callers see them anyway ([limits](../limits.md#personal-data)).

## What the log keeps of a call

An event holds what a call wrote, and beside it what the call was given, what it gave back, and what other systems answered it. The state is rebuilt from the writes alone. The rest is there for `skelpy why`, for `skelpy person`, and for a call sent again by its id, which is answered as it was. None of it is worth keeping where a `forget` does not reach.

A value reaches a personal field in more ways than a name can be followed: through a `let`, a pure, another effect, a parameter of another name, a record, a list of forty people's rows. So the log does not ask which argument went where. It asks one thing of the call as it ran: **whose personal values did it newly write, send, give back, or take as declared, in it and in every effect it called?** They are the people of the call.

- A call that filed nothing of anyone's keeps its arguments as they are.
- A call that filed a person's keeps each argument, its result, and each answer sealed as that person's, as their fields are. `forget` deletes one key and all of it is gone, in the log, its archive, and each copy.
- A call that filed several people's seals them for all of those people together: the key is made from the key of each, so they open while every one of them is there, and a `forget` of any one clears them. An import of forty people is no longer explained by its arguments once one of the forty is forgotten; the rows of the other thirty-nine stay, since each row is its own person's.
- When one of the values is kept for a time, `keep 30.days`, what the call was given is kept no longer than the first of those days.
- A call answered again by its id is answered as it was. After a `forget` it is answered that it was done, with `forgotten` for what it gave: it is not run again, and says nothing of the person.

A message is an event to come, and the log keeps it as it is sent. What an effect files as a person's from what a message brought it is declared so where the message is taken, `file(who: Id, personal name of who: Text)`, and a program in which it is not does not compile; the value is then sealed in the message as in a field. The compiler follows the value for that through every `let`, pure, called effect, result, and answer of another system. The key of a message is a text the log must compare, so it is never a person's value: key it by an `Id`, `let attempt = Id.new()`. An `Id` says who and nothing of them, so it is not sealed.

A `forget` ends the calls of that person that wait, behind another or for another system: they answer `unavailable`, and bring nothing of the person back. A service that deletes a person is asked to once what was on its way to it is answered, so nothing sent before arrives after.

What it costs: a call that files nothing pays one look at each value it writes. One that files something pays a seal for each argument beside those of the fields it wrote.

## What declassify lets out

`declassify` turns a total of a collection's rows into a value that is no one's. It promises:

- that the total counts as many rows as the program says, five when it says none and never fewer than three;
- that no row makes more than half of it, so it is not one person's value with others as cover;
- that it differs from every earlier release of the same collection, whatever that one added up and on whatever line, by none of the rows or by as many as that. Releases are kept by the collection, and by what each adds up, so an edit of the program that moves a line, or two effects that release the same rows, forget nothing;
- that it does not pick a person out: the functions of the total, and of a `filter` or a `map` before it, read the row and the state, and no value the call brings, and test no `Id`, in it or in a pure it calls. `filter(|p| p.id == who)` does not compile, and neither does a weight for one row, `if p.id == who { 1000000 } else { 0 }`. What names one row is as an `Id` is: a part of one, `p.id.short()`, a text it is written in, `"{p.id}"`, the row whole compared with another, `q == p`, and whether a row is there under it, `bosses[p.id] is some` or `bosses[p.id]?`. What the row found says is the state's to say, as what the row itself holds is: `bosses[p.id] is some(b) and b.rate > 3` compiles;
- that a pure publishes no more than an effect does: what it adds up is a collection of the state, which each effect that calls it locks, what it is given is what the call brings, and nothing but an effect calls it, whose map says so;
- one release of a collection a minute, by the clock and not by the last event.

It does not promise that nobody learns anything. A program that writes a person's city as a literal, in a collection where one person lives in that city, asks a question of one row, and only the count of rows stops it. Someone who knows all the rows but one knows that one from the total, as from any total. A body that scales a row by what the row itself holds is taken as the program's meaning. A total of few rows, let out many times as rows come and go, says more than one of many rows let out once a day: how few is too few, and how often, are the program's to say, `declassify(total, 50)` and the effect's `allow`. It is a threshold and not a proof of differential privacy: no noise is added, so a total is exact.

## A log written before

Until 0.6.0 an event kept its arguments, its result, and its answers as they came, unless one was written by its own name into a personal field. A `forget` did not reach the others. A log of those versions is written again once, by the first server or command of this version that opens it to write:

- Each event is read and written as this version writes one. The people of an event are everyone whose personal value is in it. An event that already holds a value of someone forgotten has its arguments forgotten too. What the event wrote, its number, its time, and its place are the same, so the state is.
- Of an event whose collection was written whole, as 0.1 wrote it, everyone of the collection is one of its people: the event does not say which of them the call was for, and it is better to forget one more argument than one less.
- A message that waits is sealed as the program declares its effect now, and its hash made again. A key that held a person's text is changed for one that says nothing, the same wherever the log names it.
- The archive is written again with the rest, and its chain begun anew, since its links sealed the old bytes.

The log is written whole beside itself and takes its place in one step, as a copy put back does: a stop before the step leaves the old log, to be written again at the next opening, and a stop after it is finished then. It needs room on the disk for a second log while it runs. A log of 49,500 calls in 51 MB took 0.9 s. A log whose program holds nothing personal is not written again.

`skelpy check --log` says before that how many events hold such a call, and the server says after how many it sealed. The copies made before are not the server's to reach: they still hold what they held, so both say to make a new copy and delete the old ones.

## The record of processing

`skelpy processing <file.sky>` prints the record that article 30 of the GDPR asks of whoever holds personal data, from the program alone: for each purpose, its sentence; the personal fields kept for it and whose they are; who receives them, each view and to whom, each message and the effect it goes to, each database a value of them is written to; how long each is kept; and where, the program's log on its server, sealed with each person's key. The fields kept for no stated purpose are listed apart. `--json` prints it as data, and `skelpy map --diff` shows a change to purposes and retention as it shows one to who sees a field.
