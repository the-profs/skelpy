---
name: skelpy
description: Write, change, check, and test programs in Skelpy, the language of .sky and .skyview files, where the screens and the server are one program and the compiler checks who may see and change each value. Use when a task touches a .sky or a .skyview file, sky.json, or a Skelpy program.
metadata:
  skelpy: "{{version}}"
  generated-by: "skelpy agents"
---

# Writing Skelpy

What is unlike other languages, and how to work, for skelpy {{version}}. You have likely seen little Skelpy: do not write it from what other languages do.

## The loop

Each step is a tool of the skelpy MCP server, or a command without one.

1. Read the sections the task needs: `list_sections`, then `get_documentation` with their ids, such as `reference/types/match` or `guide/personal-data`. Without the server, those that came with skelpy.
2. Write the change.
3. Check, `check` or `skelpy check --json`, and mend every mistake. The edits the compiler is sure of are made by `fix`, or `skelpy check --fix`. A mistake with a `kind` has a page: `get_documentation errors/<kind>`, or `skelpy explain <kind>`.
4. Test, `test` or `skelpy test`, and add one for the change. `simulate` runs each many times with messages late, repeated, and out of order: use it when effects send any or run by the clock.
5. Show the person what changed in the rules, not the code: `map` with `diff_from`, or `skelpy map --diff <old>`. They review who may call each effect, what it changes, and who sees what.

Never make a mistake go away by weakening a rule: an `allow`, a view, a `personal` mark, a `secret`. It says that the program would leak or break: mend where the value goes.

Ask, do not guess: `doc`, for what a program or a package declares, and of one name its rules and a test; `surface`, for what a screen receives and may call; `why`, for how a value reaches a screen or which events made it.

## Files and modules

- A program is a folder: `sky.json` names its entry, `"main": "app.sky"`. Its modules are the `.sky` files the entry imports, and each screen or component is a `.skyview`: a `<skelpy setup>` and an HTML `<template>` (`reference/views`).
- `orders.sky` is brought by `import orders`, and read as `orders.place(3)`, or by `import orders { place, Order }`; `billing/invoices.sky` is `billing.invoices`. There are no relative paths. What another file names is written with `export`. An import that nothing uses does not compile (`reference/modules`).
- Only the effects of a module write the `shared` values it declares: another module calls an exported effect. Keep a `shared`, the effects that write it, and its `invariant`s in one file.
- Modules do not import each other in a circle, and none imports the entry. When two need each other, the one that asks sends a message and names what runs after, `after 0.ms seats.take(course) key id then admitted(id) else waiting(id)`.
- Move a declaration or a whole module with `move`, or `skelpy move orders.place billing`: it rewrites every file that names it, and writes the `was` that keeps the log readable. To rename, write the new name and `was` with the old one, `shared bookings: List[Booking] = [] was orders`.
- The tests of `orders.sky` are in it, or beside it in `orders.test.sky`, which sees its private names.
- A comment just above a declaration says what it is for: `doc` shows it.
- A package is brought by `use shop.tax { vat }` once `skelpy add` has installed it. Do not change its files, in `packages/`.
- The log outlives the code. A record that has rows and whose fields change says how the old rows become new ones, `migrate Order 1 -> 2 { urgent: false }` (`reference/types/a-record-that-changes`). Before a new version runs on a log, `check` with `log`, or `skelpy check --log <file.log>`, says what of it would be lost.

## Values

