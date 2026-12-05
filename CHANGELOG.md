# Changelog

Versions follow `major.minor.patch`. The number in `package.json` is the latest release. Work on `main` that is not in a tag is listed under Unreleased.

## [Unreleased]

### Added

- The window opens `wss` on a page served over `https`, and waits longer with each failure to reach the server, from 200 ms to 5 s with a random part, where it opened `ws` always and tried every 200 ms. `scripts/tls.ts` serves the stock example behind a proxy that speaks `https` and checks it in a browser; CI and `bun run verify` run it.
- `tell download "report.csv"(text)` saves the text, and the compiler asks for the name and one `Text`. It saved the name as the content. The gestures are a closed list, `go`, `back`, `scroll "top"` or `"bottom"`, `focus`, and `download`, each with the arguments it needs, and another does not compile.
- `bench/disk.ts` measures a commit with a log on a real file: one that waits for its own `fsync`, and one that shares it. It fails when sharing is slower, or when the log does not give back every commit.
- The server reads `PORT`. The release build checks the programs it made on a free port, signs nothing but publishes `SHA256SUMS`, and publishes only after the Windows and macOS binaries have started on Windows and macOS.
- A log says its `format`, and a version that is given a newer log stops and says which version to open it with, where it read it as a damaged one. A log of 0.2.0 has no format and is read as 1. The `main` logs are format 2, so one is not taken back to 0.2.0.
- A line that the program cannot carry out is refused where it is written, and none is skipped. A write to a field of a shared record, `p.name <- x`, was dropped and answered `ok`: it is written now. A write or a `drop` of any other shape, a record kept in a collection that has no `id: Id`, a row written at another key than its id, an effect called from `allow`, `session` or `close` in an effect, and effects that call each other in a loop do not compile. See What a line may do in the reference.
- The server checks the arguments of a call against the parameters of the effect before anything reads them: how many, and the kind of each, down to the currency of a `Money`, the tags of an enum, the elements of a list, and the fields of a record. A `Text` could be written into an `Int` or an `Id` field by a window that sent one. See What a window sends in the reference.
- A call that committed is not run again when its window sends it again after the server restarted. The id of the call is in the event, and the answer belongs to the person who made it. The answers kept in memory are the last 10000.
- A name means one thing. `caller`, `operator`, and `clock` cannot be made by a program, a name is declared once, and a parameter, a `let`, a loop variable, or a fold variable no longer hides another name that can be seen from there. See Names in the reference. A parameter named `caller` let a client choose its own identity, and `let caller = other` let an effect write two rows, so these programs do not compile now.
- An effect may call a `pure` that reads shared state. The pure reads what the effect has written so far, and the compiler asks the effect to lock what the pure reads, through the pures it calls, as if the effect had read it. Before, such a call did not compile.
- A person can be the same person on another device. `/account` shows a code on one device, and the other types it. A code is 50 bits, works once, and runs out in five minutes. Ten wrong codes from one address and it is told to wait. `/account` can also sign the other devices out. `skelpy dev` and the built servers serve it, and the booking browser check does the whole of it.
- `presence` in a screen is checked: `presence.count` is an `Int`, `presence.cursor` is a `List` of what the other windows put there, and a name that a screen does not put there does not compile.
- The browser checks run in Chromium, Firefox, and WebKit in CI (`BROWSER=firefox bun scripts/browser.ts` runs one by hand).
- A step of a `migrate` that has a step before it reads what that step wrote: a name it did not write, or a kind that does not fit, no longer starts. Every step is checked, not only the last.
- An `input` takes `label "Name"`. The window draws it as a label tied to the input, so it stays when the input holds text and a screen reader reads it as the name. `label` is not a reserved word; a record may keep a field of that name.
- `examples/signup.sky` and `scripts/field.ts`, which opens it in Chromium and checks the label, the hint, and that a refused address sends nothing. CI and `bun run verify` run it.
- A `shared` may say its type: `shared items: List[Item] = []`. The compiler holds the first value, every write, and every read to it, so a collection that nothing writes a record into is checked too.
- In a `test`, `history` (`empty`, `last.name`, `last.who`, `names`, `of`) and `presence` (`count`) are checked: a field they do not have does not compile.
- A mistake in a program is shown where it is. `skelpy dev`, `test`, `build`, `call` and `forget` print every mistake the compiler found in one pass, each with the file, line and column, the line itself, a mark under the word that is wrong, and, for a name, a field, a type, an effect or a pure that is close to one the program has, `did you mean ...?`. They no longer print a stack trace. A program that uses packages shows the place without the line, because the line may be in another file.
- The kinds of a program are checked when it loads. A `Text` written into an `Int`, a record with a field missing or one it does not have, a `Money[usd]` where a `Money[eur]` is asked for, a condition that is not a `Bool`, an operator on kinds it does not work on, a call with the wrong number or kind of arguments, a tag of another enum, a name or a type that is not declared, and two kinds of row in one collection no longer start. The message names the line and the two kinds. A name whose kind the program does not fix is open and is not refused. The reference says what is checked and what is not.
- `x is some(found)` names what `x` holds for the rest of an `and` and for the block of an `if` it guards, so `allow orders[id] is some(held) and held.owner == caller` is false when there is no row, where `allow orders[id].owner == caller` failed with `unavailable`. `and` and `or` stop at the side that decides.
- `effect place(total: Money[eur]) -> Id` says what the effect gives, and the compiler checks the line that gives it. Before, the type after `->` on an effect was read and dropped. A call of an effect that does not say has the kind of its result line, and one with no result line is open.
- A message name is a type: `effect take(credit: Credit)` takes what `Credit(order)` makes, which is a row with the fields the message lists. `Credit(orders[id])` is checked to be made from an `Order`, and `credit.hidden` is refused when `hidden` is not listed. A message passed as `Text` no longer compiles.
- The last step of a `migrate` is checked to make the record as it is now. `stop`, `tell go`, and `forget` are checked like a call: `forget` names a person by `Id`.
- `Bool` is in the table of types.
- `<` and `>` order two `Money` of one currency.

