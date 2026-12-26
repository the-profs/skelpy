# The library

Status: built, on main and not released yet, step D6 of the [foundation roadmap](../foundation-roadmap.md): [what is asked of a list](#what-is-asked-of-a-list), [of a number](#numbers), and [of a text](#texts), [patterns](#patterns), [times that may be none](data.md#the-calendar), [JSON](#json), and [hashes and signatures](#hashes-and-signatures). The [reference](../reference.md#the-library) lists every method.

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

### Which there are

A method is there when programs of every kind write it, or when what they would write in its place is slower or easy to get wrong. So a list is put in order, in groups, in parts, and beside another; and what two of them say one after another has no name of its own: `flatten` is `flat_map(|x| x)`, how many of each there are is `group_by(f).map_values(|all| all.length())`, and an item goes in or out at a place by the two parts around it.

- **What is outside a list is not there.** `take`, `skip`, and `slice` give what there is of what they are asked for, and a count below zero is none: a page past the last is empty, and `xs.take(3)` asks nothing before it. `xs[i]` says that an item may be missing. Two things cannot mean anything, and stop: a part of no items, `chunks(0)`, and `with` at a place the list does not have, which would lose what it was given.
- **An order is one thing.** What `<` compares is what `sort`, `min`, and `max` put in order: numbers, amounts, times, texts, `false` before `true`, and tuples, by what they hold first. So a sort by two things is a sort by a tuple, `(card.suit, card.rank)`, from the greatest is by a negated number or `reverse()`, and there is no function that compares two items, which can contradict itself. A sort leaves what ties in its order. An enum has no order that a reader would know, so a pure says it, and a text is ordered by its characters, the same on every machine.
- **`has` is of a list, a map, and a set alike,** and `contains` is of a text, whose part it looks for.
- **A group is a value of a map.** `group_by` gives a `Map` from what each group shares to its items, so what is made of the groups is what is made of any map, and they come in the order of what they share, the same each time.
- **The first mistake ends a `try_map`.** Each line of a file read into a `Result` gives the list of them all, or why the first that is wrong is.
- **What was forgotten stands in no order.** It comes last in a sort, is in no group, and is equal to nothing, as everywhere.

### One walk

A chain is one loop. The compiler reads the methods of a chain together, and writes the functions given there in the loop, so a chain makes no list on its way and costs what the loop that a person would write costs. Each item goes through every function before the next item does.

- **It ends when the answer is known.** `take`, `take_while`, `find`, `any`, `all`, `try_map`, and `first()` leave the rest of the list, so `(0..n).map(f).take(3)` calls `f` three times and makes no list of `n` numbers. A program written step by step would have worked all of it out, so no result can depend on the order: a pure changes nothing, and what a function gives follows from its item. The two things that can tell are a mistake of arithmetic at an item the walk does not reach, which does not happen, and the steps, which are fewer.
- **A `for` over a chain is that loop too:** its lines run at each item as it comes, unless a function of the chain reads a `var` that the lines change. There the list is worked out first, since `for x in xs.filter(|x| x > most) { most = x }` says what is kept by the `most` before the loop.
- **What a function gives in parts stays in parts.** The tuple of `enumerate`, of `zip`, and of `map(|x| (x.name, x.size))` is not made when the next function names what it holds, nor is the `Option` that `filter_map(|x| if x > 0 { some(x) } else { none })` gives. A `zip` goes over both lists at once.
- **What needs every item is made at the end.** `sort_by`, `unique`, `group_by`, and `partition` keep each item with what the function gave of it, once, and put them in order when the walk is over.
- **An index is still found.** `lines.filter(|line| line.order == id)` over the state reads the rows of that order alone where the program keeps an index of the field, and the rows are not gone over; a total on a screen is brought on by the rows a commit changed.

### Whose a value is

What holds of a pure holds of these, since they are such calls: what a function gives of a person's value is that person's, `people.map(|one| one.name)` a list of values of many people; and how many a `filter` keeps says something of whoever its function asks about, so a `count` by a personal field is personal. The first row of a list chosen by a person's field, `min_by(|one| one.age)`, tells of the field as much as the field does, and a row so chosen is refused where the field would be. So do the order of a `sort_by`, the groups of a `group_by`, and which rows a `take_while` left, whatever is asked of the list after.

`declassify` publishes a `sum`, a `count`, or a `mean` of enough people, and counts the rows that the chain before it kept, to say that they are enough.

## Numbers

- **What is left over has two answers, and each has its name.** `-1 % 7` is `-1`, as the processor gives it and as `/` rounds toward zero; `(-1).modulo(7)` is `6`, which a clock, a calendar, and a board whose edges meet need.
- **`clamp` holds a number between two,** `level.clamp(0, 100)`, where `max(0, min(level, 100))` is written wrong as often as right. A least above the most is a mistake of the program, and stops it.
- **`pow` is exact.** Of a whole number and of a `Decimal` it is to a whole power from 0, and gives every digit or stops as `*` does; a `Float` is raised to a `Float`.
- **A number is written for who reads it by what the program says.** `1234567.grouped(".")` and `9876.5.grouped(2, ".", ",")` take the signs that part the digits, and there is no setting of a country that they are read from: a server has no country, its windows are in many, and what one text says follows from the program alone.

## Texts

- **A place is counted in characters.** `length`, `slice`, and `index_of` agree with each other and with what a program writes, in any language, and none can cut a character in two. Bytes are of [`Bytes`](data.md). A place in a text of ASCII is found at once, and in any other by going over it.
- **What is outside is not there,** as in a list: `take`, `skip`, and `slice` give what there is, and nothing stops.
- **A text and a pattern are given to the same methods.** `split(",")` and `split(r",\s*")`, `replace`, `contains`, `index_of`: what is looked for is the one thing that differs, so there is no second method for it, and no text that is read as a pattern by surprise, as a `.` in a name.
- **What nothing parts is its characters.** `split("")` gives them, and so does any pattern that finds nothing somewhere: a match of nothing at an end of the text parts nothing from the rest.
- **A text in a hole is a text.** `"{names.join(", ")}"` is written with the quotes it has anywhere, since the reader of a program knows in which hole it is. The quotes were to be escaped, and what is in a hole could not be moved out of it as it was, nor in.
- **A text with a form of its own is written as it is,** between `"""`: a JSON, a statement of SQL, a page, what a model is asked. Between `"` each quote and each brace of one had a `\` before it, and a level of a game copied into a test was rewritten sign by sign. There, a `\` is a `\` and a brace is a brace, and what is rare in such a text is what has a sign of its own: a hole, `{{name}}`. The lines of one stand as far in as the program around them, since what is before the last `"""` is not of the text.
- **A text between `"` ends on its line.** One that went on to the next was read to the next quote of the file, wherever it was, so a quote that was forgotten turned the rest of the file over, code into text and text into code, and the mistake that was said was of another line. Now it is of the line that has it.
- **Any character is written by its number,** `\u{e9}`, and one that is not seen, or that turns a line the other way, is shown so in a mistake and in the text of a failed test.

## Patterns

`r"(\w+)=(\d+)"` is a regular expression, in the signs that most languages share. It was that or a language of shapes of our own: a pattern is short where a parser written by hand is long and gets the ends wrong, and nobody has to learn it for Skelpy.

- **It is part of the program, and not a value.** So the compiler reads it: a mistake is told where it is, in the pattern, before the program runs; and the kind of what is found is known, a text, or a tuple with a place for each group, an `Option` for one that may be missing. In most languages the groups are numbers or names looked up when the program runs, and one too many is found by who uses it. What a person types is a text, and is looked for as one, `title.contains(typed)`, so nobody can send a pattern.
- **It takes time that grows with the text.** Many languages try the ways of a pattern one after another and go back, and a pattern such as `(a+)+$`, which looks harmless, takes longer than anyone waits on forty characters that someone chose. Here a text is read once from its end to its start, which says at each place whether a match can start there, and then forward, never back. What cannot be done so, to look ahead and to ask again for what a group took, is not in the language. A pattern costs [steps](computing.md#steps) by the text it reads, so a call that reads a very long one is stopped as any other is.
- **The same on every system.** The engine is Skelpy's own, one for the server and for the window, so a pattern finds in a browser what it found on the server, and what a replay of the log reads is what the call read. What a letter is comes from Unicode 17, in a table that `scripts/letters.ts` writes. Its tests hold it against the crate `regex` on patterns and texts drawn at random, and on every character there is.
- **What goes in place is a function's to say.** `replace_by(r"\d+", |n| ...)` is given what was found, where other languages have signs of their own in the text that is put, `$1`, which one that holds a `$` by chance breaks. `replace` puts the text as it is.
- **It is a shape.** A case of a `match` asks whether a text is all of a pattern, `r"\d+" -> ...`, beside the texts it may be. It names nothing that it finds: a name in a shape is a value that is there, and what `find` gives has a kind of its own.
- **There is one sign for each thing.** Flags come first and hold for all of the pattern, a group has no name, since what it takes is named where it is found, and an escape that means nothing is a mistake, which tells who comes from another language what is written here.

## JSON

`Json.read[Cave](text)` gives a `Cave`, or says why the text is none; `Json.write(cave)` gives the text.

- **The kind says what is read.** Most languages read JSON as a value of any form, which the program then looks into, and learns at the first text that is another where it was wrong. Here the program names a kind that it declares, the text is held to all of it at once, and what comes after is as sure as any other value. What the kind is, is known where it is written, so the reader of each is worked out once, by the compiler, and is sent to a window with the pure that reads.
- **A mistake is a value, and says where.** `item 1 of tiles of the JSON is "Lava", which is not a tag of Tile`. A text comes from outside, so one that is wrong is no mistake of the program, and does not stop it.
- **JSON has one form for each kind, in one place.** What `Json.write` writes, a service is sent, a widget is given, and `skelpy person` prints; what `Json.read` reads, an answer, an event of a widget, and a word of `skelpy call` are read as. There were four readers, each with a rule of its own for a time, a tag, or a list that is long.
- **What is written is what others read.** A `Time` is the text of ISO 8601, as JavaScript, Python, Go, and most services write one, and so is a `Duration`; both were a number of milliseconds, which another system reads as seconds as soon as not. So a number is read as neither, and no unit is guessed: one that counts seconds is an `Int`, and `Time.of_unix(seconds)` says so.
- **No number changes on its way.** JSON has one kind of number and says nothing of its size, and most readers make each a double, in which `9007199254740993` is another number and `0.1 + 0.2` is not `0.3`. A `Decimal`, and a whole number that a double does not hold, are written as the text of their digits, as most interfaces of money do. What is read is read by its digits, whichever way they come.
- **A name that no field has is passed by,** since what writes the text grows without a word to who reads it. A word of `skelpy call` and an event of a widget are written for the program they are given to, and there such a name is a mistake, which is said.
- **JSON of any form is an enum,** as any program would declare it, `Json.Object(fields)`, and `match` takes it apart. It is the language's so that packages agree on it. Its tags always have its name before them, since `Text(...)` and `List(...)` alone would be read as the kinds. A part of one is read as a kind as a text is, `Json.read[Move](sent.data)`: in most messages one field says what another holds, so the kind of that one is known only when the first was read.
- **There is no `to_json` of a record,** and no way to say another name or another form for a field. What a program sends is a record it declares for that, with the names the other side reads, and a pure from one to the other says every difference where it is seen.
- **It costs what a loop over the text costs.** A text is gone over once, and a value is made as it is read, with nothing between the two. Reading takes a step for each 8 bytes and writing one for each 16.

## Hashes and signatures

`said.bytes().sha256()` gives the hash of a message, `said.bytes().hmac_sha256(key)` its code under a key, and `key.verify(said.bytes(), seal, "ed25519")` says whether a signature is one of it by the key.

Before them a program could be sure of a message in two ways: a text compared with a secret, and a [gate](../reference.md#declarations), whose messages are signed as the language says. A message that another system signs its own way, a token of an identity provider, a file and the hash that its author printed, and a chain of records each held to the one before were out of its reach.

- **The program says how a message is signed, and the message does not.** Most libraries read a token whole and check it as its own head says. So a token that said `none` was taken by many, and one that said HMAC was checked with the public key as if it were a secret, which everyone has. Here the way is the last word of `verify`, one of seven that the compiler knows, and a value that is worked out does not stand there. What a token is made of, three parts of base64 and a JSON, a program takes apart in ten lines, and each of them is a decision that it makes where it is read.
- **The answer is a `Bool`.** A key that is none, a signature cut short, and a message changed are all `false`: which of them it is helps who tries, and a check that has one way to fail is not left half done. So a key that was written wrong lets no one in, which is seen at the first message, and never everyone.
- **A check belongs to an effect.** An effect runs on the server, and a pure that it calls does too; a window runs on the machine of who is checked. `verify` in a view, a flow, an invariant, or the start of a `shared` does not compile, also through a pure. What an effect found is written in the state, and that is read anywhere. Hashes and codes are worked out anywhere, since they prove nothing to anyone else: a window names a file by its hash before it sends it.
- **A secret stays one.** `hook.verify(body, code, "hmac_sha256")` checks a code with a key that the program never holds as a value. A code made with a secret, to be sent, is not here: it would be a value made from a secret, and where it may go, the header of one service, is said with systems as callers, step F2 of the [roadmap](../foundation-roadmap.md).
- **What is known to be broken is not here.** Two contents are made with the same MD5 or SHA-1, so neither proves which it was, and a program that asks for one is told so. SHA-2 is what the protocols that a program meets ask for. RSA has no key of less than 2048 bits.
- **A password is not a use of a hash.** SHA-256 is made to be fast, and a password is short. What keeps one comes with the [authenticators](foundation.md#identity), which hold a credential so that the program does not.
- **What is personal stays so.** The hash of a value that has few forms, a name, a phone number, a birthday, is the value to who tries them all. So it is as personal as what it was made of, as what any method gives is, and so is the answer of a check.
- **Each is measured, and counted.** Of a message 16 bytes are a step. A check is a number of steps by its algorithm and, for RSA, by its key: Ed25519 is 39 microseconds and 500 steps, P-384 half a millisecond and 5,200. So a call that checks a thousand signatures is stopped at the same one on every machine.
- **None of it is ours.** The hashes are those of the crate `sha2`, for the language and for what the server hashes and signs itself, which had several; signatures are checked by `ring`, as those of TLS are. The tests hold them to what the standards print, RFC 4231, 6979, 7515, 8032, and 8037, and to what OpenSSL signs; and none of those signatures is taken once a bit of it or of its key is changed, or its message is another.