- A number is of one kind and never changes it without a word: `Int` counts, `Decimal` is for a rate or a quantity, `Float` for a measure, `u8` to `i128` for bits, and money is `Money[eur]`, in cents, `500 eur` for 5.00, never a `Float`. `Decimal.of(n)` goes from one to another; `a.divide(b, 4, "half_even")` and `price.times(rate, "half_even")` say how they round.
- `now` is a `Time`, `10.min` a `Duration`, and `now - made > 10.min` compares two of them; `(now - made) / 1.min` is an `Int`. A day is a `Date`, `due + 30`; an hour of it a `TimeOfDay`, `"09:30"`; a time zone a `Zone`, `"Europe/Rome"`; the day or the hour of an instant is of a zone, `now.in_zone("Europe/Rome").date()`, and `day.at(opens, place)` is an hour of a day. One typed or worked out is an `Option`: `Zone.parse(typed)`, `Date.of_parts(year, month, day)`.
- `Map[Text, Int]`, written `["tea": 250]`, and `Set[Id]`, made by `Set.of([])`, are values: an effect writes an entry, `prices["tea"] <- 250`, or `drop prices["tea"]`, and `open <- open.with(id)` of a set. What changes row by row is a `List` of records with an `Id`. A tuple, `(1, "tea")`, is read by `pair.0`.
- A record is a value, copied with a change: `Order { ..order, total: 3 }`.
- `Json.read[Order](text)` reads a text of JSON as a kind, a `Result` whose `err` says what is wrong, and `Json.write(order)` writes one. JSON whose form is not known is a `Json`, an enum to match, `Json.Object(fields)` (`reference/types/json`).
- A hash is `text.bytes().sha256()`. An effect checks a signature, `key.verify(message, seal, "ed25519")`, or a code, `hook.verify(body, code, "hmac_sha256")` (`reference/types/hashes-and-signatures`).
- What may be missing is an `Option`: a row read by its id, `orders[id]`, a field of it, `orders[id].total`, and an entry of a map. It is tested before it is used, `if orders[id] is some(order) { ... }`, and a condition is a `Bool`: `allow admins[caller] is some`, never `allow admins[caller]`. There is no `null`, `!`, or `==` of an `Option`; `orders[id].total.default(0)` gives a value instead.
- What may fail for a reason gives a `Result[Slot, Reason]`, `ok(slot)` or `err(SoldOut)`, with an enum for the reasons, which its page says, `refusal take is some(why)`. `found?` gives what an `Option` or a `Result` holds, or ends the pure or the effect with it; in an effect it stands before the first write.
- A tag may hold values, `enum Shape { Circle(Float), Rect(Float, Float), Dot }`: for a thing of many kinds, each with its own parts, not a record of `Option`s.
- A value is taken apart by its shape, `some(order)`, `Rect(width, _)`, `Order { id, total }`, `(name, count)`, in a `match`, after `is`, and where a name is given, `for Order { id, total } in orders`. `match order.state { Paid -> 1, Open | Late -> 2 }` has a case for each value, and does not compile without one: name every tag rather than write `_`.

## Pures and effects