### Changed

- A row that may be missing, `orders[id]`, and its fields are Options, and an Option is not added, ordered, or compared. `orders[id].total + 1`, `orders[id].total <- orders[id].total + 1`, and `allow orders[id].owner == caller` do not compile. The row is named with `if orders[id] is some(held)`, and `allow orders[id] is some(held) and held.owner == caller` is the check of an owner. An `expect` still reads `orders[id].total` as the field. These ran before and failed with `unavailable` when the row was not there.
- A `pure` that names something its caller has, such as a `let` of the effect, no longer compiles. It used to fail when it ran.

### Fixed

- A name that a program runs was not looked up where it was written: a button, an input, `after`, `stop`, `else`, and `every` could name an effect that does not exist or a pure, `go` a screen that does not exist, a button `=` a shared value or a misspelt local, `tell focus` an input no screen has, a method could be any word, a flow could be read in an effect, and `every 0.ms` never ran. Each is refused where it is written, with the nearest name. `examples/register.sky` focused an input it did not have, and now has it.
- A call was run by where it was written and not by what it named: `let x = pure()` failed `unavailable`, and an effect inside an expression, `n <- two()`, failed at run time every time. `let` gives a pure's value and an effect's result, and an effect anywhere but a line of its own or the whole of a `let` does not compile.
- A window could send a value that only the server makes, `forgotten`, which poisoned a shared value, or another person's `personal` mark, and a record with fields left out, which was stored as a row without them. These are refused from every caller but the clock, which delivers what this server made, and a record has all its fields and names its own record.
- Two effects that wrote one row could run at once, and `locks` of a collection did not keep its row writers out, so a deposit could be lost. A row is held alone and its collection with an intent: two calls on one row take turns, calls on different rows still run together, and `locks` waits for both.
- Two calls from windows in the same tick could leave a lock held for good, and its name answered `busy` from then on: the server kept one set of held locks and the second call replaced the first. Each call that keeps what it holds gives back its own.
- A server made by `skelpy build` kept no log, so a restart lost every commit and every person; `build` worked only from a checkout of this repository, and the released command always failed; and a program with packages, or with `app.css`, did not run or was served without its styles. A built server is now the `skelpy` command of its system with the program after it, carrying its source, styles, lock, and the packages it uses, checked when it is built. It keeps `<name>.sky.log` beside itself or under `--data`. The release builds its stock server with the command it has just compiled, and checks on Linux, Windows, and macOS (arm64 and x64) that a bought item is still bought after a restart.
- Two processes could write one log: `skelpy call` while `skelpy dev` ran answered `ok` and its commit was overwritten, or the log no longer loaded. A log has one writer, which holds `<log>.lock`; a second server stops and names the process that has it, and `call`, `forget`, and `copy` ask the running server on a loopback route with the token in the lock. `skelpy restore <copy> <file.sky>` puts a copy back when nothing holds the log and the copy loads.
- `skelpy forget` always answered `unavailable`: it called an effect named `forget`, which no program can declare. Every program now has that effect, the `forget` statement behind `allow caller == operator`, so the command commits as one event, and it takes an Id of exactly 32 hex digits where it padded or trimmed whatever it was given.
- `forget` left the SHA-256 of a forgotten value in the hash of a crossing, which a guess could match, and the bytes of a frame cut by a crash in a `.tail` file in plain text. A person's values enter a hash sealed with a key of that person, which the log keeps and `forget` deletes, and a cut frame is trimmed and kept nowhere.
- Quotas were totals for life: an `every` stopped for good after 10000 runs, a person who had scheduled 100 jobs of `after` could schedule no more even after they ran, and the 101st new visitor from one address was refused until a restart, which behind a proxy was every visitor. A quota is a rate that fills again each hour, the clock and the gates are not charged, the jobs of `after` that count are the ones waiting, and a socket is let in while its address holds fewer than 200 open and its person fewer than 16, so one cookie no longer holds any number of sockets.
- One message that neither its effect nor its `else` took blocked every message of the program and ran again at every commit. Order is kept within an intent; a message that is not taken waits with a growing delay, up to an hour, and the others go on. A job of `after` that the clock ran and that was refused for good was dropped in memory and ran again after a restart; the clock now writes an event of it that changes nothing, so memory and the log agree. A job that is `busy` waits and runs again.
- A call that committed ran a second time when its window sent it again after 10000 other answers had pushed it out of memory. Every committed call is indexed to its event, the answer is read from there, and a call whose event a compaction replaced is answered `unavailable` and not run; the snapshot keeps those calls.
- Time was the count of commits: `every` and `after` never fired in a running server, an `after 60.min` ran after 3600 commits, and the times in a log were in 2023, so `--at` showed the wrong state. An event has the time of the server's clock, made later than the one before it; a timer runs what falls due, and an `every` that fell due while the server was down runs once. `now` in an effect is the time of its event, a `Time` moves by milliseconds (`h.made + 10.min < now`), and `10.min` is a number of milliseconds in any expression. An operator stamp is checked against the clock, so `skelpy call --remote` is no longer always `forbidden`. Tests keep `at` as their clock.
- `Int` and the cents of `Money` were unbounded in memory and wrapped to 64 bits in the log, so a balance changed sign after a restart. A result outside 64 bits ends the effect with `reject unavailable` and nothing written, a division by zero does the same with its own line in the server log, a literal that is too large does not compile, an argument outside the range is refused from a window and from `skelpy call`, and the codec refuses to write a number it would wrap.
- A `secret` parameter was whatever the window sent, so a window chose which database an effect read. It names a declared secret, the server gives it, and a call does not pass it. A secret has a type of its own: it is queried or verified (`pin.verify(code)`, a new constant-time compare) and is not stored, compared, combined, shown, or read by a screen, where before only `x <- secret` was refused and `allow pin == secret` failed at run time. An effect that queries a secret and writes shared state does not compile, as the guide always said.
- A `personal` value reached other windows in plain text: in a view that listed it, and in a row copied whole into a shared value. A window receives a person's value only when the window is that person's, and every other window receives it sealed, wherever it travels. A caller cannot file a value as someone else's (`personal b of who` needs `allow caller == operator`), and no `allow` of an effect, a view, or a message reads a personal value, since its answer is seen by whoever asks.
- Every shared value that is not a collection was sent to every window, and so was every flow, whether its screen read it or not: a code that an `allow` compares with reached every window. A window receives the flows and shared names its screen reads, through the pures it runs too, and of a shared record only the fields it reads (`config.fee` sends `fee`).
- A flow without `as View` sent whole rows to every window, hidden and `personal` fields included, and the `allow` of a view was never evaluated. Every flow names its view, a row is sent only when its view's `allow` holds for the window, a view must say `allow` and name a record and fields it has, and a screen reads a flow only when its view is in `sees`. A flow written without a view does not compile.
- A window could be the operator, someone else, or a shared value with one `assign` frame: the server kept any name with any value and put the window's names over `caller`, `operator`, and shared state in an effect. A window sets only a `local` or a `presence` of its screen, of its kind, at most 64 KiB, and anything else closes the socket. An effect does not read what a window keeps. `presence caller = 0`, a presence with a shared name or the name of a local, and an effect `=` of another kind than the screen's do not compile.
- The release workflow has run by hand once and passed: tests on Linux, Windows, and macOS, the build of all four binaries, and the Windows and macOS binaries started on their own systems. Dependabot now watches the actions of the workflows.
- In an effect, `n = 5` wrote the shared `n` without going through `<-`, and `zzz = 2`, or `=` on a `let`, made a `local` of that name in the caller's window, so a misspelt local was never reported. `=` changes a `local` or a `presence` of a screen and nothing else, and the other forms do not compile.
- `tell focus` with a name that holds a quote threw in the window. The input is found by comparing its name.
- A package could write outside the folder of the program: a name of a file or of a package with a path in it, in a manifest that was fetched, was joined onto `packages/` as it came. A manifest is checked whole now, and a file that is too large is refused.
- Installing a package again kept the files of the version before it, so the hash in `sky.lock.json` no longer matched and the program did not start. The folder is replaced.
- A quota or the limit on wrong link codes could be reset by sending an `x-forwarded-for` header. The address of the socket is used, and the header only when `SKELPY_TRUST_PROXY=1`.
- A frame that is not a value, a path or a cookie that is not text, and an `Origin` that is not a URL ended in an unhandled error. They are refused. A screen that does not exist is 404, where it was 200.
- `skelpy call` gave a `Money` argument in small letters, which no program compares equal to `1000 eur`.
- The cookie was `Secure` on `http://localhost`, which WebKit does not keep, so every request there was a new person. It is `Secure` everywhere but on the machine itself.
- **After a restart the numbering of commits and the clock went back to where the log was last written whole**, so two commits could have the same `seq` and a time before the one that came before. They go on from the last commit.
- **A person who first came after the log was last written whole lost their identity at a restart, and the next new visitor could be given it.** Both then read and wrote the same rows. A visitor is now one frame at the end of the log, so a restart gives everyone the same `Id` and a new visitor never gets one that was given.
- **`Id.new()` could give an identity that a row already had after a restart, and the new row replaced the old one.** Each commit now says the next identity to give, and a log from before that is read for the largest one it holds.
- **A `gate` added to a program that already had a log was given an identity that a person might hold**, so that person could call what only the gate may. A gate the log does not know gets an identity nobody has.
- The log kept the cookie token of every person as it was, so a copy of the log was a way into their accounts. It keeps a hash. A log from 0.2.0 opens and is written again with the hashes at its next commit.
- The `hint` of an `input` was never drawn in the browser. It shows under the input when what is typed is refused, and the input is marked `aria-invalid` and tied to it with `aria-describedby`.
- A `check` could not see what was typed: its pure took no parameter and a name of the screen was unknown to the compiler. It takes the typed `Text` now, and the compiler refuses a pure of another shape.
- A pure that a window runs, a `check` or a preview, failed with `unknown name` when it held a method such as `contains`, an `if ... else` value, or an amount such as `5 eur`, because the wire did not carry them. They are carried now.

