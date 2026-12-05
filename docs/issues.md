# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `02a3e9e`. The pass covered the compiler, the runtime and its log, the HTTP server and the account routes, the packages, the browser client, the benchmarks, and the release workflow. It did not read every line: `src/client/main.ts` was read for output sinks and for what it sends, not for every layout rule, and the benchmarks were read, not rerun on other machines.

## Causes

Many entries below share a cause. Fixing the cause may be better than fixing each entry, and may change a rule, so decide on the cause first.

| Cause | Entries | What it points to |
| --- | --- | --- |
| The server trusts what the client sends, and has no one place that checks it | I-01, I-05, I-10, I-11, I-16, I-17 | One boundary that reads a client message against the program: arity and kind of every argument, the real address of the socket, and a bounded, caught decode |
| The checker has no discipline of names | I-02, I-03, I-07 | One pass that declares each name once, reserves the names the runtime binds, and forbids shadowing, so an identity cannot be renamed |
| A statement the runtime does not handle is skipped, not refused | I-06, I-08, I-09 | `runStmts` and the checker agree on a closed list of shapes, and what is outside it is an error at compile time and a throw at run time |
| Input from outside the repository is used as a path | I-04, I-13 | A package name and a file name are validated where they are read |
| The deployment is assumed to be a laptop | I-15, I-21, I-22 | `wss` when the page is `https`, the cost of a commit measured with the disk, and a release that is signed and run on each platform |
| The docs say more than the code does | I-14, I-21 | A claim in a doc names the test or the benchmark that holds it |

## High

**I-01. The arguments of an effect are not checked against its parameters.**
`World.call` binds `args[i] ?? NONE` and goes on. The window and the HTTP path pass what the client sent. `effect say(t: Text)` called with an `Int` or a `List` stores it in a `Text` shared, and `request(slot: Id, ...)` in `projects/booking` called with the text `"notanid"` writes `slot: notanid` into a booking. A missing argument is `none`, and an extra one is ignored. A `personal` argument is safe: the server puts the caller back as its subject.
See: `world.call("say", "anna", [vint(5)])` returns `ok` and `note` holds `5`.
Fix: before the `allow` runs, check the count and the kind of every argument against `fn.params`, with the same rule `fits` uses at compile time, and refuse with `unavailable`. A `Money[eur]` must be `eur`.

**I-02. A parameter, or a `let`, named `caller` or `operator` replaces the identity.**
`effect e(caller: Id) { allow caller == operator ... }` compiles. The parameter is bound after `caller`, so a client that sends the operator's `Id` passes `allow`.
See: `world.call("e", "anna", [world.operatorId])` returns `ok`.
Fix: refuse `caller`, `operator`, and the other names the runtime binds as a parameter name, a `let`, a `for` variable, a `local`, and a pattern name, with an error at the name.

**I-03. `let caller = other` walks around the rule that an effect touches one row.**
The checker names a row by the word it is indexed with. After `let caller = other`, `rs[caller]` is the row of `other` and is still counted as the caller's row, so an effect that writes `rs[caller]` and then `rs[caller]` again writes two rows and compiles. It follows from I-02 and goes away with it, but it needs its own test: the rule is the transaction.
See: `rs[caller] <- ...`, `let caller = other`, `rs[caller] <- ...` compiles and commits both rows.

**I-04. A package can write outside the program's folder.**
`addPackageUrl` joins `manifest.name` and every name in `manifest.files` onto `packages/` without checking them, so `"files": ["../../../x.sky"]` writes beside the program, with the text the server sent. The local `addPackage` and `resolveProgram` use the same names.
See: a server whose `sky.json` lists `../../../escaped.sky`, and `skelpy add` of it. The file appears two folders above `packages/evil`.
Fix: a package name is `[a-z0-9_-]+`, a file name is its own `basename` and ends in `.sky` or `.css`, and the manifest is refused otherwise. Check the same names when a lock file is read.

**I-15. The client always opens `ws://`.**
`src/client/socket.ts` builds `ws://${location.host}/live`. A page served over `https` is not allowed to open it, so the window never connects. The server marks the cookie `Secure` on every host that is not a loopback name, which means a program that is not on `localhost` has to be on `https`, and there it does not work.
Fix: `wss` when `location.protocol` is `https:`, and a browser check that serves the page behind a TLS proxy.

**I-16. A repeated call is run again after a restart.**
`world.memo` holds the outcome of a call by its id, in memory. The window sends the same id again when its connection returns, which is how a lost answer is made safe. After the server restarts the memo is empty, and the same id runs the effect a second time. A booking, a payment, or a counter is done twice.
See: `world.call("bump", "w1", [], undefined, "call-1")`, restart on the same log, the same call again. `n` goes from 1 to 2.
Fix: write the call id, with the caller, into the event, rebuild the memo from the log when it is read, and keep the 10000 most recent.

