# Personal data, provable

Status: built, released in 0.4.0, as [roadmap](../roadmap.md) 4.4 says: the key for each person, `forget`, `skelpy person`, purpose, the record of processing, and retention.

A program already says whose each personal value is, `personal note of owner: Text`, and the compiler follows the mark wherever the value goes. Purpose and retention are written in the same place, on the field, so they are checked where the data is and not in a policy beside the code.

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
- `forget`, `skelpy person`, a test, a migration, and an invariant are not uses: they are the person's rights, the program's checks, and the program kept as it is.

## Retention

```sky
  personal note of owner: Text keep 2.years for support
```

- `keep 2.years` on a personal field says how long a value of it is kept after it is written. The server clears it when that time has passed: the value is forgotten, as `forget` forgets one, and a window that showed it shows it forgotten.
- Clearing reaches every copy and backup at once, as `forget` does, without rewriting them: a value that is kept for a time is sealed with a key of its subject for the day it is to be cleared, kept beside the person's key, and the server deletes that key on that day. The log is not rewritten, and a copy of it cannot open the value afterwards.
- A field without `keep` is kept until `forget`.
- `log keep 2.years`, a line of the program, is the log's own retention: it removes from the archive the events older than that, and only those that hold nothing of a person's that still opens, so a person's events stay until their `forget` or their `keep` ([the archive](../spec/log.md#the-archive)).

## The record of processing

`skelpy processing <file.sky>` prints the record that article 30 of the GDPR asks of whoever holds personal data, from the program alone: for each purpose, its sentence; the personal fields kept for it and whose they are; who receives them, each view and to whom, each message and the effect it goes to, each database a value of them is written to; how long each is kept; and where, the program's log on its server, sealed with each person's key. The fields kept for no stated purpose are listed apart. `--json` prints it as data, and `skelpy map --diff` shows a change to purposes and retention as it shows one to who sees a field.
