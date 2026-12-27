# Tests

Status: built, on main and not released yet, step D7 of the [foundation roadmap](../foundation-roadmap.md): [tests for all the values of a kind](#for-all-the-values-of-a-kind), a simulation of [what other systems answer](#while-another-system-answers), [calls made at the same moment](#calls-made-at-the-same-moment), and [benches](#how-fast-it-is). How a test is written is in the [reference](../reference.md#tests).

A test is a block of the language, beside what it tests, and runs in a world of its own that starts from nothing. So it needs no library, no server, and no order between two of them, and every rule of the program, its invariants among them, is held after each of its lines. `--simulate` runs the same test as a server would, many times, with what one meets between two lines. A bench is written as a test is, and says how long some of its lines take.

## For all the values of a kind

`test "..." for all (items in 0..1000, size in 1..50) { ... }` says what is right of every value, and is run with many.

A test of examples holds what its author thought of. The empty list, the amount that is exactly the limit, the name with a letter of two bytes, the two rows with one key: each is found by the first person who meets it. What is right of all of them is often shorter to say than the examples: what is written is read back, the parts add up to the whole, a list sorted twice is a list sorted once.

- **It is a test, with one thing more.** The same lines, the same `expect`, the same world: what it is tried with stands between its name and its braces, and is read on its lines as parameters are. A form of its own, with a word of its own, would have been a second kind of test to learn, and one that the simulation, the cluster, and the runner each would have had to know.
- **A value is of a kind, or of a list.** The kind says how it is made, with nothing to register: the compiler knows the parts of every record and every enum. What a kind cannot say, that a size is from 1 to 50, a list does, and a range is a list. So there is no language of generators beside the language. A value that needs more is worked out from simpler ones on the first line of the test.
- **They are chosen before the test starts.** What chooses them reads no state and calls no effect, so a value can be made again, smaller, without the lines that came before it.
- **`skelpy test` tries the same values each time.** A test that fails one time in twenty stops whoever happens to be there, for a mistake that is not theirs, and is soon run again until it passes. New values are what `--simulate` is for, which chooses by a seed, says it, and replays it.
- **Values are chosen for what breaks programs.** Any number of 64 bits is nearly always an enormous one, and two of them are never the same. So most are small, some are at the ends of the kind, and some are the same as one before, a whole record too.
- **What a program does differently at 500 it says with a 500.** So the numbers and the texts of the lines that a test runs, through the effects and the pures they call, are tried each in its turn, with what is on each side, and not by chance: a program that writes three hundred numbers would else be tried at a third of them, and which third would change with a line that has nothing to do with the test. A test with more to try than a hundred runs hold is run more times. Where a value has several places for one, the seed chooses which.
- **A kind is tried up to its ends.** It is tempting to keep numbers small, so that `a + b` is not said to pass 64 bits. But it does, and the effect that adds them stops. A test that means smaller ones says which, and then the program can check them too.

**The smallest that breaks it is what is said.** The first values that break a test are large, and most of what is in them has nothing to do with it. Each value is made from a row of whole numbers that the seed chooses, a list as an item after an item, each with a 1 before it, and an enum as which of its tags. To make a value smaller is to make its row smaller: without the numbers of an item, with a tree in the place of the one that holds it, with a number halved or lowered by a few, with two parts that are equal, two numbers or two records, made smaller together. A number with a point is the one with the fewest digits. The row is then read as the seed's was, `where` included, so every value that is tried is one that the test is for, whatever its kind, and nothing has to be written for a new kind to be made smaller. This is how Hypothesis does it for Python; a library that reduces each kind by a function of its own needs one for each, and loses what holds between two values.

A smaller value counts only when the test stops at the same line for the same reason, and of a call, at the same line of the effect that ended it. Without that, a search that starts from an amount that is wrong ends at a division by zero that was there too, and says the wrong one of the two.

**A `where` that leaves out most of the values is said.** What it keeps is what is easy to come by, the empty list, the list of one, and a test that holds of those looks like one that holds of all. Nothing is wrong with the program or the test, so it is a note beside the test, and it says what to write in its place: a value of any kind, and on the first line of the test one that holds, made from it.

**What it costs.** A run of a test that calls a few effects takes about a tenth of a millisecond, so a hundred, or a thousand, are not noticed, and they share the processors. A test that fills a file of SQLite takes some milliseconds each time, and is better left to one example, or to a few values of a list. At most 2000 smaller rows are tried, so a test that is slow and broken still ends.

## While another system answers

`expect history.of(bank.post("/charges", _)) == 1` says that the bank is asked to take the money once, and `--simulate` tries to have it taken twice.

A call that asks a bank, a model, or a database waits for it, and a server does not stand still meanwhile. The mistakes are made there: the last copy of a game is gone when the money for it has been taken, or the server stops with the money taken and nothing written, and the call that comes again takes it once more. A test that is answered at once never sees that moment, and the person who does has paid twice.

- **The seed chooses when an answer comes.** The program asks as it does on a server, by the same code, and what it asked is on its way: any step may come before the answer, a message, a job, the clock, a stop. What an answer is stays the test's to say. So does a failure: a simulation that made the bank fail by itself would break every test that did not think of it, and would say nothing of the program.
- **What was asked may be done, or not, when the server stops.** Of what is on its way, half is done when it is sent, and only the answer is late. A server that stops cannot tell the two apart, and a program must be right in both.
- **The call comes again.** A window that lost its server sends its call again when it is back, a job or a message is run again from the log, and all of them ask again. The key of `once by` is then the same, as it is on a server, so what a test counts is what the service would do.
- **A test counts what was asked.** What a program writes is in its state, and what it did to another system was nowhere to be read. It is read where the run is, in `history`, and written as the line that says the answer is, so there is nothing else to learn.

**The lines of a test stay one after another.** What happens while one waits is what the program does by itself. What two windows do together, a test says.

## Calls made at the same moment

`at once { buy(chess) as anna  buy(chess) as bruno }` makes two calls at the same moment, and the lines after it say what is so whichever came first.

A program is asked by many, and its author tries it alone. An effect that holds its queue from its first line to its last is right whoever else calls, and Skelpy makes most effects so. One that asks another system is not: it lets the queue go while it waits, or nobody could buy anything while the bank thinks, and what it read before may no longer be so. The language runs its body again when that happens, so the last copy is never sold twice. It cannot take back what the bank was asked.

- **The test says which calls come together.** A simulation could make any two lines overlap, and would break every test that means the second to come after the first, as nearly all do. Said by a block, the lines around it keep their order.
- **It holds calls and nothing else.** What is so between two calls of one moment is nobody's to say, so there is no `expect` in it, and nothing that one of them gives is given to another. What each is given is read before the first is made, as each window has its own page open before either is pressed.
- **How each ended has no order either.** One of the two is refused, and which one is the seed's to choose. So a line after the block, `expect reject "sold out"`, is of any one that ended so, and each that was not done needs a line of its own. A test that could ask which of them it was would hold in some seeds and not in others.
- **As it is run, they come one after the other.** `skelpy test` makes them in the order they are written, so that a test which holds, holds every time. `--simulate` makes them in every order, the next while those before it wait, and on a cluster at the nodes where their windows are.
- **They are one moment for the clock.** A test's clock moves a second with each call, and a call waits for its queue no longer than its effect lets it, a second when it says nothing. Five calls that each took a second would have had the last refused as `busy`, by a test's clock and by no server. So the clock moves a second with the first of them, and no more than a millisecond with each of the others, by which the log tells them apart.

**A gate's message is sent again.** A server has a window's call wait for its queue, and tells another system at once that it is `busy`, which then sends its message again. So does a simulation, by the same key, and the message is taken once.

## How fast it is

`bench "a hand is put in order" for each (cards in [5, 52, 1000]) { let hand = dealt(cards)  measure { hand.sort_by(|card| card.rank) } }` says how long the lines of `measure` take, with each of three hands.

Whoever writes a program guesses where its time goes, and is wrong as often as not. The profilers and the libraries of benches of other languages are tools beside the language, each with its own way to be started, to keep a compiler from leaving out what nothing reads, and to be set up again for each turn. Here the language runs the program, so it knows what a turn is, what it wrote, and how to put it back.

- **It is a test around one block.** What it starts from, who calls, and what another system answers are said as in a test, so whoever can write a test can write a bench, and the case of a test that is slow is measured by copying its lines. What is measured is the block and nothing around it. A value on its last line is worked out though nothing reads it.
- **Each turn starts from the same state.** A call that adds a row would add it to a longer list at each turn, and the time would say how many turns there were. The state is persistent, so a turn is given the one before the first at the cost of a count, and what a turn wrote is let go. What only the first call of a server pays, what an effect compiles or an index makes once, is paid before the first turn that counts.
- **It takes a list of sizes.** One time says little: 107 µs may be much or nothing. Three say how it grows, and that is what decides whether a program goes on working when it holds ten times as much. So `for each` stands in the first line, as in a test, and is one form for both. `for all` does not, since a size that is chosen anew cannot be compared with the one of yesterday.
- **It says a time and a count.** The time is what matters, and is of one machine in one moment. The steps are those that an effect's `steps` bounds, and are the same on every machine and in every run: a change that takes as many steps as before and more time is a change of Skelpy or of the machine, and one that takes twice the steps is one of the program. What a turn logs is what the disk of a server is given, which the time leaves out.
- **It says how far off it may be.** A machine is slow for a while, when it does something else. The benches of a program take turns, five rounds of each, so that such a while falls on one round of every one, and not on every round of one. The time said is the median, which a few turns that were interrupted do not move, and beside it stand the lowest and the highest of the five rounds. A change is said only where the rounds of the one measure and those of the other do not meet.
- **It holds, or is not measured.** A call that is refused is a fast one. So a bench is run once as the test that it is, with its `expect` and every `invariant`, before any time is taken.
- **It has no bound that fails it.** `measure at most 5.ms` would be right on the machine of whoever wrote it, and break on another, or on a day when that one is busy. A bound on what an effect computes is a rule of the program, and is `steps` in its header.

**What it leaves out** is what a server does beside the program: the log on a disk, the network, the windows and what each is sent. Those are Skelpy's, the same for every program, and are measured by the benches of this repository ([limits](../limits.md)).