## Medium

**I-05. The address of a caller is taken from `x-forwarded-for`.**
`world.admit`, and the limit on wrong link codes, key on the header when it is there. With no proxy in front, a caller sets it to anything and has a fresh quota and a fresh count of failures every time.
Fix: use the address of the socket, `server.requestIP(req)`, and read the header only when `skelpy` is started with a trusted proxy.

**I-06. A write to a field of a shared record is dropped without an error.**
`shared p: P = P { ... }` and `p.name <- "b"` returns `ok` and `p` is unchanged. `runStmts` handles `path <- x` for a name and for `rows[id]` and `rows[id].field`, and has no case for `name.field`.
Fix: write the field and keep the record's kind, or refuse the line at compile time. Writing it is the better one, since `rows[id].field <- x` already does.

**I-07. A name can be declared twice.**
Two `shared n`, two `effect e`, two `screen S`, a parameter given twice, a field given twice in a `record`, and an `effect` and a `pure` of one name all compile. The second shared wins, the last argument wins, and a call finds the effect before the pure. `enum` already refuses a tag twice.
Fix: one error at the second one, naming the line of the first.

**I-08. A record kept in a collection does not have to have an `id`.**
`record P { name: Text, age: Int }` in `shared ps: List[P]` compiles, and `ps[i] <- P { ... }` writes a row that no key finds. `drop ps[i]` then drops nothing and says `ok`.
Fix: a record that a collection holds says `id: Id`, and the write of a record literal to `rows[k]` checks that `id` is `k`.

**I-21. No benchmark runs with a disk.**
`bench/commit.ts`, `personal.ts`, `fanout.ts`, and `mine.ts` use a `World` that has no log, so none of the costs in [limits.md](limits.md) includes a write or an `fsync`, and the sentence that commits share one `fsync` is not measured at all. CI holds a ratio, not a time.
Fix: run each benchmark once with `attachLog` on a real file, and put both numbers in `limits.md`.

## Low

**I-17. A call id is not tied to a person.**
The memo is keyed by the id alone. A window that sends another window's id gets that window's answer. The ids are random and long, so this is not a way in today, and it is the same cure as I-16.

**I-18. `tell download` writes its argument as the name and as the content.**
`socket.ts` sets `link.download = arg` and `new Blob([arg])`. A file named `report.csv` holds the text `report.csv`.
Fix: decide what `download` takes, a name and a text, and say it in the reference.

**I-19. The window reconnects after a fixed 200 ms, with no limit.**
After a restart, every window comes back in the same instant and again every 200 ms until it connects.
Fix: back off with a random delay, up to a few seconds.

**I-20. `tell focus` builds a selector from the program's text.**
`querySelector(`[data-name="${arg}"]`)` throws on a name that holds a quote. The text is the program's and not the caller's, so this is a crash of one handler.
Fix: look the element up by comparing `dataset.name`.

**I-22. The release is not signed, and what it builds is not all run.**
The release job builds four platforms and runs the Linux one. The Windows and macOS binaries are published without being started. No checksums are published. `softprops/action-gh-release` is pinned by a tag, not a commit, in a job with `contents: write`. `scripts/release.sh` serves on port 4173 and fails if it is taken.
Fix: run each binary on its own platform in the matrix, publish a `SHA256SUMS` file, pin the actions by commit, and pick a free port.

**I-09. `allow` may call an effect.**
`effect e() { allow f() ... }` where `f` is an effect compiles. What it does when `f` writes is not checked here.
Fix: find out. `allow` should read and not call an effect.

**I-10. A bad frame, a bad path, or a bad `Origin` is an unhandled error.**
A binary frame that does not decode throws out of the socket handler. `/screens/%E0%A4%A` and `Origin: null` throw in `fetch` and answer 500 with a stack trace in the log. The server stays up.
Fix: catch them where they are read, close the socket on a bad frame, and answer 400 and 403.

**I-11. `/screens/<unknown>.bin` answers 200.**
Fix: 404 when the program has no such screen.

**I-12. An effect that calls itself overflows the stack of the interpreter.**
`effect e() { allow anyone ... e() }` fails with `unavailable` after a `RangeError`, and the state is kept. It works, and it is slow and noisy. The checker already knows the call graph.
Fix: refuse a cycle of effect calls at compile time.

**I-13. A log written by `main` is opened by 0.2.0 without a word.**
`main` writes `account` frames and the hash of a cookie. 0.2.0 reads the file and does not cut it, and what it makes of the people in it is not checked.
Fix: check it, and say in the changelog of the next release that a log is not taken back to an earlier one.

**I-14. The roadmap says some of `main` is in 0.2.0.**
`docs/roadmap.md` says the domain work "is in 0.2.0" and that a second device is linked at `/account`. Linking is in Unreleased.
Fix: say what 0.2.0 has and what it does not.
