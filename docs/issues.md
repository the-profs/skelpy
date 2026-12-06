# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `305c5ec`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), under "Ideas from the audit".

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

None open.

## Medium

None open.

## Low

**I-69. A mistake in a hole that holds an escaped quote is placed a little to the left.**
In `text "{\"a\" + zz}"` the unknown `zz` is reported at column 16 and not 18: each `\"` is two characters of the file and one of the hole, which is lexed again on its own (`lexer.ts`, the hole scan).
Fix: keep, for each hole, a map from its offsets to the file's columns, or lex the hole from the file's own text.

**I-70. An aggregate block as the last line of an effect does not parse.**
`count(xs) { r in r.n > 0 }` as the result of an effect gives "expected" errors, because a call statement does not go on into the `{` that follows it (`continuesExpr`); `map` behaves the same. As a `let` it works.
Fix: let a call of `fold`, `map`, `sum`, or `count` take the block that follows it on the same line, in a statement as in an expression.

**I-71. A rewrite of the log may sum later appends with a salt the file does not hold.**
Read in the code and not reproduced: `journalBytes` sets the new salt before `store` writes the file, so a `store` that fails leaves the journal appending with a salt that is not the one on disk.
Fix: set the salt only after `store` returned, and test a `store` that throws.
