# Known limits

What Skelpy does not do yet, as of `main`. Each line was checked against the code or measured. The [roadmap](roadmap.md) says what is planned. The [changelog](../CHANGELOG.md) says what changed.

## One machine, one log

- All commits of a program go through one log, one after the other. A second machine is not part of a release. `skelpy copy` makes a file, not a replica.
- Commits that are ready at the same time share one `fsync`.

## Cost of a commit

Measured by `bench/commit.ts` and `bench/personal.ts`, which CI runs. The second one measures a commit and a `forget`.

- A scalar commit does not depend on the length of the log: about 0.02 ms at 200 events and at 6400.
- A commit with a `personal` field costs about 0.16 ms with 8000 rows. It was 51 ms with 4000 rows before the sealing, the row patch, and the marks looked only at the rows written.
- A write by index, `orders[id] <- row` or `orders[id].total <- ...`, finds its row by a place kept beside the list, so it does not read the other rows. A row at the end of 8000 costs 0.16 ms, where a scan took 1.5 ms. What stays linear is the copy of the list, which is a copy of pointers. A `drop` of a row that is there reads the whole list. A list of fewer than 32 rows is scanned.
- A `forget` clears a person where the index of marks says they are: the events that name them, the rows that hold them, and the messages that carry them. It reads neither the other events nor the other rows. With 8000 rows it takes 0.2 ms, where it took 50 ms. A log kept on disk is written again whole, which is what takes the time there, and a snapshot made by `compact` is read whole.
- `locks` on a collection reads every row of it.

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
- A number inside a row cannot be compared in a test without `if orders[id] is some(found)`. A missing row is `none`, and `none == 2` does not compare.

## Where it runs

- Bun 1.4.5 or later. CI pins 1.4.5 on Linux, Windows, and macOS.
- A person's account that survives a new device is not part of a release.
- The browser client is checked on Chromium only, by `scripts/browser.ts` on the stock example. `projects/booking/browser.ts` does the same for the booking project: two guests, a booking, a refusal, a cancellation, and a `forget`.
