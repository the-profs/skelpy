# The bytes of a value

Status: a specification, held by the conformance suite ([foundation roadmap](../foundation-roadmap.md), step A4). Every
build of Skelpy writes a value to these bytes and reads them back as the same value: the log keeps its events in them,
a window and the server send them to each other, and the nodes of a cluster too. A change of them is a change of
the format of the log, said by its number (`LOG_FORMAT`), never made in silence.

## A value

A value is one of these kinds. The names are the specification's, not the language's: `Int` and `Money` of a program
are `int` and `money` here.

| Kind | What it holds |
| --- | --- |
| `none` | Nothing: a missing value, an `Option` that is empty |
| `bool` | True or false |
| `int` | A whole number from −2⁶³ to 2⁶³ − 1 |
| `fixed` | A whole number of 8, 16, 32, or 128 bits with its sign, or of 8, 16, 32, 64, or 128 bits without one |
| `decimal` | An exact decimal: a whole number of units of at most 38 digits, and how many of them are after the point, 0 to 38, in its one form: without a zero at the end after the point, and zero with none after it |
| `float` | A 64-bit number of IEEE 754 that is finite, and whose zero has no sign |
| `time` | An instant, as its milliseconds since the start of 1970 in UTC, an `int` |
| `duration` | A length of time in milliseconds, before zero or after it, an `int` |
| `date` | A day of the calendar of ISO 8601, from 0001-01-01 to 9999-12-31 |
| `zoned` | An instant, as a `time` holds one, and the zone it is read in |
| `time of day` | What a clock shows, to the millisecond, from 00:00 to 23:59:59.999 |
| `zone` | A time zone |
| `text` | A text, of Unicode scalar values |
| `id` | An `Id`: 16 bytes |
| `money` | An amount in the smallest unit of its currency, an `int`, and the currency's code, a text of three capital letters, A to Z |
| `bytes` | Bytes, any number of them |
| `list` | Values in order |
| `tuple` | Two values or more, in order |
| `map` | A value for each of its keys, in [the order of the keys](#the-order-of-keys) |
| `set` | Keys, each once, in the same order |
| `rec` | Fields in order, each a name and a value; with a type's name and its version, or without |
| `tag` | A tag of an enum that holds nothing, by its name |
| `held` | A tag of an enum with the values it holds, one or more, in order |
| `some` | An `Option` that holds a value |
| `ok` | A `Result` that holds what was asked for |
| `err` | A `Result` that holds why there is none |
| `personal` | A person's value: whose it is, a value, the value itself, and, for a value kept for a time, the day after which it is cleared, as milliseconds since 1970 |
| `forgotten` | A person's value that `forget` cleared |
| `sealed` | Someone else's person's value, as a window that is not theirs receives it |
| `locked` | A person's value as the log keeps it on disk: whose it is, and the bytes it is sealed in with their key; and the day, as for `personal` |

A zone is a name of the time-zone database, as `crates/skelpy-core/data/offsets.txt` lists them, before the first space
or `=` of each line, with its capitals, `Europe/Rome`; or an offset from UTC, a sign, two digits of hours below 24, `:`,
and two digits of minutes below 60, `+01:00`. One zone has one form: UTC as an offset is `+00:00`, and never `-00:00`.

A key is a value that is equal to another or not as a whole: a `bool`, an `int`, a `fixed`, a `decimal`, a `float`, a
`text`, an `id`, a `money`, a `tag`, a `time`, a `duration`, a `date`, a `time of day`, a `zone`, `bytes`, or a `tuple` or a `held` of these. A
person's value is no key, alone or in one of these two.

## Its bytes

A value is a byte that says its kind, then what the kind holds. Numbers are little-endian: a `u32` is four bytes, an
`i32` four and an `i64` eight, in two's complement. A text is its length in bytes as a `u32`, then its bytes in UTF-8; a byte order mark
at its start is part of it.

| Byte | Kind | Then |
| --- | --- | --- |
| 0 | `none` | nothing |
| 1 | `bool` | one byte: 1 for true, 0 for false |
| 2 | `int` | an `i64` |
| 3 | `text` | a text |
| 4 | `id` | 16 bytes |
| 5 | `money` | an `i64`, the amount, then a text, the currency, three capital letters A to Z |
| 6 | `list` | a `u32`, how many, then each value |
| 7 | `rec`, without a type | a `u32`, how many fields, then each as a text, its name, and a value |
| 8 | `tag` | a text, its name |
| 9 | `some` | a value |
| 10 | `personal` | a value, whose it is, then a value, the value itself |
| 11 | `forgotten` | nothing |
| 12 | `rec`, with a type | a text, the type's name, an `i64`, its version, then as byte 7 |
| 13 | `sealed` | nothing |
| 14 | `locked` | a value, whose it is, a `u32`, how many bytes are sealed, then those bytes |
| 15 | `personal`, kept for a time | an `i64`, the day after which it is cleared, then as byte 10 |
| 16 | `locked`, kept for a time | an `i64`, the day, then as byte 14 |
| 17 | `fixed` | a byte, how many bytes the number has, 1, 2, 4, or 16, with 128 added for one without a sign, 1, 2, 4, 8, or 16, then those bytes, in two's complement for one with a sign |
| 18 | `decimal` | a byte, how many digits are after the point, then the units in 16 bytes, in two's complement |
| 19 | `float` | the 8 bytes of its IEEE 754 form |
| 20 | `time` | an `i64`, its milliseconds |
| 21 | `duration` | an `i64`, its milliseconds |
| 22 | `date` | an `i32`, its count of days since 1970-01-01, −719162 to 2932896 |
| 23 | `zoned` | an `i64`, the milliseconds of its instant, then a text, its zone |
| 24 | `bytes` | a `u32`, how many, then those bytes |
| 25 | `tuple` | a `u32`, how many, then each value |
| 26 | `map` | a `u32`, how many keys, then each key and its value, in the order of the keys |
| 27 | `set` | a `u32`, how many, then each key, in the order of the keys |
| 28 | `ok` | a value |
| 29 | `err` | a value |
| 30 | `held` | a text, its name, a `u32`, how many it holds, one or more, then each value |
| 31 | `time of day` | a `u32`, its count of milliseconds since the start of the day, below 86400000 |
| 32 | `zone` | a text, its name |

Bytes 17 to 32 are of the log's format 6 ([the formats](log.md#the-formats)); a store holds none before its root says it.

A `bool` written with a byte other than 0 or 1 reads as false. Bytes are read as one value or as values one after
another, a frame of the log or a message, and what is read must end where the bytes end. A reader refuses, and does not
guess at, a kind byte it does not know, a length longer than the bytes left, a text that is not UTF-8, a currency that
is not three capital letters, a width of a `fixed` that is none of those above, a `decimal` that is not in its one
form, a `float` that is not finite or a zero with a sign, a `date` outside the years 1 to 9999, a `time of day` that is
past the end of the day, a zone that is not known or not in its one form, a `tuple` of fewer than two values, a `held` of none, a key that is none of the kinds of
one, keys that are not each after the one before it, so one given twice too, and a value nested more than 512 deep,
each value one level and each value inside a `list`, a `rec`, a `some`, an `ok`, an `err`, a `tuple`, a `held`, a
`map`, its keys among them, a `set`, a `personal`, or a `locked` one more, so bytes from a window or a file cannot run
a reader out of its stack; a value nested deeper has no bytes. A program's value is held to 448 levels, when a call
commits it and when a call is given it, so what carries one, an event, a frame to a window, or a checkpoint, is read.

## The order of keys

The keys of a `map` and of a `set` are in one order, so a map is the same bytes whatever the order it was made in, and a
reader holds it to that order. Of two keys, the first is the one whose kind comes first here, and of two of one kind the
one this says; a map of a program holds keys of one kind.

| Kind | Two of it |
| --- | --- |
| `bool` | False, then true |
| `int` | By their value |
| `fixed` | By the byte that says how many bytes they have, `i8`, `i16`, `i32`, `i128`, `u8`, `u16`, `u32`, `u64`, `u128`, then by their value |
| `decimal` | By their value, whatever the digits after the point: `9.99` before `10` |
| `float` | By their value |
| `text` | As below |
| `id` | By their bytes |
| `money` | By the letters of their currency, then by their amount |
| `tag`, `held` | By their names, as two texts, then as two tuples of what they hold, a `tag` as one that holds nothing |
| `time` | By their milliseconds |
| `duration` | By their milliseconds |
| `date` | By their days |
| `time of day` | By their milliseconds |
| `zone` | By their names, as two texts |
| `bytes` | By the first byte that differs, or the shorter first when it is the start of the other |
| `tuple` | By the first value that differs, as two keys, or the shorter first when it is the start of the other |

**Two texts are ordered by their units of UTF-16**, as JavaScript compares two strings: each is taken as its units of 16
bits, and the first unit that differs says the order by its number; when none does, the shorter text is first. It is the
order of their characters, and of their bytes in UTF-8, but in one case: a character past U+FFFF is two units, the first
from U+D800 to U+DBFF, so it goes before one from U+E000 to U+FFFF, whose bytes in UTF-8 are before its own. `"\u{1f600}"`,
the units D83D DE00, is before `"\u{ff5e}"`, the unit FF5E. Read in UTF-8, the first byte that differs says the order as it
is, but where both bytes are EE or above and one alone is F0 or above: that one, which begins a character of two units,
is first.

## Its text

The conformance suite shows a value it decodes, a frame a window was sent, as text, so a case can say what it
expects in words and with placeholders. This is that text, the same for every build:

| Kind | Text |
| --- | --- |
| `none` | `none` |
| `bool` | `true`, `false` |
| `int` | its digits, with `-` when below zero |
| `fixed` | its kind, `i8` to `u128`, `(` its digits, with `-` when below zero `)` |
| `decimal` | `decimal(` its digits, with a point when some are after it `)` |
| `float` | `float(` its shortest digits that read back to it, as JavaScript writes a number `)` |
| `time` | `time(` its milliseconds `)` |
| `duration` | `duration(` its milliseconds, with `-` when below zero `)` |
| `date` | `date(` its year in four digits, its month and its day in two, `-` between them `)`: `date(2026-12-25)` |
| `zoned` | `zoned(` the milliseconds of its instant `, ` its zone in quotes `)`: `zoned(1766488320000, "Europe/Rome")` |
| `time of day` | `time_of_day(` its hour and its minute in two digits, `:` between them, with `:` and its second when it is past the minute, and `.` and three digits when it is past the second `)`: `time_of_day(09:30)`, `time_of_day(09:30:00.250)` |
| `zone` | `zone(` its name in quotes `)`: `zone("Europe/Rome")` |
| `text` | in double quotes, with `"`, `\`, and the control characters escaped as JSON escapes them |
| `id` | `#` and its 32 hex digits, small |
| `money` | `money(` its amount `, ` its currency in quotes `)` |
| `bytes` | `bytes(` two hex digits for each, small `)`: `bytes(00ff)` |
| `list` | `[` its values, each after `, ` but the first `]` |
| `tuple` | `tuple(` its values, as those of a list `)`: `tuple(1, "a")` |
| `map` | `map(` each key `: ` its value, after `, ` but the first `)`: `map("a": 1, "b": 2)`, and an empty one `map()` |
| `set` | `set(` its keys, as the values of a list `)`: `set(1, 2)` |
| `rec` | `{` each field as its name `: ` its value, after `, ` but the first `}`; with a type, its name, `@`, and its version before the brace |
| `tag` | `.` and its name |
| `held` | `.`, its name, `(`, its values, as those of a list, and `)`: `.Rect(1, 2)` |
| `some` | `some(` its value `)` |
| `ok` | `ok(` its value `)` |
| `err` | `err(` its value `)` |
| `personal` | `personal(` whose `, ` the value `)`, or with `, until ` the day before the parenthesis |
| `forgotten` | `forgotten` |
| `sealed` | `sealed` |
| `locked` | `locked(` whose `, ` how many bytes ` bytes)`, or with `, until ` the day |

A row of a log reads so: `{id: #0123456789abcdef0123456789abcdef, qty: 3, state: .Held}`.
