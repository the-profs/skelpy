# Tests

Status: built in part, on main and not released yet, step D7 of the [foundation roadmap](../foundation-roadmap.md): [tests for all the values of a kind](#for-all-the-values-of-a-kind) are built. How a test is written is in the [reference](../reference.md#tests).

A test is a block of the language, beside what it tests, and runs in a world of its own that starts from nothing. So it needs no library, no server, and no order between two of them, and every rule of the program, its invariants among them, is held after each of its lines. `--simulate` runs the same test as a server would, many times, with what one meets between two lines.

## For all the values of a kind

`test "..." for all (items in 0..1000, size in 1..50) { ... }` says what is right of every value, and is run with many.

A test of examples holds what its author thought of. The empty list, the amount that is exactly the limit, the name with a letter of two bytes, the two rows with one key: each is found by the first person who meets it. What is right of all of them is often shorter to say than the examples: what is written is read back, the parts add up to the whole, a list sorted twice is a list sorted once.

- **It is a test, with one thing more.** The same lines, the same `expect`, the same world: what it is tried with stands between its name and its braces, and is read on its lines as parameters are. A form of its own, with a word of its own, would have been a second kind of test to learn, and one that the simulation, the cluster, and the runner each would have had to know.
- **A value is of a kind, or of a list.** The kind says how it is made, with nothing to register: the compiler knows the parts of every record and every enum. What a kind cannot say, that a size is from 1 to 50, a list does, and a range is a list. So there is no language of generators beside the language. A value that needs more is worked out from simpler ones on the first line of the test.
- **They are chosen before the test starts.** What chooses them reads no state and calls no effect, so a value can be made again, smaller, without the lines that came before it.
- **`skelpy test` tries the same values each time.** A test that fails one time in twenty stops whoever happens to be there, for a mistake that is not theirs, and is soon run again until it passes. New values are what `--simulate` is for, which chooses by a seed, says it, and replays it.
- **Values are chosen for what breaks programs.** Any number of 64 bits is nearly always an enormous one, and two of them are never the same. So most are small, some are at the ends of the kind, some are the same as one before, and some are those that the program writes, or beside them, since what a program does differently at 500 it says with a 500.
- **A kind is tried up to its ends.** It is tempting to keep numbers small, so that `a + b` is not said to pass 64 bits. But it does, and the effect that adds them stops. A test that means smaller ones says which, and then the program can check them too.

**The smallest that breaks it is what is said.** The first values that break a test are large, and most of what is in them has nothing to do with it. Each value is made from a row of whole numbers that the seed chooses, a list as an item after an item, each with a 1 before it, and an enum as which of its tags. To make a value smaller is to make its row smaller: without the numbers of an item, with a tree in the place of the one that holds it, with a number halved, with two equal numbers lowered together. The row is then read as the seed's was, `where` included, so every value that is tried is one that the test is for, whatever its kind, and nothing has to be written for a new kind to be made smaller. This is how Hypothesis does it for Python; a library that reduces each kind by a function of its own needs one for each, and loses what holds between two values.

A smaller value counts only when the test stops at the same line for the same reason. Without that, a search that starts from an amount that is wrong ends at a division by zero that was there too, and says the wrong one of the two.

**What it costs.** A run of a test that calls a few effects takes about a tenth of a millisecond, so a hundred are not noticed, and they share the processors. A test that fills a file of SQLite takes some milliseconds each time, and is better left to one example, or to a few values of a list. At most 2000 smaller rows are tried, so a test that is slow and broken still ends.
