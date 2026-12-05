# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `305c5ec`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), under "Ideas from the audit".

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

## Medium

## Low

**I-66. The documents say what the code does not, and leave out what it does.**
The reference's "Declarations" snippet does not compile (`local` and `presence` are only in a screen and `orders` is not declared), and neither does the guide's view snippet (`item` is not bound outside a `for`). No document gives the syntax of `every`, `gate`, `at`, `queue`, `component`, `use ... as`, `secret env/connect`, `.query`, `fold`, `map`, `scroll`, `table`, `cell`, `layer`, `ink paper radius size cap grow`, `input ... live ... else`, the durations, and the operators `!=`, `-`, `*`. Rule 4 says only `forget` removes history and `World.compact` removes events (`journal.ts:207`) with no command that reaches it; reading before the snapshot throws. The reference points at a `migrate` example "below" that is not there. `roadmap.md` lists as next what shipped (the shared `fsync`, `skelpy copy`, running without a clone). CONTRIBUTING lists two of the four browser checks `verify` runs. `/account` is said to show a count and it does not (`limits.md`). A crossing key is "a parameter" in the reference and "Text, Int, or Id" in the roadmap. Rule 10 has no test.
Fix: the code keeps the promise where the promise is the language's (I-26, I-36, I-43); where the document is wrong, it is changed. A test compiles every `sky` block of the README, guide, and reference (a fragment tag skips partial ones) and compares the reference's keyword list with `KEYWORDS`. Compaction either gets a written exception in rule 4 with its reason, or keeps events beside the snapshot, or is removed, since nothing reaches it. Every form above gets a section in the reference. A test for rule 10.

**I-23. The actions of the workflows are pinned by a tag and not by a commit.**
`actions/checkout`, `oven-sh/setup-bun`, `actions/upload-artifact`, `actions/download-artifact`, and `softprops/action-gh-release` are named by a major version. A tag can be moved. The job that publishes is the only one that can write, and it uses the last of them.
Fix: pin each by the commit that its tag points to, with the tag in a comment, and let Dependabot move them. Dependabot is set up (`.github/dependabot.yml`) and opens the pull requests; the commits are not resolved yet because they could not be read from where this was written.
