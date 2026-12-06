# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `305c5ec`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), under "Ideas from the audit".

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

None open.

## Medium

**I-73. Nothing checks the types of the source.** Found on 6 December 2026, adding a field to a statement.
*See it:* `tsconfig.json` names the `bun` types, which are not installed, and lacks `allowImportingTsExtensions`, so `tsc` stops at the first line of every file; no job of CI runs it. Run with the types of Node and a stand-in for Bun's, it finds mistakes that Bun runs without a word: `Param` imported from a file that does not export it, `require` read from a manifest type that does not have it, and many values read as lists after a check the compiler cannot follow.
*Why it matters:* a field added to a statement and forgotten in one of the eight checkers that walk it is found only if a test happens to reach it. Types are the cheapest check there is.
*Fix:* `@types/bun` as a dependency of development, the options `tsc` needs, every error fixed and not silenced, and a job of CI that runs `tsc --noEmit`.

## Low

None open.