## [0.2.0] - 2026-12-04

### Added

- A crossing is `after 0.ms apply(intent) key intent else undo(intent)`. The key is `Text`, `Int`, or `Id`, kept with a hash of the arguments. The same key and the same arguments do not commit the sending effect again. The same key with different arguments fails and runs `else` once. Messages from one effect run in source order. `else` also runs when the later effect rejects.
- An effect that reads or writes two rows does not compile, including a call that touches a second row. A call on the same row is the caller's transaction.
- A `message` lists the fields that may cross. It is not a `view`. A `personal` field keeps its mark.
- `replica listed of price = 5` is a copy. It cannot be written where the current `price` is required, compared with `price`, renamed with `let` and then written back, or sent with `after`.
- `forget` clears a `personal` value on this log, including a message that has not been delivered. A copy already committed on another log is deleted only after that log confirms. Until then `forgotten caller` is false. A node that never answers leaves it false. `skelpy copy` is not rewritten.
- A crossing can commit on a second log. The sender keeps the message until that log has the key. Two senders do not share one queue.
- `skelpy call open_slot booking.sky 19:00 4` passes arguments to the effect, one word for each parameter: `Text`, `Int`, `Money` in minor units, and `Id` as 32 hex digits. `skelpy test` with no file also runs the programs under `projects/`.
- In a `test` block `as operator` calls the effect as the operator, so an effect with `allow caller == operator` can be tested.
- A `let` that binds `Id.new()` can be a crossing key. A key names one intention, and a fresh `Id` is a new one.
- `is some` with no name asks whether an Option holds a value, as `is none` asks whether it does not. `is some(found)` still names what is in it. Comparing a missing row's field fails with a message that says what to write.
- `input name placeholder "Your name"` shows its text while the input is empty. `check`, `hint`, and `placeholder` come in any order. `placeholder` is a keyword now.
- An effect can call a `pure` that depends on its arguments alone, and so can a pure that it calls. A test can call any `pure`. A pure sees its arguments and the shared state, and not the names of the one that calls it. A pure that reads shared state in an effect fails to compile with `reads shared state: read it in the effect and pass it in`.
- A flow with `where field == something`, where the right side depends on the caller, a parameter, or shared state, finds its rows through an index on that field instead of testing every row for every session. `flow mine(bookings) ... where id == caller` with 300 sessions and 8000 rows takes 10 ms a commit, where it took 1090 ms, and 13 ms with 32000 rows. The index is carried from one list to the next by the write, as the places of rows are, and is built again only after a write that it cannot follow. Rows are tested once with one scope, not with a copy of the environment each.

