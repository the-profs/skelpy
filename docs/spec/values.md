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
| `text` | A text, of Unicode scalar values |
| `id` | An `Id`: 16 bytes |
| `money` | An amount in the smallest unit of its currency, an `int`, and the currency's code, a text of three capital letters, A to Z |
| `list` | Values in order |
| `rec` | Fields in order, each a name and a value; with a type's name and its version, or without |
| `tag` | A tag of an enum, by its name |
| `some` | An `Option` that holds a value |
| `personal` | A person's value: whose it is, a value, the value itself, and, for a value kept for a time, the day after which it is cleared, as milliseconds since 1970 |
| `forgotten` | A person's value that `forget` cleared |
| `sealed` | Someone else's person's value, as a window that is not theirs receives it |
| `locked` | A person's value as the log keeps it on disk: whose it is, and the bytes it is sealed in with their key; and the day, as for `personal` |

## Its bytes

A value is a byte that says its kind, then what the kind holds. Numbers are little-endian: a `u32` is four bytes, an
`i64` eight, in two's complement. A text is its length in bytes as a `u32`, then its bytes in UTF-8; a byte order mark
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

Bytes 17 to 19 are of the log's format 6 ([the formats](log.md#the-formats)); a store holds none before its root says it.

A `bool` written with a byte other than 0 or 1 reads as false. Bytes are read as one value or as values one after
another, a frame of the log or a message, and what is read must end where the bytes end. A reader refuses, and does
not guess at, a kind byte it does not know, a length longer than the bytes left, a text that is not UTF-8, a
currency that is not three capital letters, a width of a `fixed` that is none of those above, a `decimal` that is not in
its one form, a `float` that is not finite or a zero with a sign, and a value nested more than 512 deep, each value one level and each value
inside a `list`, a `rec`, a `some`, a `personal`, or a `locked` one more, so bytes from a window or a file cannot run a
reader out of its stack; a value nested deeper has no bytes. A program's value is held to 448 levels, when a call
commits it and when a call is given it, so what carries one, an event, a frame to a window, or a checkpoint, is read.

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
| `text` | in double quotes, with `"`, `\`, and the control characters escaped as JSON escapes them |
| `id` | `#` and its 32 hex digits, small |
| `money` | `money(` its amount `, ` its currency in quotes `)` |
| `list` | `[` its values, each after `, ` but the first `]` |
| `rec` | `{` each field as its name `: ` its value, after `, ` but the first `}`; with a type, its name, `@`, and its version before the brace |
| `tag` | `.` and its name |
| `some` | `some(` its value `)` |
| `personal` | `personal(` whose `, ` the value `)`, or with `, until ` the day before the parenthesis |
| `forgotten` | `forgotten` |
| `sealed` | `sealed` |
| `locked` | `locked(` whose `, ` how many bytes ` bytes)`, or with `, until ` the day |

A row of a log reads so: `{id: #0123456789abcdef0123456789abcdef, qty: 3, state: .Held}`.
