# Kinds of numbers

Status: built, on main and not released yet, step D1 of the [foundation roadmap](../foundation-roadmap.md).

A program had one number, `Int`, and `Money`, which is one with its currency. A rate, a measure, a position, a byte of a protocol, and a hash need others. Each is a kind of its own, and what every number of Skelpy keeps is kept: the same result on every machine, a result a kind cannot hold stopping the effect with nothing written, and nothing rounded that the program does not say how to round.

## The kinds

| Kind | What it holds |
| --- | --- |
| `Int` | A whole number of 64 bits with its sign, as today |
| `i8` `i16` `i32` `i128` | A whole number of that many bits, with its sign |
| `u8` `u16` `u32` `u64` `u128` | A whole number of that many bits, zero or more |
| `Decimal` | An exact decimal number: up to 38 digits, up to 38 of them after the point |
| `Float` | A 64-bit binary number of IEEE 754, always finite |

**There is no `i64`.** It is `Int`, and one kind has one name: `i64` does not compile, and says to write `Int`.

**A `Float` is always finite.** A division by zero, a square root of a number below zero, and a result too large stop the effect as they do for `Int`, so there is no value that is not a number and no infinity to reach a comparison, a sort, or a row; and there is one zero, since a negative one becomes it. Two `Float`s are therefore equal, ordered, and hashed as any other numbers are.

**A `Decimal` is never rounded by itself.** `+`, `-`, and `*` are exact, and a result that needs more than 38 digits stops the effect. A division is not exact, so `/` does not compile, as it does not for `Money`: `a.divide(b, 4, "half_even")` says the digits after the point and the rounding. One number has one form: `1.50` is `1.5`, equal and in the same bytes.

## Literals

`1.5` is a `Decimal`, `1.5e3` and `1e9` are `Float`s, `0xff` and `0b1010` whole numbers, and `_` may stand between two digits, `1_000_000`. A whole number is an `Int`.

A literal takes the kind of the place it is written in: `shared level: Float = 0.5`, `rate * 1.5` where `rate` is a `Float`, `mask(255)` where the parameter is a `u8`. A sign, a list, `some`, the branches of an `if`, and an operator between literals pass the kind on to the literals in them. A literal the kind cannot hold does not compile: `256` in a `u8`, `1.5` in an `Int`. Only a literal does this. A value never changes its kind without a word.

## From one kind to another

- `K.of(x)`, for each kind `K` of a number, gives `x` in `K`, and stops the effect when `K` does not hold it: `u8.of(300)`, `Int.of(2.5)`. `Float.of` gives the nearest `Float`, which is what a `Float` is; `Decimal.of` a `Float` gives the number it is shown as, its shortest digits that read back to it.
- `K.holds(x)` says whether `K.of(x)` gives a value.
- `K.parse(text)` gives an `Option[K]`, as `Int.parse` does.
- `K.wrap(x)`, for a kind of a fixed size and a whole `x`, keeps the bits that fit.

## Operators

| | `Int` and the fixed sizes | `Decimal` | `Float` |
| --- | --- | --- | --- |
| `+` `-` `*` | in range, or it stops | exact, or it stops | nearest, or it stops |
| `/` | toward zero | does not compile: `divide` | nearest |
| `%` | with the sign of the left side | does not compile | with the sign of the left side |
| `<` `>` `<=` `>=` `==` `!=` | yes | yes | yes |
| `-a` | not of a `u` kind | yes | yes |
| `&` `\|` `^` `~` `<<` `>>` | yes | no | no |

Both sides are of one kind; the count of a shift is an `Int` from 0 to one less than the bits, or it stops. `<<` lets the bits past the end go, and `>>` keeps the sign. They bind as in Rust: `~` and `-` first, then `* / %`, `+ -`, `<< >>`, `&`, `^`, `|`, and the comparisons after them all, so `flags & 1 == 1` is `(flags & 1) == 1`.

## Methods

- Whole numbers: `abs()`, `count_ones()`, `leading_zeros()`, `trailing_zeros()`, `rotate_left(n)`, `rotate_right(n)`, `wrapping_add(b)`, `wrapping_sub(b)`, `wrapping_mul(b)`.
- `Decimal`: `abs()`, `divide(b, places, rounding)`, `round(places, rounding)`, `fixed(places)`, a `Text` with that many digits after the point.
- `Float`: `abs()`, `floor()`, `ceil()`, `trunc()`, `round()` to the nearest whole and the even one at a half, `sqrt()`, `cbrt()`, `pow(b)`, `exp()`, `ln()`, `log2()`, `log10()`, `sin()`, `cos()`, `tan()`, `asin()`, `acos()`, `atan()`, `atan2(x)`, `sinh()`, `cosh()`, `tanh()`, `hypot(b)`, `fixed(places)`.
- `Money`: `times(rate, rounding)`, an amount times a `Decimal`, `percent(p, rounding)` with `p` an `Int`, as today, or a `Decimal`, `divide(n, rounding)`, an amount over an `Int` or a `Decimal`, and `divide(b, places, rounding)`, one amount over another, a `Decimal`. What a gross price is without its tax, `gross.divide(1.22, "half_even")`, is rounded once: times a rate worked out before, `1 / 1.22` to so many digits, it was rounded twice. A `Decimal` says its digits and an amount has its own, so the two take one value more and one less.

A rounding is one of the four a `Money` has, written as a text: `"half_even"`, `"half_up"`, `"down"`, `"up"`. `sum` adds any kind of number in the order of the list; `mean` is of an `Int`, a fixed size, a `Money`, or a `Float`, and not of a `Decimal`, whose division says its digits.

**The functions of a `Float` are Skelpy's.** They are computed in the program's own code, the port of musl's functions in Rust, compiled into the core with its version pinned, and never by the machine's library, which gives other last digits on another system. Each is within two units of the last digit of the true value, a square root and a cube root within half of one. The conformance suite holds their bits (`conformance/spec/floats.txt`), so an update that changes one is seen, and is a change of the language.

**Decision.** Libraries that round every function to the nearest `Float` were weighed on 23 December 2026. The one in Rust that has them all takes other instructions on a processor that has them, and gives the same bits only as far as no rounding of it is ever wrong; the one proven right has not all of them yet; and either puts large tables in every window. What is asked of a function here is one answer on every machine, which plain arithmetic in one order gives by itself.

## Where they go

- **The bytes of a value** gain three kinds, 17, 18, and 19 ([the bytes of a value](../spec/values.md)). A reader refuses a `Float` that is not finite or a negative zero, and a `Decimal` not in its one form.
- **The log.** The bytes of the new kinds are of format 6, which every log is of from the first event this build writes in it, and which an earlier build refuses as newer and does not call damaged.
- **JSON.** A `Float` is a number; a `Decimal` is its digits as a text, since who reads JSON as doubles would change it; a whole number is a number when a double holds it and its digits as a text when not, as `Int` is ([JSON](library.md#json)).
- **Databases.** A `Float` is read from `double precision`, `real`, and SQLite's `REAL`; a `Decimal` from `numeric` and `DECIMAL`, and in SQLite, which has no exact decimal, from a text column; a fixed size from any integer column or a `numeric`, each number held to its range.
- **A person's value** forgotten is read as 0 of its kind.

## What stays

`Money` is an integer of minor units and never a `Float` (rule 15): no `Float` multiplies, divides, or becomes an amount.