### Changed

- A log event records each written row, the collection and the id with the value before and after, and leaves untouched rows out. A scalar write stays a scalar before and after. An older event that stored the whole collection still loads.
- `locks` on a collection remains a read of every row on one log. It is not a per-row operation.
- A write by index finds its row by a place that is kept with the list, and not by reading the rows. With 8000 rows, an update of the last one went from 1.5 ms to 0.16 ms. The result is the same. A list of fewer than 32 rows is still scanned.
- A log is read in one pass, and each collection is followed by id. A row patch used to be applied to a copy of the whole collection, so a log of n events took time in proportion to n squared: 8000 events took 6.9 s to load, and the state at an earlier instant took 4.9 s. They now take 0.15 s and 0.02 s. The state is the same.
- A read `orders[id]` and a `drop orders[id]` find their row by the places kept with the list, as a write does. A drop keeps the places of the other rows, and a drop and a write again at 8000 rows went from 5 ms to 0.2 ms. A row update to 300 windows costs the same with 500 rows or with 8000.
- `forget` clears a person where the index of marks says they are, and no longer reads every event and every row. With 8000 rows it went from 50 ms to 0.2 ms. What it clears is the same, and a test now looks for the person's words in the log, the state, the messages, the pending jobs, and the snapshot without using the index. An event's result and its declassify are in the index too.
- A crossing key is scoped to the effect it calls. `take` with the key `anna` and `confirm` with the key `anna` are two keys, where they used to collide and run `else`. To one effect the same key with other arguments still fails. Two `after` in one effect may share a key value if they call different effects. A log written before this keeps its keys, and loads and delivers as before.

