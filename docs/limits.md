# Known limits

What Skelpy does not do yet, as of `main`. Each line was checked against the code or measured. The [roadmap](roadmap.md) says what is planned. The [changelog](../CHANGELOG.md) says what changed.

## One machine, one log

- All commits of a program go through one log, one after the other. A second machine is not part of a release. `skelpy copy` makes a file, not a replica.
- Commits that are ready at the same time share one `fsync`.

## Cost of a commit

Measured by `bench/commit.ts`, `bench/personal.ts`, `bench/fanout.ts`, and `bench/mine.ts`, which CI runs. The second one measures a commit, a drop, and a `forget`. The third measures a row update that reaches 300 windows. The fourth measures a commit that reaches 300 windows that each show another person's rows.

- A row update reaches 300 windows in about 1 ms, with 500 rows or with 8000. The patch is built once for the windows that see the same thing.

- A flow whose `where` holds `field == something` that depends on the caller, a parameter, or shared state, such as `flow mine(bookings) ... where id == caller`, finds its rows by that field and does not test the others. The index is built once for a list and serves every session. 300 people each watching their own row cost 10 ms a commit with 8000 rows and 13 ms with 32000, where they cost 1090 ms with 8000. Other conditions in the `where`, the `sort`, and the `limit` are applied to the rows found. A flow whose `where` has no such equality, or a collection of fewer than 64 rows, reads every row. The index goes from one list to the list that a write makes, with the places of the rows, so a row written, added, or dropped changes it and a commit does not build it again. A write that puts a row in the middle, or changes many rows, builds it again at the next read, which is one pass over the list.
- A scalar commit does not depend on the length of the log: about 0.02 ms at 200 events and at 6400.
- A commit with a `personal` field costs about 0.16 ms with 8000 rows. It was 51 ms with 4000 rows before the sealing, the row patch, and the marks looked only at the rows written.
- A write by index, `orders[id] <- row` or `orders[id].total <- ...`, a read `orders[id]`, and a `drop orders[id]` find their row by a place kept beside the list, so they do not read the other rows. A row at the end of 8000 costs 0.16 ms, where a scan took 1.5 ms. A drop and a new write of a row cost 0.2 ms at 8000 rows, where they took 5 ms. What stays linear is the copy of the list, which is a copy of pointers. A list of fewer than 32 rows is scanned. The places are built again after 64 rows have been dropped.
- A `forget` clears a person where the index of marks says they are: the events that name them, the rows that hold them, and the messages that carry them. It reads neither the other events nor the other rows. With 8000 rows it takes 0.2 ms, where it took 50 ms. A log kept on disk is written again whole, which is what takes the time there, and a snapshot made by `compact` is read whole.
- An effect that `locks` a collection holds it alone while it runs, so a fold over it reads every row and no other write to that collection runs meanwhile. That is what the lock is for. Use it for a total or a `declassify`, not for a write to one row.

## Reading the log

- A log is read in one pass, with each collection followed by id. 8000 events load in about 0.15 s, and 32000 in about 0.6 s. A row patch was applied to a copy of the whole collection before, and 8000 events took 6.9 s. `skelpy dev --at` reads the state at an instant the same way: 20 ms for 8000 events, where it took 4.9 s.

## Sizes

- A commit that writes more than 64 KiB is refused with `unavailable`. For a collection the count is the changed rows, not the collection.
- A `flow` shows at most 100 rows. `limit 101` does not compile.
- An effect that waits more than one second for the values it needs fails with `busy`. A caller that goes over its limit gets `quota`.

## Personal data

- `forget` clears this log. A copy made by `skelpy copy` is not rewritten.
- A copy on another log is deleted only after that log confirms. A node that never answers leaves `forgotten` false.
- `declassify` needs a fold over at least 5 rows.

## Crossings

- Delivery is at least once. The key and a hash of the arguments make the later effect run once. The same key with other arguments fails and runs `else`.
- An effect that reads or writes two rows does not compile. That is a rule of the language: one row is one transaction.

## The language

- An effect calls a `pure` only when the pure depends on its arguments alone, and the pures it calls do too. A pure that reads shared state would read what the effect has not locked, so the effect reads it and passes it in. A test calls any pure.
- An `input` has no label of its own. `placeholder` says what to type while it is empty, and a `text` above it names it once it holds text. `hint` is the message that `check` shows.
- The kinds of a program are checked when it loads, as far as the program fixes them. What it does not fix stays open: a collection that nothing writes a record into and no `flow` shows, a `query` result, `history`, `presence`, a `migrate` body, a `message` argument, the type after `->` on an effect. The reference lists them.
- A field of a row that may be missing, `orders[id].total`, is read as the field. When the row is not there, `orders[id].total == 2` fails with a message that says to test `is some` first, and `orders[id].total + 1` fails with `unavailable`. The compiler does not see that, because a row that is there is the usual case and the guide writes it so. `orders[id] is some(held) and ...` is the form that cannot fail.

## Where it runs

- Bun 1.4.5 or later. CI pins 1.4.5 on Linux, Windows, and macOS.
- A person's account that survives a new device is not part of a release.
- The browser client is checked on Chromium only, by `scripts/browser.ts` on the stock example. `projects/booking/browser.ts` does the same for the booking project: two guests, a booking, a refusal, a cancellation, and a `forget`.
