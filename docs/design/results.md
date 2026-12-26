# Results and match

Status: built, on main and not released yet, step D3 of the [foundation roadmap](../foundation-roadmap.md). The [reference](../reference.md#what-may-be-missing-and-what-may-fail) says how each form is written, and [the bytes of a value](../spec/values.md) how a `Result` is kept.

A program had one way to say that there is nothing, `Option`, and one way to look at what a value is, `if ... is`. A pure that fails for three reasons had to give a text or a record of its own to say which, whoever read an `Option` through three pures wrote three `if`s, and a tag added to an enum left every chain of `if`s as it was, silent, with the new tag in the last `else`.

## Results

`Result[T, E]` is `ok(value)` of the kind `T`, or `err(why)` of the kind `E`. `E` is any kind, and an enum says best each way a thing fails.

- **`ok` and `err` are written.** A value where an `Option` of it is asked for becomes `some(value)`, since there is one thing it can mean. A value where a `Result` is asked for does not become `ok`: an `err` whose kind is the same as the value's would read as success. So what a pure gives in the end says which it is.
- **There are no exceptions.** What an effect may fail with is in its header, `-> Result[Money[eur], Reason]`, and whoever calls it reads it there, an effect, a test, or a [page](#what-a-page-is-told). A `reject` stays what it is: the refusal of a call, with nothing kept, said to the person who made it in the program's one language. A mistake of the program, a division by zero, still stops the effect.
- **An `err` is not passed over.** A line that called an effect and read nothing of the `Result` it gave went on as if it had been `ok`, and nothing said so: the easiest mistake to write, and the last to be found. So a call on a line of its own of an effect that may give an `err` does not compile ([unread-err](../errors.md#unread-err)); a `match`, a name, or a `?` reads it, and `let _ = store(id)` says that nothing follows. In a test such a line stands for "and it did", and an `err` stops the test there. A message whose effect gives an `err` runs its `else`, as one that was refused does.
- **An effect says in its header what it gives,** `-> Id`, as a pure does, and gives it on each way through it: by its last line, or before by a `return`. What an effect with no `->` ends with is a mistake, and not a result that no one was told of. A `return` in the middle keeps what was written, as an `err` does, where a `reject` undoes it.
- **`ok` and `err` are words only in their forms,** `ok(x)`, `err(x)`, `is ok`, `is err`. A program that has a pure called `ok` keeps it. `Result` is a name of a kind, as `Option` is, and `match` is a word of the language.
- **A `Result` is a value:** a field, a parameter, what a service answers, a word of `skelpy call`. It is no key and no column, and it has no order, since `ok` is neither before nor after `err`.

## What a page is told

A page that called an effect was told that it was done, whatever it gave: an `err` never came to the window, and the button did nothing that a person could see. So each effect a page called had another around it, which matched the `Result` and refused with a text, in the one language the text was written in, though a page has [its texts in each](views.md#what-a-view-imports).

- **The `err` an effect gives is why its call was refused,** `refusal store`, an `Option[Reason]` of the kind its header says. The page matches it and says it in its own words, with what it holds: `{match why { NoShelf -> t.gone, Full(free) -> t.only(free) }}`. The form keeps what was typed, as for any refusal.
- **There is no `reject` of an enum.** It would be a second way to say what a header says already, known only by reading the body, and an effect that calls two others would refuse with the kinds of both. What differs between the two stays: a `reject` undoes what the call changed, and an `err` is a result, so what was written before it is kept, a payment that was tried, say.
- **In a list, each row says its own,** `refusal store(shelf.id)`, by what the call was given first ([the states of a window](views.md#the-states-of-a-window)). The reason need not say which shelf it is of.
- **What the page has no words for the window says.** The `reject` of an effect that gives a `Result`, and a failure, `busy`, are texts, and are not in a `refusal` of another kind: the window says them itself, as it says any refusal that the page does not read.
- **A page that says the `err` nowhere does not compile** ([unsaid-refusal](../errors.md#unsaid-refusal)), nor one that says `some(Full(free))` and nothing of the other reasons. No one but the page has words for a `Reason`. An `err` that is a `Text` is one the window can say.
- **It is told to whoever called,** so it holds nothing of a person's, as the text of a `reject` does not.

## The question mark

`x?` gives what `x` holds, or ends the pure or the effect it is written in, which gives the `none` or the `err(why)` itself.

- **One kind of mistake goes through.** The `err` of what ends is of the kind of the `err` that ends it. Nothing is turned from one kind to another out of sight: `x.or_err(why)` makes a `Result` of an `Option`, and a `match` makes one `err` of another.
- **An effect that ends so keeps what it changed,** because it gave a result and did not refuse. A `?` after a change would therefore keep half of what the effect does, and does not compile. A `?` reads, and the changes come after; where something must be refused after a change, `reject` undoes it.
- **Where there is nothing to end it does not compile:** in a screen, and in an `allow`.
- **In a test it reads what is there.** A test makes a row and then asks things of it, and each of its lines had to ask first whether it is there, which it had just made so. `let shelf = shelves[id]?` goes on with the row, and a test where there is none stops at that line and says so, which is what a test is for.
- **What it holds is read on,** `shelves[id]?.labels[0]?`: a field, a place, or a method after it is of what is there.

`x.default(v)` gives `v` in its place, and works `v` out only when it is needed.

## Shapes

What a value holds is read by a shape, and there is one kind of shape: a tag, `none`, `some(p)`, `ok(p)`, `err(p)`, a value, a tuple, a record by the fields it names, a name, `_`, and one or another, `a | b`, each in another. A case of a `match` had it whole, an `is` had a tag or a `some` with names in it, and a `let`, a `for`, and a `map` a tuple of names, so what one of them read the others refused. They now differ by one thing, whether a shape must hold:

- **The cases of a `match` take every value together,** so each may hold or not.
- **An `is` is a question.** Its shape may not hold: one that always does, `is (a, b)`, asks nothing, and one that is a value alone, `is 3`, is `== 3`, and is said so. There are not two ways to ask one thing.
- **A `let`, a `for`, the `s-for` of a view, and a function go on with what they name.** Their shape always holds: a tuple or a record of names.
- **A `let` with an `else` has a second way out.** `let some(order) = orders[id] else { reject "no such order" }` goes on with what a shape that may not hold names, and its `else` leaves the lines: with a `reject`, a `return`, a `continue`, or a `break`. Nearly every effect starts from a row that may not be there, and with `is` alone each such thing put all that follows one brace deeper, with its refusal at the far end, away from the question. It is the `match` of two cases it stands for, the lines after it the first, so each rule of a `match` holds of it. A `let` of a name alone takes no `else`: `let n = found else { ... }` would open an `Option` without a word.

A tag alone, `Rect`, asks which tag it is and nothing of what it holds, wherever it is. A record after `is` stands between parentheses: `if order is Order { ...` would leave to the reader, and to the parser, which brace opens the block.

## Match

`match` holds a value against shapes. A case may ask a condition as well, `n if n < 0`.

- **It takes every value, or does not compile.** The mistake names a value left out, `(Large, _)`, and not only that there is one. A case that nothing reaches is a mistake too, as it is where the reader and the program disagree. Whether a case is needed is worked out as Maranget's *Warnings for pattern matching* does, over the kinds of what is matched, and held in the tests against each value of small kinds, one by one.
- **A name takes anything, and a tag has a capital letter,** so a tag with a slip in it, `Payed`, is a tag the enum does not have, and never a name that takes every value. The same slip in lower case, `paid`, is a name; the cases after it are then never reached, which is the mistake said.
- **What a `|` parts names nothing,** since only one of its shapes holds. A case for each says what it means.
- **It is the `if`s it stands for.** The parser reads a `match` as a chain of `if ... is`, and the checker keeps its cases beside it to hold them. So each rule that reads a condition, whose value it tests, what a call may tell of a person, the purpose a field is kept for, the row an effect touches, what a window is sent, holds of a `match` with no code of its own, and cannot forget it.
- **What it costs.** What is matched is worked out once. A tuple, an `Option`, or a `Result` written to be matched, `match (size, seats)`, is not made: each part is read where it is. A tag is compared as a number when the program knows it.

A forgotten value is of no kind's cases. A name or `_` takes it; with neither, the `match` gives what is worked out of a forgotten value, forgotten, and as a statement refuses the call.