### Fixed

- A `stock-*` server from a release stopped at once with `missing runtime.js next to the server`, because only the binary was published. `skelpy build` now puts the browser client inside the server it makes, so the file runs alone. `skelpy build file.sky --host` compiles for this machine only. The release and CI both run `scripts/release.sh`, which builds the command and the stock server and starts both to ask for the page and the client.
- A call that writes the same row as its caller keeps both updates in one commit. A `reject` after the inner call leaves the row and the log as they were. The compile error says `must lock`.
- A hidden field, `Id.new`, or a division of money is rejected inside `if`, `at`, `forget`, and a screen `local`, the same way as on the outside of the expression. An index or a personal value buried in a call or an `if` still demands its lock or its personal field. `declassify` inside `at` still needs a fold. A component argument is substituted inside `fold` and `map`, and a `secret` stored inside `at` does not compile.
- `forget` commits with its effect. A `reject` leaves the marked values in place, and a write in that same effect is cleared too. A value wrapped in `some`, and a timer that has not fired, are cleared the same way as a message that has not been delivered. A personal field cannot be passed to `after` once its mark has been stripped.
- A commit no longer walks the whole log. Its cost stays flat as the log grows, where it used to grow with the number of events (0.25 ms at 200 events, 5.3 ms at 6400). A program with no `personal` field skips the walk of marks altogether.
- A commit with `personal` fields no longer reads the rows it did not write. It seals, diffs and marks only the rows that changed, and a key for an `Id` is computed once. With 4000 rows a commit went from 51 ms to 0.1 ms, and it stays about flat as the collection grows.
- The 64 KiB cap on a patch counts what a commit writes, which is the changed rows of a collection. It used to count the whole collection, so a collection of about 600 rows with a `personal` field refused every write with `unavailable`. A single write above the cap is still refused.
- A patch carries every collection that a chain of crossing commits wrote. A window used to receive only the last commit of the chain, so the seats that `take` changed did not move until the page was reloaded.
- `forget` sends the collection it cleared to the windows, on this log and when the deletion comes from another one. The window of the person who asked used to keep showing the name until a reload.
- A screen `local`, a `for` variable, a `presence`, or a screen parameter may share the name of a hidden field. `item.phone` is still refused.
- A tag at the end of a condition, `if state == Paid {`, is not read as a record. A record literal still needs a field after the brace, or none.
- A failed `expect` in a program test shows the expression, `expected orders[anna].state is Paid`, and not only its kind.
- An effect that calls another effect keeps the `after` it recorded. A `replica` cannot be renamed through `if` or a list, or compared inside `let`.
- The account token stays in the cookie. It is not written into the patch.
- `forget` still holds after the log is compacted and loaded again. `forgotten caller` stays true after that load. The result of an effect cannot carry a personal field out of its mark.
- A crossing inside `if` is checked the same way as one at the top of an effect. A field taken from a row cannot cross without a `message`.
- Message order on a second log still holds after that log is loaded again.

## [0.1.1] - 2026-12-04

### Added

- The release publishes the `skelpy` command for Windows, Linux, and macOS. The browser client is inside that file. `stock-*` remains the stock example, not the command.
- `skelpy copy` writes the log to another file and `fsync`s it. `forget` does not rewrite that copy.

### Changed

- Commits that are ready in the same turn share one `fsync`. The acknowledgement is sent after it.
- When a patch does not depend on who is looking, it is built once. Sessions that share the screen, the mode, and the scroll share one encoding of it.

## [0.1.0] - 2026-12-04

### Added

- First public release. The stock example is a standalone server for Windows, Linux, and macOS. Those binaries are the example, not the `skelpy` command.
- One program for the screen and the server: `shared`, `effect`, `allow`, screens, views, the append-only log, and `skelpy dev`.

[Unreleased]: https://github.com/the-profs/skelpy/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/the-profs/skelpy/releases/tag/v0.2.0
[0.1.1]: https://github.com/the-profs/skelpy/releases/tag/v0.1.1
[0.1.0]: https://github.com/the-profs/skelpy/releases/tag/v0.1.0
