# Kinds a program makes

Status: built in part, on main and not released yet, step D5 of the [foundation roadmap](../foundation-roadmap.md). [Tags that hold values](#tags-that-hold-values) are built; records, enums, and pures that take kinds, and interfaces, are next. The [reference](../reference.md#tags-that-hold-values) says how each form is written, and [the bytes of a value](../spec/values.md) how a tag is kept.

A program had two ways to make a kind of its own: a record, which holds every one of its fields, and an enum, which is one of its names and holds nothing. What is one of many, each with its own parts, a payment in cash, by card, or with a voucher, was a record with a field for each way, most of them `none`, and a tag beside them that said which to read. Nothing kept the two together.

## Tags that hold values

`enum Shape { Circle(Float), Rect(Float, Float), Dot }`: a tag holds a value of each kind it says, or nothing.

- **By place, and not by name.** What a tag holds is a value or two, whose places are plain, as a tuple's are. One of more parts holds a record, `Paid(Receipt)`, which has names, a version, and a `migrate`. A second way to name fields would have needed all three again.
- **A `match` reads it.** `Rect(width, height) -> width * height` has a shape for each place, so one tag inside another is read in one case, and the cases are held to every value, those inside among them: the mistake names `Node(Leaf, _, Node(_, _, _))` when that is what is left out. A tag of a `match` that holds values says its places, `Circle(_)`, so one that is given a value later is a mistake at each case that reads it as it was; `is Circle` asks which tag it is, and no more.
- **It is made whole.** `Rect(3, 4.5)` is a value and not a call: a tag is no function, and is not given to one, since `|w| Rect(w, 1)` says the same and which of its places the value goes to.
- **It may hold itself.** A tree is `enum Tree { Leaf, Node(Tree, Int, Tree) }`, with no word for a reference: a value is never changed where it is, so what is shared is not told from what is copied. An enum no value of which could be made, as every tag needs another, does not compile, and neither does a record that holds itself.
- **It is a key when what it holds are keys,** in the order of its name and then of what it holds. So a map from a seat, `Row(Int, Text)` or `Standing`, needs no text made of the two.
- **One value alone stays one value.** A column of a database, an input, a word of a screen's address, the role of a member, what a flow is sorted by, and a hole of a text take an enum whose tags hold nothing. What a tag that holds values would be there is the program's to say, with a `match`.
- **In JSON it is an object of its name,** `{"Circle": 2}`, as `serde` writes one, and as a `Result` was already: `{"ok": 3}`. A tag that holds nothing is a text, as it was, so an enum given a tag that holds values answers the others as before.

**A person's value stays theirs inside a tag.** `enum Payment { Cash, ByCard(Card) }`, where `Card` has a `personal` field: the kind `Payment` carries a person's data, so every rule asks of it what it asks of a row, what a message may carry, what a model is told, what a window sees. A tag made with a person's value is of that person, and what a case names of it is too. `forget` clears it where it is held.

**It is kept as it is.** A tag that holds values has a byte of its own in the log, its name, and what it holds. The root of a log says what the tags of each enum hold, so a program that gives a tag another kind is held to the values the log has: one that has none of that tag opens, and one that has says which value does not fit. A record inside a tag goes through the steps of its `migrate`, and an enum that takes another name says so with `was`.

**What it costs.** A tag and what it holds are one piece of memory. A `match` compares its name once and copies what the case names; a value a case takes out of a tag nothing else holds is moved, so walking a tree and making the next one copies no branch it keeps.
