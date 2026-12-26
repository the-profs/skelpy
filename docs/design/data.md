# Kinds of data

Status: built, on main and not released yet, step D2 of the [foundation roadmap](../foundation-roadmap.md). The [reference](../reference.md#types) says how each kind is written, and [the bytes of a value](../spec/values.md) how each is kept.

A program has records, lists, and options, and a `Time` that is a count of milliseconds. A table of prices by code, the people already greeted, the bytes of a frame, two values given back together, a day of the calendar, and nine in the morning in Rome need kinds of their own. Each keeps what every value of Skelpy keeps: one form, so two equal values are the same bytes; an order that is the same on every machine; and nothing of the machine it runs on, the calendar and the zones among it.

## The kinds

| Kind | What it holds |
| --- | --- |
| `Time` | An instant, to the millisecond |
| `Duration` | A length of time, to the millisecond, before zero or after it |
| `Date` | A day of the calendar, from the year 1 to the year 9999 |
| `TimeOfDay` | What a clock on a wall shows, to the millisecond |
| `Zone` | A time zone |
| `Zoned` | An instant and the zone it is read in |
| `Bytes` | Bytes, any number of them |
| `(A, B)` | A tuple: two values or more, each of its kind, in order |
| `Map[K, V]` | A value for each key, in the order of the keys |
| `Set[T]` | Values, each once, in their order |

## Time

**A `Time` is a kind of its own, and no longer an `Int` under another name.** It was one in the value a program ran on, in the log, and in a text, which showed `1766488320000`. Now a text shows `2025-12-23T11:12:00.000Z`, a tool that prints a value says the instant, and a `Time` is not taken for a number from outside.

**A `Duration` is what lies between two `Time`s.** `10.min` is one, where it was an `Int` of milliseconds:

| Form | Gives |
| --- | --- |
| `time - time` | A `Duration` |
| `time + d`, `time - d` | A `Time` |
| `d + d`, `d - d`, `-d` | A `Duration` |
| `d * n`, `n * d`, `d / n`, with `n` an `Int` | A `Duration`, a division toward zero |
| `d / d` | An `Int`, how many whole times: `(now - made) / 1.min` is the minutes |
| `d % d` | A `Duration`, what is left |

The units are `ms`, `s`, `min`, `hour` or `hours`, `day` or `days`, and `year` or `years`: a day of a `Duration` is 24 hours and a year 365 days, as they were. A `Duration` is shown by its units, `1d 2h 30min`, and read back by `Duration.parse`; `abs()` is it without its sign. `Time.parse("2026-12-25T09:30:00+01:00")` reads an instant with its zone into an `Option`. `Time.epoch` is the start of 1970, so the milliseconds of a time are `(t - Time.epoch) / 1.ms`, and `Time.epoch + n * 1.ms` is the time of a number.

**What already runs goes on.** A program that moved a `Time` by an `Int` does not compile, and is told the form. A log written before has its `Time`s as whole numbers; they are read as `Time`s where the program, or the step of a `migrate` that reads the row, says a `Time` is.

## The calendar

A `Date` is a day and has no hour and no zone, the day a book is due or a comet comes back. `Date.of(2026, 12, 25)` writes one in numbers, and does not compile when they are no day; `Date.of_parts(year, month, day)` makes one of numbers that are worked out, and `Date.parse("2026-12-25")` of a text, each an `Option`. A `Date` moves by an `Int` of days, `due + 30`, and two are that many days apart: a day of the calendar is not 24 hours where a clock is put back. `plus_months(n)` and `plus_years(n)` keep the day of the month, or take the last day of a month that is shorter. `year()`, `month()`, `day()`, and `weekday()`, 1 for Monday to 7, are `Int`s.

**An hour of any day and a zone are kinds too.** A `TimeOfDay`, `"09:30"`, and a `Zone`, `"Europe/Rome"`, were a `Text` that `day.at(...)` read each time, and one that did not read stopped the effect: when a program kept the hour a shop opens and the zone it is in, what a person had typed wrong was found on the day it was used, by someone else.

- **What is none is found where it comes in.** `Zone.parse(typed)` and `TimeOfDay.parse(typed)` are an `Option`, so are the parameters of an effect, a control of a page, a column of a database, and the answer of a service held to them, and after that there is nothing left to check: `day.at(time, zone)` always has an answer.
- **One that is written is a text,** as a number that is written takes the kind of its place. `every 1.day at "09:30" in "Europe/Rome"` has always been read so, and `day.at("09:30", "Europe/Rome")` reads the same. The compiler says which text is none.
- **Each is cut into steps by one word,** `time.floor(5.min)`, `length.ceil(15.min)`: a bar of a chart, the quarter of an hour that is paid for. A program wrote it as a division and a product of milliseconds, which is wrong below zero and for a time of day. A `TimeOfDay` has no `ceil`, whose last step of a day would be an hour of the next.
- **A time of day does not move.** `"23:30" + 1.hour` would be half past midnight of a day that nobody named, and an hour later is not always the next hour of the clock. On a day in a zone it moves as any instant does, `day.at(time, zone) + 1.hour`. Two are a `Duration` apart, below zero when the right one is later, so a shop that closes past midnight says so.
- **A zone has one form,** whatever the case it was typed in, so two are equal when they are the same zone, and one is a key of a map. They have no order that means something, and are not sorted; `"{zone}"` is, by its letters.

**A `Zoned` is a time in a zone.** `now.in_zone("Europe/Rome")` reads an instant there: its `date()`, `time_of_day()`, `hour()`, `minute()`, `second()`, `weekday()`, its `offset()` from UTC, a `Duration`, its `zone()`, and its `time()`. `day.at("09:30", "Europe/Rome")` is that hour of a day there, as `every 1.day at "09:30" in "Europe/Rome"` reads it: an hour a clock skips is the one after the gap, and one it shows twice is the first. `day.start("Europe/Rome")` is the first instant of the day there. A `Zoned` moves by a `Duration` of time that passes, and by `plus_days(n)`, `plus_months(n)`, and `plus_years(n)` of the calendar, at the same hour. Two are ordered by their instant, and equal when their zone is one too. A zone is a name of the time-zone database or an offset, `+01:00`.

**The zones are in the binary**, their names and their offsets from 1970 to 2100, of one version of the time-zone database that the [reference](../reference.md#time-and-the-calendar) says, so the same program gives the same hour on every machine and on a replay. A window is given them only when its program reads a zone in it, keeps a `Zoned` or a `Zone`, or is sent one.

## Bytes

`Bytes.of_hex(t)` and `Bytes.of_base64(t)` read a text into an `Option[Bytes]`, `Bytes.of(list)` takes a `List[u8]`, and `text.bytes()` gives its bytes in UTF-8. `length()`, `b[i]`, an `Option[u8]`, `slice(from, to)`, `+`, `list()`, `hex()`, `base64()`, and `text()`, an `Option[Text]` of bytes that are UTF-8. A text shows them in hex.

## Tuples

`(1, "tea")` is one, of the kind `(Int, Text)`, and `pair.0` and `pair.1` are what it holds. `let (count, name) = pair` names each. A tuple is for what a pure gives back together or a key made of two; what is kept has names, and is a record.

## A record from another

`Order { ..order, total: 3 }` has the fields of `order` but for the ones it says. A record with one field changed was written with every field of it, so a field added to the record was a mistake at each place that copies one, and a long record hid in its ten lines the one that differs.

- **It is a record written out.** The compiler puts in the fields it does not say, `id: order.id`, before any rule reads the program. So what a rule says of a field, whose value it is, what a window is sent, which organisation a row is of, holds of a copied one with no code of its own.
- **What it is written from comes first.** What is said after it takes its place, read from left to right, and there is one order to write it in.
- **It says a change.** With no field said it is another way to write `order`, and with every field said what it is written from does nothing. Neither compiles.
- **It is not a way around a row.** An effect that changes one field of a row writes that field, `orders[id].total <- 3`, which the log keeps as one field. A row written from itself is a row written whole.
- **It costs the fields that change** when nothing else holds the record, since the machine changes it where it is, and one copy of the record otherwise.

## Maps and sets

`["tea": 250, "cocoa": 400]` is a `Map[Text, Int]`, `[:]` an empty one, and `Map.of(pairs)` makes one of a list of pairs, the last of a key given twice. `m[key]` is an `Option`; `with(k, v)` and `without(k)` give another map, and share all they did not change, so a change of a large one costs the logarithm of its size; `has(k)`, `length()`, `keys()`, `values()`, and `entries()`, a list of pairs. `a + b` is both, the right one's where a key is in both.

`Set.of([1, 2, 3])` is a `Set[Int]`: `has(x)`, `with(x)`, `without(x)`, `length()`, `list()`, and `|`, `&`, and `-` for what is in either, in both, and in the left one alone; `a.within(b)` whether all of one is in the other.

A key, and what a set holds, is a value that is equal or not to another whole: a number, a `Text`, a `Bool`, an `Id`, a `Time`, a `Duration`, a `Date`, a `TimeOfDay`, a `Zone`, an amount, `Bytes`, or a tuple or a tag of these. They are kept in their order, a number by its value, a `Text` by its characters, a tag by its name, so a map has one form whatever the order it was made in.

**A map is a value, and a collection is where rows are kept.** A `shared` map is one value, held whole by the effect that writes it. What is written is an entry, `prices[tea] <- 300` or `drop prices[tea]`: the map is a tree that shares what a write did not change, so what differs between the one before and the one after is found at the cost of what changed, whatever the program wrote it with, `with`, `+`, or a `fold`, and that is what the log keeps and a window is sent. A table of 50,000 entries is written in the time of one of 500, and never meets the bound of a commit for its size. Rows that many people change are a `List` of records with an `Id`, which is locked, sent, and logged row by row. So a `shared` map does not hold a record, and a screen reads one as any value: `s-for="entry in prices.entries()"`.

## Where they go

- **The bytes of a value** gain kinds 20 to 27, 31, and 32, and with those of the numbers they are of the log's format 6.
- **JSON.** A `Time`, a `Date`, a `TimeOfDay`, a `Zone`, and a `Zoned` are their text; a `Duration` is as ISO 8601 writes it; `Bytes` base64; a tuple and a set an array; a map an object, each key that is no text named by its own JSON, `"2"` or `"[\"a\",1]"`, so no two are one ([JSON](library.md#json)).
- **Databases.** A `Date` is read from a `date`, a `TimeOfDay` from a `time`, a `Zone` from a text, `Bytes` from `bytea`, a `BLOB`, or a `VARBINARY`, a `Duration` from a number of milliseconds as a `Time` may be. A tuple, a map, a set, and a `Zoned` are no column, and neither is a time kept without its zone, which is no instant.
- **An address of a screen** holds a `Date`, a `Time`, a `Duration`, a `TimeOfDay`, and a `Zone`; a map, a set, a tuple, and bytes are not part of one.
- **A person's value** forgotten is read as the empty one of its kind: no bytes, an empty map or set, and no time for a `Duration`. A `Time`, a `Date`, a `TimeOfDay`, a `Zone`, a `Zoned`, and a tuple have no empty value, and show as nothing.
