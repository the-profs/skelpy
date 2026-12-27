# Pures that compute

Status: built, on main and not released yet, step D4 of the [foundation roadmap](../foundation-roadmap.md). The [reference](../reference.md#pures-that-compute) says how each form is written, and [the frames of a window](../spec/protocols.md) how a pure is sent.

A pure was one expression, and its loops were `map`, `fold`, and `sum`, each over a list it was given. A loop that ends when it finds something, one whose next turn follows from the last, a pure defined by itself, and a rule given to another pure could not be written, so a program that had to work something out sent it to another system. A pure now holds lines, loops, calls itself, and takes and gives functions, and what held of a pure still does: it changes nothing, it gives the same for the same values, and it ends.

## Lines

- **The last line is the value,** in each pair of braces that gives one: a pure, a function, a branch, a case. So a pure of one expression is a pure of one line, and nothing written before is written otherwise.
- **A `var` is a name for a value, and not a place.** Two names never hold one thing that changes: `var b = a` and then `b = b + [1]` leaves `a` as it was. There are no references, so nothing that a pure is given changes under whoever gave it.
- **It costs what a place would.** The machine knows of each name where it is read last, and moves the value out of it there; a list, a map, or a text that nothing else holds is then changed where it is. A list built an item at a time, or a text a piece at a time, costs what is added, and not the square of it.
- **A `var` is changed by lines, and not inside a value.** `f(if a { n = 1  2 } else { 3 })` would hide a change in an argument, where its order would have to be known to read it. A block that gives a value may have a `var` of its own.
- **What does nothing does not compile:** a value on a line before the last, a line after a `return`, a `while true` that nothing ends. Each is where the reader and the program disagree.
- **An effect has none of these lines.** It changes the state under locks known before it runs, and its `for` says how many rows it writes. What it has to work out is a pure's, which it calls. So what an effect locks, writes, and tells is still read from its lines.

## Functions

`|item| item.price > 5` is a function, of the kind `pure(Item) -> Bool`.

- **It holds values, not names.** What the lines around it named is copied into it as it is made, a count and not a copy of what a list holds. A `var` changed later is not changed in it.
- **It is a value for a while.** It is named, called, given, and given back, and is in no state, no record, no message, and no comparison. A log is read by the versions of the program that come after, and code a log held would be the code of a version that is gone. The compiler refuses it by its kind, wherever a kind says what is kept.
- **The kind of what it is given comes from its place,** and is written where there is none. Nothing is guessed from how the function uses it, so a mistake in it is said in it.

## Steps

A server runs one call at a time, so a loop that does not end would hold every other call, and one over what a caller sent would let a caller decide for how long.

- **The runtime counts steps, not time.** A slow machine stops a call where a fast one does, and a busy one where an idle one does, while a limit in seconds would refuse on one what the other wrote.
- **A step is at most about a tenth of a microsecond of work,** whatever the work is, and most often a quarter of that, or a bound in steps would be none in time: a turn that made ten divisions of a `Decimal` was once a step as one that adds two numbers was, and a call within its bound took fourteen seconds. The time of each operation was measured, and the table of the [reference](../reference.md#steps) says what each counts.
- **A turn and a call count what their lines do.** The compiler adds up the operations on the longest way through them, once, and the machine takes them away at the turn or at the call, so the operations between are counted at no cost. A turn that leaves early counts as the longest, which is never less than what it did.
- **An operation pays for all it reads or makes:** an item of a list, a tuple, a record, a map, or a set, or 64 bytes of a text or of bytes, so neither `==` of two long lists nor `min` of two long texts is a step that takes a second. A key looked for in a map, a set, or a list counts the halvings of how many there are, ten among a thousand, each as long as the key when it is a long text.
- **What is shared may cost less.** Two names of one list are equal without a look inside it, a list or a text nothing else holds grows where it is, and a list asked twice for a row by its key has an index from then on. So the same call may take fewer steps when what it reads was made together than when a server has read it back from its log. A change is in the log as what it wrote, and is not worked out again, so no replay depends on it.
- **An effect says its own bound,** `steps 50_000_000`, as it says what it commits and how long it waits. A call has 10,000,000: a tenth of a second when they are turns that add two numbers, and up to about one when each writes out a `Float`. What a window reads has as many for each of its flows, whichever call it follows, and what a window draws for each time it does.
- **One that takes more is stopped, and nothing it did is kept.** The caller is answered `unavailable`, and the server's log says which effect it was and how many steps it had. It is not a mistake a program can catch, since a program that went on would go on past its bound.
- **Room is bounded too.** Calls are at most 100,000 inside one another, on a stack of the machine's own and not the thread's; a value written, given back, or sent is at most 16 MiB, measured before it is written, since a value that holds one list many times is small to make and large to write; and a text, or a value of `Bytes`, is at most that on the way too, since one put after itself thirty times would be of 16 GiB.

## Constants

A table that a program reads many times, the primes below a thousand or the ways two dice give each sum, is written as a pure that takes nothing, and there is no other form for it: a name for a value at the top of a file would be a second way to say the same thing. What made it slow was that each call made the table again, a hundred times in a loop of a hundred turns.

- **A pure that takes nothing and asks for nothing is worked out once,** as the code is made, and a call of it is its value where the code keeps it. Nothing is written differently, and a program that names the table once and one that calls it in the loop compute the same.
- **It is found by running it, with nothing outside it.** What is given nothing runs one way, so one run is every run: a pure that asked for no name of the state, no version of a record that has steps, and nothing else of who runs it, never will, and what it gave is what it gives. No list of the forms that read the state is kept beside the machine to fall out of step with it.
- **At no step of a call.** A constant made at its first call would make that call slower than the next, and the steps of a call would depend on what ran before it. Made as the program is compiled, it costs no call anything, and what a call computes is the same in every run.
- **Each after those it calls,** so a constant made of others reads their values, and the pures compiled after it read its own. Pures that call one another are compiled together, and each is run once they are.
- **One that stops is a mistake of the program.** It would stop wherever it is called, so it is said when the program is compiled, with where it stopped, as the start of a `shared` that stops is. One that takes more steps than a reading has is left a pure like any other, since an effect whose header says more may still call it.
- **One that gives a function is none.** A function is one of the code that made it, by its place there, and the constants of a program are kept for every code made of it: a pure that gives one is run where it is called.
- **A window makes its own,** from the pures it is sent, with the same machine, so a page reads the table as the server does.

## Where it stopped

A mistake met as a program runs, a division by zero or a number its kind does not hold, ends the call with nothing written, and there is nothing a program does about it. So what it says is for who wrote the program, and "division by zero" alone leaves them to read every pure the effect calls.

- **It says the pure, its line, and who called it.** `division by zero, in mean at math.sky:3, called by spread at math.sky:7`: the innermost first, each by the name the program gives it and the line of its file, and the line alone in the program's own file. The effect, the test, or the page that asked says its own line after, as it did.
- **However the pure was compiled.** A small pure is written where it is called, and a function runs in the frame of what it is given to; both are named as the program wrote them, a function by the pure it is written in.
- **A pure that calls itself is said once,** with how many times, and eight are named at most, with how many more there were, so a mistake a hundred thousand calls deep is one line of the server's log.
- **A run that takes all its steps says where it took the last,** which is most often in the loop that does not end.
- **It costs a run that does not stop nothing.** Each function keeps the line of its operations beside them, and the machine looks at it only when it stops.

## A person's data

What a pure gives was already followed to the person whose value it is made from, and a condition on a person's value to what it decides. A loop, a `var`, and a function carry both ([design](personal.md)):

- **A `var` is as personal as everything put in it,** on any way through the lines, also in a later turn of the loop than the one that reads it.
- **A condition tells what is changed under it.** `if note.length() > 5 { n = 1 }` makes `n` say something of the note, and so do how many turns a loop does, and whether a `return`, a `break`, or a `?` left before a line.
- **A function carries what it holds and what chose it.** What it gives is made from both.

What a pure gives is read once, however many call it, and one that calls itself until nothing more is learned of it. One that goes from a row to the next, `node.left`, reads the values of people it does not know, which are written as no one's.

## How it is made

- **One form, read by all.** The lines are a form of an expression, `Block`, and each check that reads an expression reads them: what an effect touches, what a screen is sent, the purpose a field is kept for. A small pure, of at most 48 parts, is written where it is called, loops and all, up to four inside one another, so naming a part of a rule costs nothing; a larger one is compiled once and called. The checks that write a pure out in its place do so for one without a loop, a function, or a call of itself, and ask of any other what it reads.
- **A window runs what the server does.** The pures a screen reads are sent to it as they were checked, and run by the same machine, counted the same.
- **It is held to a reading of its own.** Programs drawn at random, of lines, loops, functions, and pures that call each other, are run by the machine and by an interpreter in the tests that copies every value, and must give the same ([`drawn.rs`](../../crates/skelpy-core/tests/drawn.rs)).
