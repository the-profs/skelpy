# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `305c5ec`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), under "Ideas from the audit".

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

None open.

## Medium

**I-72. A call that writes nothing appends an event, and waits for a sync.** Found on 6 December 2026, measuring calls that read a database.
*See it:* `shared n = 0`, `effect look() -> Int { allow anyone n }`; two calls of `look` leave two events in the log. On a log on disk each one is a write and an `fsync` (about 2 ms alone), and a search that reads as a person types writes the log at each key.
*Why it matters:* the log grows with reads, which it does not need to hold: an event is what changed. Opening, checkpoints, `copy`, and backups pay for it, and so does each read with its sync.
*Fix:* a call that writes nothing, schedules nothing, forgets nothing, and publishes nothing commits no event. What still needs one: a job of the clock, whose event says it ran, so it does not run again after a restart; a call through a gate or with a key, which is done once. The answer to a call id of a read is kept in memory only, since running a read again changes nothing. To check first: `history` in tests, the `reads` of an event, and what reads `seq`.

## Low

None open.
