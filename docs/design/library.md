# The library

Status: built in part, on main and not released yet, step D6 of the [foundation roadmap](../foundation-roadmap.md): [what is asked of a list](#what-is-asked-of-a-list). Text and regular expressions, more of lists and of numbers, days that give an `Option`, JSON, hashes, and signatures follow, in that order. The [reference](../reference.md#the-library) lists every method.

The library is what the language's own kinds can do. It is closed, as the kinds are: a method that is not in it does not compile, a program adds pures and interfaces of its own beside it, and a package can change what neither means. It does no I/O and reads no clock, so what it gives follows from what it is given, on a server, in a window, and on a replay of the log.

- **One way to write each thing.** What is asked of a value is a method of it, `word.length()`, `day.plus_months(1)`. There is no pure beside it that does the same, so a program reads the same whoever wrote it, and the mistake of one who writes `length(word)` or `sum(xs)` says the method.
- **What may have no answer gives an `Option`,** and not a stop, a zero, or minus one: `xs.first()`, `Date.parse(text)`, `xs.mean()`.
- **It is declared as a program's pures are.** The compiler has the library as signatures, `map[U](each: pure(T) -> U) -> List[U]`, read by the parser that reads a program and held by the checks that hold a pure which takes kinds. So a method has no rule of its own, and a mistake in what it is given is said as one in a call of a pure is.
- **What it costs is counted** in the [steps](computing.md#steps) of what it reads and makes.

## What is asked of a list

`tracks.filter(|track| track.plays > 5).max_by(|track| track.length)`: each is a method that takes a function.

There were three ways. `filter`, `find`, `any`, and `all` were methods that took a function; `map`, `fold`, `sum`, `count`, `mean`, `first`, and `last` were forms of the language, each with a block that named the item its own way, `sum(tracks) { t in t.plays where t.album == album }`; and `where` and `by` belonged to some of the forms and not to others. A form took nothing but a list, so one after another was one inside another, read from the inside out; a pure could not be given where the block stood; and seven names were not free for a program's pures. Functions, which came after the forms, made them one thing.

- **A chain reads in the order it is done.** What is kept, then what is made of it, then what is asked of all.
- **A function is written there or named.** `prices.filter(even)` is given a pure, `prices.filter(keep(rule, 100))` what a pure gives.
- **`count` asks which, and `length` how many there are.** `words.count(|word| word == "the")` counts, and a list knows its length without being gone over. `count()` alone is of a flow, whose rows a window does not have.
- **A sum of none is the zero of its kind.** The kind of what is added is known before the program runs, so an empty list of amounts sums to `0 eur` with nothing said of where it starts, and a `Text` or a record is not summed. A `fold` says where it starts, since it makes a value of any kind.
- **What may tie is said.** `min_by` gives the first of those that have the least, `max_by` the last of those that have the most, as a sort would leave them at its two ends.

### One walk

A chain is one loop. The compiler reads `filter`, `map`, and what ends the chain together, and writes the functions given there in the loop, so a chain makes no list on its way and costs what the loop that a person would write costs. Each item goes through every function before the next item does.

- **It ends when the answer is known.** `find`, `any`, `all`, and `first()` leave the rest of the list. A program written step by step would have worked all of it out, so no result can depend on the order: a pure changes nothing, and what a function gives follows from its item. The two things that can tell are a mistake of arithmetic at an item the walk does not reach, which does not happen, and the steps, which are fewer.
- **A `for` over a chain is that loop too:** its lines run at each item as it comes, unless a function of the chain reads a `var` that the lines change. There the list is worked out first, since `for x in xs.filter(|x| x > most) { most = x }` says what is kept by the `most` before the loop.
- **An index is still found.** `lines.filter(|line| line.order == id)` over the state reads the rows of that order alone where the program keeps an index of the field, and the rows are not gone over; a total on a screen is brought on by the rows a commit changed.

### Whose a value is

What holds of a pure holds of these, since they are such calls: what a function gives of a person's value is that person's, `people.map(|one| one.name)` a list of values of many people; and how many a `filter` keeps says something of whoever its function asks about, so a `count` by a personal field is personal. The first row of a list chosen by a person's field, `min_by(|one| one.age)`, tells of the field as much as the field does, and a row so chosen is refused where the field would be.

`declassify` publishes a `sum`, a `count`, or a `mean` of enough people, and counts the rows that the chain before it kept, to say that they are enough.
