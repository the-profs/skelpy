# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `02a3e9e`. What that pass did not read: the browser client beyond its output sinks (none write HTML), the benchmarks, the release workflow, and replicas and crossings under a crash in the middle of a commit.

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

## Low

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
