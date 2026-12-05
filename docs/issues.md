# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `305c5ec`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), under "Ideas from the audit".

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

## Medium

**I-62. A new session cookie is not sent on the WebSocket upgrade, and `Secure` follows the host name.**
`srv.upgrade(req, { data: { token } })` sends no `Set-Cookie` (`http.ts:236`), so a client whose first request is the socket never keeps its identity and a call it sends again misses the memo. `Secure` is set whenever the host is not loopback (`http.ts:504`, `:20`), so a server on a real host name over plain HTTP sets a cookie that the browser does not return, and every request is a stranger.
Fix: the upgrade carries the header. `Secure` follows the scheme of the request (`x-forwarded-proto` when `trustProxy`), with a line of warning when a non-loopback server is on plain HTTP.

## Low

**I-63. Errors point at the wrong place, and only some are collected.**
An error inside `{...}` in a text points at 1:1 (`parser.ts:762`, `parseExprOnly` lexes the hole as a new file), and `presence.nothing` and `preview hal()` too. `"{n"` with no closing brace is accepted and there is no way to write `{` (`\{` opens a hole). Only `checkTypes` collects errors; every earlier pass throws at its first, while the reference says every mistake is reported. Item errors mark the keyword and not the word (`flow`, `effect`). Expressions tens of thousands of levels deep end with "Maximum call stack size exceeded." and no place. An unknown escape (`"a\tb"`) is dropped and `<=` and `>=` give "found =".
Fix: the holes are lexed by the main lexer with real positions, or offset by the string's position. An unterminated `{` is refused and `\{` is a brace. Every pass collects errors, or the reference says "every type error". Spans of items mark the word. Depth is bounded with an error that has a place. Unknown escapes are errors, and `<=`, `>=`, `%`, and `else if` exist (see the roadmap).

**I-64. Common words are keywords.**
`column row text button input scroll table cell go layer check hint back` are reserved (`lexer.ts:18`), and `at`, `key`, `limit`, `sort`, `history`, `pending`, `queue` too. `record R { text: Text }` and `pure f(check: Int)` do not compile. `is some(row)` is accepted and `row.id` then fails. The guide says they are a library and not keywords, and the reference's list omits them.
Fix: the UI words are contextual, recognised at the start of a UI node, as `label` already is (`parser.ts:561`). `eatBinder` refuses what `primary` cannot read back.

**I-65. Small gaps of the checker.**
Each reproduced. Reading a collection with an `Int` variable key reads by position (`eval.ts:239`; only a literal is refused); the key of a collection is the type of its record's `id`. `if x is some(v)` in a screen is refused "unknown name v" at 1:1 while it binds in an effect. `record A { b: B }` with `record B { a: A }` compiles (only a direct self-reference is checked). `if s == Paid {` followed by `}` is read as a record literal (`startsRecord`). A record that is kept in a collection has `id: Id` (checked) but a view of an unknown record is not. `Id` and `caller` are tested as keywords that the lexer does not have (`parser.ts:826`, `:1015`). Dead code: `writesShared` in `pure.ts:216`, `checkPresenceStore` in `screen.ts:39`, `void source` and the unused `pureIsClosed` import in `compile.ts`. A program with tests and no screen fails every test with "no screen". A string outside a screen keeps its braces and is not checked (`reject "n {zzz}"`). An `expect` on a missing row says "cannot compare an Option" and not that the row is not there. `examples/register.sky` focuses an input named `search` that does not exist. The effect that `forget` would reach is not shown in the reference.
Fix: each is one small change as named: the key type, a binding or a clear refusal, a cycle check over "contains" without `Option` and `List`, `startsRecord` knowing which names are records, the dead lines deleted, "a program with tests needs a screen" said in the reference or a screen made by default, braces checked everywhere, a message that says the row is not there, and `tell focus` checked against the inputs of the screens.

**I-66. The documents say what the code does not, and leave out what it does.**
The reference's "Declarations" snippet does not compile (`local` and `presence` are only in a screen and `orders` is not declared), and neither does the guide's view snippet (`item` is not bound outside a `for`). No document gives the syntax of `every`, `gate`, `at`, `queue`, `component`, `use ... as`, `secret env/connect`, `.query`, `fold`, `map`, `scroll`, `table`, `cell`, `layer`, `ink paper radius size cap grow`, `input ... live ... else`, the durations, and the operators `!=`, `-`, `*`. Rule 4 says only `forget` removes history and `World.compact` removes events (`journal.ts:207`) with no command that reaches it; reading before the snapshot throws. The reference points at a `migrate` example "below" that is not there. `roadmap.md` lists as next what shipped (the shared `fsync`, `skelpy copy`, running without a clone). CONTRIBUTING lists two of the four browser checks `verify` runs. `/account` is said to show a count and it does not (`limits.md`). A crossing key is "a parameter" in the reference and "Text, Int, or Id" in the roadmap. Rule 10 has no test.
Fix: the code keeps the promise where the promise is the language's (I-26, I-36, I-43); where the document is wrong, it is changed. A test compiles every `sky` block of the README, guide, and reference (a fragment tag skips partial ones) and compares the reference's keyword list with `KEYWORDS`. Compaction either gets a written exception in rule 4 with its reason, or keeps events beside the snapshot, or is removed, since nothing reaches it. Every form above gets a section in the reference. A test for rule 10.

**I-23. The actions of the workflows are pinned by a tag and not by a commit.**
`actions/checkout`, `oven-sh/setup-bun`, `actions/upload-artifact`, `actions/download-artifact`, and `softprops/action-gh-release` are named by a major version. A tag can be moved. The job that publishes is the only one that can write, and it uses the last of them.
Fix: pin each by the commit that its tag points to, with the tag in a comment, and let Dependabot move them. Dependabot is set up (`.github/dependabot.yml`) and opens the pull requests; the commits are not resolved yet because they could not be read from where this was written.