- A pure computes: its lines are `let`, `var total = 0` and `total = total + n`, `if`, `match`, `for item in items { ... }`, `while a { ... }`, `break`, `continue`, `return`, and the last is its value. It may call itself, and take and give functions, of the kind `pure(Item) -> Bool`. A function is in no state, record, or message.
- What is asked of a list is a method, one after another: `items.filter(|item| item.price > 5).sum(|item| item.price)`, and `map`, `filter_map`, `flat_map`, `find`, `any`, `all`, `count`, `mean`, `fold(start, |sum, item| ...)`, `min_by`, `max_by`, `sort_by`, `group_by`, `unique`, `partition`, `take`, `skip`, `slice`, `enumerate`, `zip`, `chunks`, `windows`, `join` (`reference/types/lists`). How many there are is `items.length()`; greatest first is `sort_by(|item| -item.price)`, by two things `sort_by(|item| (item.shelf, item.name))`; one changed is `items.with(2, item)`. There is no `sum(items)`, `reduce`, or `forEach`, and `contains` of a list is `has`.
- A text is taken apart by `split(",")`, `split_once("=")`, `lines()`, `chars()`, `slice(0, 3)`, and by a pattern, a regular expression between `r"` and `"`, given to a method: `line.matches(r"\d+")` of the whole text, `contains`, `find(r"(\w+)=(\d+)")`, an `Option` of a tuple of the groups, `find_all`, `split`, `replace(r"\s+", " ")`, `replace_by(r"\d+", |n| "<{n}>")`, and a case of a `match`, `r"\d+" -> 1`. A flag comes first, `(?i)`; there is no look-ahead, no `\1`, and no `$1` (`reference/types/patterns`). A text in a hole has its own quotes, `"{names.join(", ")}"`. Between `"""` a text of several lines, a JSON, is as it is written; its holes are `{{name}}`.
- An effect has no `var` and no `while`: it calls a pure for what it works out, then writes. Its header says what it gives, `-> Id`, its first line who may call it, `allow`, and `reject "sold out"` refuses with nothing written. A call's `Result` is read, `store(id)?` or a `match`.
- One effect changes one row. A change of two rows is a message: `after 0.ms other(x) key k then done(k) else undo(k)`, or `else nothing` when a refusal needs no answer. A time that is worked out is in parentheses: `after (start - 1.day) remind(id)` (`reference/crossing`).
- A record, an enum, and a pure may take kinds: `record Page[T] { rows: List[T] }`, said where it is used, `Page[Item]`, and `pure best[T](rows: List[T], by: pure(T) -> Int) -> Option[T]`, called `best(items, |item| item.price)` and never `best[Item](...)`. A value of `T` is kept, given, and compared with `==`; it has no field, no order, and no text, so take what it needs as a function, or ask the kind.
- What a kind can do is an interface: `interface Shape { pure area(self) -> Float }`, `implement Shape for Circle { pure area(self) -> Float { self.radius * 2 } }`, asked for by `pure total[T: Shape](all: List[T]) -> Float`, called `circle.area()`. Of the language: `T: Ordered`, `T: Key`, `T: Shown`, `T: Number`. An interface is no kind: `List[T]` and never `List[Shape]`, and values of several kinds are an enum.

## Who sees and who changes

- A screen shows rows only through a `flow` and a `view`. A `personal` value reaches only the window of its person.
- A program of many companies keeps them apart with `tenant Company members Member`: the compiler adds to each row the company it belongs to and fills it, and an effect and a window read their company's rows only. Add no company field and no filter by hand (`reference/organisations`).
- Who may work on a row is a row of data: `relation members of Project in memberships by project`, and `allow caller in project.members as Owner` in an effect, a view, or a screen. An effect that reads it `locks memberships`. Do not repeat the membership test as a `where` or a `for`. A person of another organisation is a guest of a relation `across tenants` (`reference/relations`).

## Tests

Write `test "..." { ... }` in the program, `for all (n: Int)` after its name for any value, or `for each ((n, half) in [(4, 2), (9, 4)])` for some. `let shelf = shelves[id]?` reads what is there. The line after a call that is not done says so, `expect reject "sold out"` or `expect failure forbidden`. A test reaches no system: say what each answers, `bank.post("/charges", _) -> "taken"`, and give a connection its tables, `database shop "create table ..."` (`reference/tests`). `at once { buy(id) as anna  buy(id) as bruno }` makes calls at the same moment, for `simulate`. `skelpy bench` times `bench "..." { let all = made(1_000)  measure { sorted(all) } }`.

## On a program that runs

A program that runs is read through its server, never by opening its log: the one that holds the log on this machine, or the one `skelpy mcp --remote <url>` names, with the operator's key.

1. Read first: `server_events` and `server_log` for what happened, `server_state` for a value or a row, `why` for the events that made it, `server_status` for what waits to run and why. A person's value is never shown.
2. Tell the person what you found, and which change would mend it.
3. The state changes only by an effect the program has, `server_call`, as the operator; `map` says which effect changes what. A person is forgotten with `server_forget`. Each first asks the person, with what it will do, and runs only on their yes, once. After a no, stop: do not call it again, nor reach the same change another way.
4. Read again what it did.
5. When no effect does it, change the program, not its data: write the effect, check, test, show the map, and `check` with the `log`. Then `skelpy dev --take-over`, or the built server with `--take-over`, takes the place of the one that runs without stopping it.
