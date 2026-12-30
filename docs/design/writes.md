# What a write costs

Status: built, on main and not released yet, step E1 of the [foundation roadmap](../foundation-roadmap.md). What an event holds of a write is in [the specification of the log](../spec/log.md#a-write), and the figures are in [the limits](../limits.md#cost-of-a-commit).

A program writes its state in one way, `name <- value`, and the value is most often the one there with something changed: `tides <- tides + [said]`, `labels <- labels.with(3, "basil")`, `seen <- seen.with(n)`, `heaps[7] <- 2`. A list, a map, and a set are persistent since step B6: the value after shares with the value before every part the change did not touch, so making it costs the way down to what changed, and nothing is copied whole.

That was half of it. A server does four things with a value a call writes: it measures it, it seals what is a person's in it, it says in the log what changed, and it brings on what it keeps beside the state, the places of the people's values among them. Each of them read the whole value at some write. This step makes each cost what the write changed.

## What was read whole

Measured with `skelpy bench` on the build before this step, a call that writes one thing among many, by a write of the whole:

| The call | With 10 | With 100,000 |
| --- | --- | --- |
| `stones <- stones + [stone]`, a row after those of a collection | 5.0 µs | 15 ms |
| `labels <- labels + [name]`, a text after those of a list | 4.7 µs | refused from 10,000 on |
| `seen <- seen.with(n)`, a member of a set | 4.3 µs | 535 µs |
| `heaps[heap] <- n`, an entry of a map | 3.7 µs | 1.2 ms |

Three things were behind them.

- **The measure.** A value a call writes is at most 16 MiB, and the server asked how large it was by reading all of it. For a map and a set that was the whole of the cost.
- **The seal and the patch.** `stones[id] <- stone` says which row it writes, so its row alone was sealed and written to the log. `stones <- stones + [stone]` says the whole list: every row was looked at for a person's value, and the two lists were compared row by row to find the one that came.
- **The log.** A list whose rows have no `id`, texts, numbers, or records without one, was written to the log whole, as it was before and as it is after. A list of 1,000 labels put 28,000 bytes in the log for one label more, and at 10,000 the event was larger than a commit may be: such a list could not grow past what one commit writes.

## What a write changed is what two values do not share

The value written and the value there are two trees, and what the change did not touch is the same part in both: not an equal one, the same one. Walking the two together and leaving out every part that is the same finds the rows that changed in the time of the rows that changed, a few steps for each, however many rows there are.

- **Nothing is asked of the program.** It does not say which rows it changed, and there is no faster way to write that it has to know. `rows + [row]`, `rows.with(3, row)`, `rows.skip(1)`, `rows.slice(0, i) + rows.skip(i + 1)`: the server finds the same thing in each, because each is made from the list there.
- **Nothing is added to a value.** A list does not carry what changed in it since some other list. It is found when it is asked, from the two lists, so a value costs the same to hold and to pass on as before.
- **The same, and not equal.** To tell whether two rows are equal reads them both to the end. To tell whether they are the same reads nothing. A row that is the same is left, and a row that is not is one the write may have changed: it is then compared, and a row made again with what it held writes nothing. A number and a short text are compared as they are, a few bytes each.
- **A write by a key and a write of the whole are one rule.** `stones[id] <- stone` says its row, and a write of the whole has it found. After that there is one way: those rows are sealed, those rows are written to the log, those rows are marked.
- **The list a write leaves has the indexes of the list there.** A row of a collection is found by its id through an index, and a page reads rows by what a field holds and in an order through others. A list carries them to the list made from it by a row put in, replaced, or taken away. A part of a list joined to another part carries none, and neither does a list made before the index was, as the list a write is made from is the first time: a row put after the others then left a list with no index, and the next write made the index again from every row to find its own. So a list written is kept as the list there with the rows the write changed, when those are no more than one in sixteen, which has every index of that one; past that, an index costs less to make again when it is asked for.
- **A list is followed row by row while most of it is the one before.** When more than a row in four is another, both lists are read whole instead, which costs no more than what changed.
- **A list made again is read once.** `map`, `filter`, and `sort` make a list item by item, which shares no part with the one there, though most of its items may be the same ones. Finding what changed then asks of each item once, as making the list did, and the log still holds the items that changed alone: each in its place when the others kept theirs, and else the stretch from the first that differs to the last.

## What it costs now

The same calls, and some more, on the build of this step, each with what its event puts in the log:

| The call | With 10 | With 100,000 | In the log |
| --- | --- | --- | --- |
| `stones <- stones + [stone]` | 3.8 µs | 5.9 µs | 359 bytes |
| `stones <- [stone] + stones`, a row before the others | 4.0 µs | 6.9 µs | 360 bytes |
| `labels <- labels + [name]` | 3.5 µs | 5.0 µs | 287 bytes |
| `labels <- labels.skip(1)`, the first text taken away | 3.2 µs | 5.4 µs | 274 bytes |
| `labels <- labels.with(5, name)`, a text in the place of another | 3.7 µs | 6.0 µs | 310 bytes |
| `seen <- seen.with(n)` | 3.2 µs | 5.9 µs | 272 bytes |
| `heaps[heap] <- n` | 3.7 µs | 5.9 µs | 300 bytes |
| `stones <- stones.map(...)` that changes one row | 4.0 µs | 6.6 ms | 461 bytes |

`skelpy bench` measures a call from a state that it is given, so the bench of the world, which CI runs, has a part for the calls that follow one another, `writes`: a row after the others, a row before them, a text, a member, and an entry, one after another on the same state, each with 1,000 and with 100,000. It fails when the larger costs more than four times the smaller, and it found that the list a write left had no index.

## A list is written to the log by its items

`{k: "items", at, before, after}` says each part of a list that changed: where it begins, the items that were there, and those that are there after. One label more among thirty thousand is one label in the log.

- **A collection whose rows have an `id` is still written by its rows.** A row is found by its id wherever it stands, which is what `why orders[<id>]` asks, what tells a node which rows to send another, and what finds an event without reading the others. A write that a patch of rows cannot say, one that puts a row before the others or moves one, was written whole, and is written by its items now.
- **By places, since there is nothing else.** A list of texts has no ids, and two of its items may be equal. A place is counted in the list before the event, and the parts are applied from the last to the first, so every place means what it meant when the event was written.
- **A patch is right, and need not be the smallest.** What it says follows from what the two lists share, so two programs that write the same list in two ways may leave two events, one that says an item was taken away and one that says a stretch of the list was put in the place of another. Each gives the list after from the list before, and the same program with the same calls leaves the same log.
- **A map and a set were written by their entries already.** What changed for them is the measure.

## What is counted

- **A commit counts what its event holds.** An item taken away is in the event as it was, as a row of a collection and an entry of a map are, so that `why` can say what was there and a person's value can be found. So a list emptied or put in another order counts its items toward what the effect `commits`, those that left and those that came, where a write of the whole counted the list after alone. An effect that sorts a long list says `commits 1.mib`, or does it a part at a time.
- **A value written counts what it gives the state.** The 16 MiB that a value may be are counted, for a list, a map, or a set written over another, on the rows and the entries that are not those of the one there. What is there was counted when it was written, so a list may hold more than 16 MiB, as a collection written row by row always could, and nothing reads it to find out.

## A record with the fields of a patch

A write of the whole is `{before, after}` in the log, and a patch says its kind, `k`. A server that read its log took the value after out of a write of the whole first, and then asked whether it was a patch: a record of a program with a field `k` that held `"rows"` or `"entries"` was read back as one, and the name held something else after a restart. A write that says what was before and after is now the whole value, whatever its fields are named.

## What is still read whole

They are in [the limits](../limits.md#cost-of-a-commit): a list made again item by item, a value put in the middle of a list or taken out of it, a list written by its items on many nodes, and a list whose items taken away held a person's value.
