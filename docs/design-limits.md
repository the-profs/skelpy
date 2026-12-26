# Design limits

**What this file is.** The rules Skelpy keeps on purpose. Each one forbids something that would be easy to allow, and each one is a reason the language is worth using. Together they are the contract of the language: a program can rely on them, and a change to Skelpy is checked against them.

**What it is not.** These are not bugs and they are not things waiting for time. They are never "resolved". A rule here is lifted only by deciding that Skelpy is a different language, and that decision is written in this file, with the reason, in the same commit.

| File | What it holds | Is it ever lifted? |
| --- | --- | --- |
| `design-limits.md` (this file) | Rules that make Skelpy what it is | No. A change needs a change to the language, and a reason written here |
| [`limits.md`](limits.md) | What is not built yet or not fast enough yet | Yes, and the line is deleted |
| [`issues.md`](issues.md) | Known mistakes | Yes, and the entry is deleted |

Each rule says what it forbids, why, and what would break if it were lifted. If you are about to "fix" something that looks like a limit, find it here first.

## Transactions

**1. One effect, one domain, one transaction.**
*Forbids:* an effect that reads or writes two rows (two identities) does not compile, unless they are one domain. A transfer from one row to another, or a call to an effect that touches a second row, is a crossing and is written as one. Rows that are one thing are one domain by declaration, `record Line of Order`, and an effect that works in one, `locks orders[order]`, reads and writes the order and its lines in one transaction ([domains](design/domains.md#domains-of-several-rows)). So are the rows of a collection an effect holds whole: `locks accounts` lets one effect move an amount from a row to another, and its cost is said by the word, since the calls that hold the collection run one after another and it is kept on one node. Changed with C3 of the [foundation roadmap](foundation-roadmap.md) on 18 December 2026; before, a row was the domain, and an order with its lines a chain of messages.
*Why:* a row is the unit that has one log and one commit. The guarantee "one event, or nothing" is simple enough to state, test, and keep.
*If lifted:* a transaction would span rows, so rows could not be moved to separate machines, and the guarantee would need locks or two-phase commit.
*One case is one transaction of several rows:* in a program that keeps organisations apart, an effect `outside tenant` that makes an organisation writes it with its first rows, each with a new `Id` and saying it is of that organisation. They are all the new organisation's, which nothing else reaches before the call commits, so nothing waits on them and they stay together wherever the organisation is placed. Without it, the person who makes an organisation is not its member until a message is taken, and cannot work in it at once. In the same way, an effect that makes a row writes its first ties with it, the rows of a relation of its record ([relations](design/relations.md)), each with a new `Id` and naming it: a row's ties are kept with it, so the project and its owner's membership are one transaction, and the person who opens a project is its owner when the call returns.

**2. A crossing is a later effect, and delivery is at least once.**
*Forbids:* pretending that two rows commit together. The first effect commits its own writes and the message. A later effect applies the result. The key and a hash of the arguments make it run once. The same key with other arguments fails and runs `else`.
*Why:* between rows the outcome is eventual, and the language says so instead of hiding it.
*If lifted:* a program would read a state that never existed on any one row.

**3. An effect appends one event, or nothing.**
*Forbids:* a partial effect. A `reject`, a failure, or a crash leaves no trace in the state.
*Why:* the log is the truth, and a reader of the log can replay it.

**4. The log is append-only and sealed, and only `forget` or the retention a program declares removes anything from it.**
*Forbids:* editing, reordering, or deleting history for any other reason. Old segments are moved to the archive, each sealed in a chain by the hash of its file and the link of the one before, whose last link the root holds, so a segment changed, removed, or put back in another order, or a chain cut back, is told by `check --log`. A program may say how long its log is kept, `log keep 2.years`, never less than 30 days: the events of the archive older than that are removed only when they hold nothing of a person's that still opens, and the chain says each removal. A `forget` does not write the archive again: it deletes the person's key, so their values there read as forgotten ([the archive](spec/log.md#the-archive)). Changed with C5 of the [foundation roadmap](foundation-roadmap.md) on 18 December 2026; before, the log was kept whole for ever, and only `forget` removed anything from it.
*Why:* a state can be rebuilt at any instant the log still holds, and a copy can be checked against the log. There is no compaction: nothing but `forget` and a retention shortens the log, and a log that a compaction of an earlier build shortened is refused.

## What crosses to a screen

**5. A screen reads only what a `view` lists.**
*Forbids:* a screen, a flow, or a `message` carrying a field that its view does not name, and a total of a flow on a screen that reads one. A field the view lists `to` a person, `note to author`, reaches only that person's window, and one it lists `to` a relation of its row, `note to course.teachers`, only the windows of the people the relation ties to that row; a flow neither filters nor sorts by either. This is checked by the compiler, not by a filter that someone must remember.
*Why:* a hidden field cannot reach a window by a mistake in the program.
*If lifted:* every program would need to filter its own output, and one forgotten line would leak.

**6. A `secret` is never stored, shown, or sent.**
*Forbids:* writing a secret, or anything made from it, into the state or the log; comparing or combining it with anything but by `verify`; a screen that reads it; a caller that chooses which secret an effect gets; and an effect that queries a secret, or asks a model or a service, after it writes shared state. An effect may ask and then write: the wait comes before its transaction, it holds no row while it waits, and what came back is kept in its event, an answer about one person as that person's, so a replay never asks again. Another effect does not call an effect that waits, the `else` of a message and the `then` of a write to a database do not run one, and a gate does not. Changed with C4 of the [foundation roadmap](foundation-roadmap.md) on 18 December 2026; before, an effect that asked wrote no shared state, and gave what it read to a second effect with `after`. Changed again in its review, on 25 December 2026: a message with a key runs an effect that asks, and runs again while the system does not answer; before, no message ran one.

**7. A `personal` value always belongs to someone, and it is fenced.**
*Forbids:* a `personal` value without a subject, one that carries another person's subject, one that leaves through a view that does not list it, one that a caller files as someone else's other than by writing it into that person's row, where the effect's `allow` lets it write, and an `allow` that reads one. What a call was given, gave back, and was answered is kept in the log as the values of the people it wrote of, over every effect it called, so `forget` clears it there too; what an effect files from a message is declared personal where the message is taken, and is never a message's key. A condition on a person's value is followed as the value is: on someone else's, a branch does only what is that person's, and nothing another learns it by ([design](design/personal.md#what-a-condition-tells)). A field is personal as its record declares it, and a value of a record that holds one carries it: comparing two such values reads what is personal in them. A window receives a person's value only when it is that person's, or when a view that says a purpose the value is kept for shows it `to` someone else, the person a field of its row names, `name to teacher`, or the people a relation ties to the row, `name to course.teachers`; every other window receives it sealed, in a flow, a shared value, or a record inside one.
*Why:* `forget` needs to know whose each value is, and a person's value reaches someone else only for a reason the record of processing says, with who receives it.
*Changed:* until 5.2 a person's value reached its subject alone, so a teacher could not read the names of the class they teach. Whom it reaches besides is said in the view, for a purpose, and `skelpy processing` lists them; the value stays the person's, sealed for every other window, and `forget` clears it for all of them.

**8. `declassify` publishes a `sum`, a `count`, or a `mean` of at least the rows it says, five unless it says another number and never fewer than three, and a new one only when that many rows differ from every earlier one of the collection, or none.**
*Forbids:* a "total" that is really one person's value: a `fold` that keeps the last or the largest value, a `first()`, a `find`, or a `max_by`, a sum that one row makes more than half of, a body that tests an `Id` or reads what the call brings, two totals of a collection that differ by fewer rows than it says, whichever lines release them, which say those rows by their difference, and a number below three, `declassify(total, 2)`, which does not compile ([bound](errors.md#bound)).
*Why:* an aggregate of a few people, or the difference of two aggregates, can be read back to one of them. The language adds the rows up itself, so no body picks one out, and each release keeps the rows it counted, by the collection and not by the line. It is a threshold and no proof that nobody learns anything: [what it does not promise](design/personal.md#what-declassify-lets-out) is said in the design. How few is too few depends on who reads the total, so the program says it, `declassify(total, 10)`, and `skelpy map` says the number of each; below three, a total is one person's to anyone who knows the others. Changed with C6 of the [foundation roadmap](foundation-roadmap.md) on 18 December 2026; before, the number was five for every program.

## Who is who

**9. The server is the truth. A screen only previews.**
*Forbids:* a window that decides. A `pure` may run in the window as a preview, and it never commits. Only an `effect`, on the server, writes.
*Why:* a window can be altered by the person who holds it.

**10. `allow` comes first, and nothing is allowed by default.**
*Forbids:* an effect that does not begin with `allow`. A call that fails `allow` changes nothing.

**11. A name means one thing.**
*Forbids:* a program that makes `caller`, `operator`, or `clock`, a name declared twice, and a name made inside an effect, a pure, a screen, or a test that hides another name that can be seen from there. The one exception is `effect charge(db: secret)`, which asks for the secret `db` on purpose. A local is declared again by a `let`, `let total = total + line.price`, as in Rust: the compiler gives the new one a name of its own, so every rule read from names reads the local each line means. Changed with C2 of the [foundation roadmap](foundation-roadmap.md) on 17 December 2026; before, a `let` did not hide a local.
*Why:* `allow caller == operator` is only a guard if `caller` is what the server knows, and a rule such as "one effect, one row" is read from names. If a name could change its meaning in the middle of an effect, no rule read from names could be trusted.
*If lifted:* a parameter named `caller` lets a client choose its own identity, and `let caller = other` walks an effect into a second row.

**12. The server checks everything a window sends.**
*Forbids:* an effect that runs on an argument that is not of the kind its parameter says, a window that sets a name its screen does not keep or a value of another kind, a name a window keeps that an effect reads, a call that is run twice because its answer was lost, and a quota that a caller can reset by naming itself.
*Why:* a window is held by whoever opens it. A kind that is held at compile time in the program is held at run time on what comes in from outside, and the window decides nothing.
*If lifted:* a `Text` goes into an `Int` shared, a window that names `caller` is the operator, a booking is made twice, and a limit on a caller is advice.

**13. A line is carried out or it is refused, and it is never skipped.**
*Forbids:* a statement that compiles and does nothing, such as a write that is dropped, a `drop` of what is not a row, a `=` that writes shared state or makes a local out of a misspelt name, or an effect that calls itself without end.
*Why:* a program that says one thing and does another is worse than one that does not start. The runtime does a closed list of things, and the compiler refuses what is outside it.
*If lifted:* `p.name <- x` answers `ok` and changes nothing.

## Forgetting

**14. `forget` is a promise about every copy.**
*Forbids:* a design in which a person is forgotten on the log and kept somewhere else the program put them. A copy on another log is deleted when that log confirms, and `forgotten` stays false until it has.
*Why:* a right to be forgotten that stops at one file is not one.
*Note:* every personal value in the log is sealed with its subject's key, kept beside the log and not in it, and `forget` deletes the key, so a copy made by `skelpy copy` or any backup of the log holds nothing of that person once they are forgotten. What remains is in [limits.md](limits.md). A field kept for a purpose is used only by what says that purpose, so what a person's data is used for is in the program and not beside it ([personal](design/personal.md)). A model or a service is sent a person's data only when the program says it keeps nothing of it, or where a service deletes a person, which a forget asks and waits for, as it waits for another log; a query sends it only to a connection that reads ([outside](design/outside.md)).

## Values

**15. Money is an integer in minor units with its currency, and never a float.**
*Forbids:* adding, comparing, or assigning `Money[eur]` and `Money[usd]`, or a `Money` and a number. `<` and `>` order two `Money` of one currency. An amount is multiplied by an `Int`, or by a `Decimal` with the rounding said, `price.times(rate, "half_even")`; no `Float` multiplies, divides, or becomes one ([numbers](design/numbers.md)).

**16. A row that may be missing is an Option.**
*Forbids:* `orders[id].total + 1` and `allow orders[id].owner == caller`. A program says `is some(held)` first, and a condition is a `Bool` and never an `Option`. In an `expect`, a missing row fails the line.
*Why:* a missing row is a case, not an error that appears later.

**17. Every kind is known, by inference where the program does not write it.**
*Forbids:* a value whose kind nothing says. A shared value takes its kind from its start and from every write of its effects and tests, `<-` in an effect and `=` on a test's first lines, however long the chain of values written from each other; what an effect gives is known to every body that calls it, in any order; a written kind says what it holds, `List[Item]`; a query names the kind of its rows, and its columns are the record's fields; the first step of a `migrate` says each field it reads once, with its kind, and the log is held when it opens to what the first step it needs reads, as the program reads each kind now. A mistake is found before the program runs, and `check --fix` writes the kind where the compiler knows it. Changed with C1 of the [foundation roadmap](foundation-roadmap.md) on 17 December 2026; before, a name whose kind the program did not fix was open, never wrong.

## Bounded work

**18. Every commit, window, and wait has a bound.**
*Forbids:* an unbounded one. A program writes each number where it applies, and one past the line no program crosses does not compile ([bound](errors.md#bound)). A commit writes at most what its effect says, `commits 256.kib`, from 1.kib to 1.mib, 64.kib when it says none, and that is the most its event keeps of what other systems answered it too; a commit over it is refused with `unavailable`. A `flow` shows the rows its `limit` says, from 1 to 1000, and 100 when it says none. A call that waits behind another for what its effect holds longer than the effect says, `waits 5.s`, from 1.ms to 10.s and a second when it says none, fails with `busy`. What a call computes, the turns, the calls, and what its operations read and make, takes at most the steps its effect says, `steps 50_000_000`, from 1_000 to 100_000_000 and 10_000_000 when it says none, and one that takes more stops with `unavailable` and nothing written; what a window reads takes 10_000_000 at most ([computing](design/computing.md)). A text, and a value of `Bytes`, is at most 16.mib. A model is waited for as long as its secret says, `waits 2.min`, up to 5.min and a minute when it says none, and a service up to 1.min and ten seconds when it says none. A caller over its limit gets `quota`, and a limit is a rate that fills again, so no caller is shut out for good by what it did before.
*Why:* a server runs one call at a time, so a loop that does not end would hold every other. One caller cannot take the machine from the others, and a window cannot be made to hold a whole table: the ceilings keep that whatever a program writes. A floor keeps a person from being read back out of a total, as the three rows of a `declassify` do (rule 8).
*Note:* the numbers are the program's, within those lines, and `skelpy map` and `skelpy security` say the ones it has; the fact that each is bounded is not. How long a gate keeps the keys it took, `keep 90.days`, from a day to a year, and the log, `log keep 2.years`, thirty days at least (rule 4), are bounds of the same kind. Changed with C6 of the [foundation roadmap](foundation-roadmap.md) on 18 December 2026; before, the numbers were the same for every program: 64 KiB a commit, 100 rows a flow, where `limit 101` did not compile and `limit` was required, and a second of waiting. The steps came with the loops of a pure, D4, on 24 December 2026; before, a pure had none, and what it walked was not counted.

**19. An effect that `locks` a collection holds it alone while it runs.**
*Forbids:* a write of a row of that collection while it runs, and two writes of one row at once. A row is held alone, and its collection with an intent that `locks` waits for.
*Why:* that is what lets a fold read every row. It is for a total or a `declassify`, not for a write to one row.

## One program

**20. The screen and the server are one program.**
*Forbids:* a second language, a second schema, or a hand-written API between the window and the server. A name has one meaning on both sides.

## Decided for the new base

On 15 December 2026 the owner decided that Skelpy is rebuilt in Rust on a runtime of its own, reached by any client and not only a browser, and that a rule too rigid for the programs people need to write is made flexible by declaration, never in silence ([foundation](design/foundation.md)). The switch to the new base was made on 17 December 2026, with 0.6.0, which keeps every rule as written above; these rules change from the steps after it ([foundation roadmap](foundation-roadmap.md), stage C), each declared where it applies, and until a step changes one it holds as written above.

- **Rule 1.** A program groups rows into one domain by declaration, an order with its lines, and an effect writes any rows of one domain in one transaction. *Why:* one row per effect made a transfer or an order with its lines a chain of messages, which kept the language from the programs it is for. *What stays:* a domain is still the unit of one log and one commit, and between domains a crossing is still a message (rule 2), so a program still runs on many nodes. Built with C3, 18 December 2026, and written above.
- **Rule 4.** Old segments of the log may be archived, each sealed by the hash of the one before it; history is removed only by `forget`, or by a retention the program declares for events with nothing personal in them. *Why:* a log kept whole for ever costs a long-lived program more each day; a server already starts from its last checkpoint. *What stays:* the log is the history, append-only, and a copy can be checked against it. Built with C5, 18 December 2026, and written above.
- **Rule 6.** An effect may ask a model, a service, a database, or a device, and then write the state: the wait comes before its transaction opens, and what came back is kept in its event. *Why:* a call and its result took two effects. *What stays:* no row is held while an effect waits, a replay never asks again, and a secret is still never stored, shown, or sent. Built with C4, 18 December 2026, for a model, a service, and a database, and written above.
- **Rules 8 and 18.** The numbers of a bound are the program's, written where they apply, with today's as the defaults: a flow holds up to 1000 rows, a commit up to 1.mib, a wait up to 10.s, a model's up to 5.min, and a `declassify` says its threshold, never below three. *Why:* one number cannot fit every program. *What stays:* every commit, window, and wait has a bound no program crosses, and the map says each one a program has. Built with C6, 18 December 2026, and written above.
- **Rule 11.** A local may be declared again, `let total = total + line.price`. *Why:* it is how a computation is written in Rust and in most languages. *What stays:* `caller`, `operator`, `clock`, and every declaration mean one thing. Built with C2, 17 December 2026, and written above.
- **Rule 17.** Every kind is known, by inference where the program does not write it. *Why:* a mistake is found before the program runs, and the runtime does not check what the compiler knows. *What it replaces:* a name whose kind is open; `check --fix` writes the kind it found. Built with C1, 17 December 2026, and written above.
- **Rule 20.** Any client and the server are one program: the contract between them is made from the program, never a second schema or an API written by hand, and a client that draws in its own way writes its look in its own language, as a view writes HTML and CSS. *Why:* a program is reached by applications, terminals, systems, and devices, not only by a browser.
