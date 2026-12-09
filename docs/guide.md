# Guide

Skelpy programs are read from the top: where the data lives, then the functions, then the screen.

```sky
shared stock = 5

pure after_buy() -> Int {
  stock - 1
}

effect buy() {
  allow anyone
  stock <- stock - 1
}

screen Page {
  local open = false
  presence typing = false

  column gap 12 {
    button "buy" -> buy()
    text "{stock} left"
    text "then {preview after_buy()}"
  }
}
```

## Where a value lives

The keyword at the declaration is the place. It does not change later.

| Place | Who has it | How it changes |
| --- | --- | --- |
| `shared` | The server. Every session reads the latest commit | `<-` inside an `effect` |
| `local` | This window only | `=` |
| `presence` | This window, visible to the others on the same screen with the same arguments while it is awake | `=` |
| `secret` | The server. It never crosses to the device | Not from the screen |

`presence` lasts as long as the connection. It is not written into `shared`, and it is not stored in the log. A window in `Chat("dev")` is with the other windows in `Chat("dev")` and not with those in `Chat("xy")`, and `presence.count` counts the windows there, this one with them. `presence online = false across` is shared with every window on the screen, whatever its arguments.

`=` updates `local` and `presence`. `<-` is the only write of `shared` state. On a row it replaces the row. On a field, `orders[id].total <- held.total + 120 eur` changes that field, where `held` is the row, named by `if orders[id] is some(held)`. A `pure` cannot use `<-`.

## Functions

There is no `fn`.

- `pure` computes a value. The device may run it as a preview. It does not commit. An effect, a screen or a test may call a `pure`. When an effect does, the pure reads the state the effect has written so far, and the effect has to lock whatever the pure reads, through the pures it calls in turn, as it would if it read that state itself.
- `effect` is a transaction on `shared` state, or a call to a `secret`. Not both in the same body. It ends by appending one event, or by appending nothing.

`allow` is required. Without it, the program does not compile. It is the rule for who may run the effect or see the view. `allow anyone` is the open rule. A failed `allow` is `failure forbidden`. `reject "sold out"` is a refusal the effect writes itself, and a test can expect that text.

An effect walks a list it holds with `for`, and says how many items it walks at most. A checkout sends a message for each line of the cart, each with the line's own key, so each line is taken once, however the server delivers them:

```sky fragment
effect checkout() {
  allow anyone
  if carts[caller] is some(cart) {
    for line in cart.lines limit 20 {
      after 0.ms take(line.product, line.qty) key line.id else short(caller)
    }
  }
}
```

The limit is from 1 to 100, and a list longer than it fails the call with `unavailable`, which changes nothing. The body sends messages, refuses, makes names with `let`, asks with `if`, and writes the row the effect writes anyway; a row of each item is another row, which a message writes. Two lists of one kind are added with `+`: `cart.lines + [line]`.

An effect body runs on a snapshot of the committed state. Other sessions do not see a draft. Two effects that touch the same value run one after the other. The second sees the first commit.

## The screen

`screen` is what one window draws. The built-in pieces are `column`, `row`, `text`, `button`, and `input`. They are words only where a piece of a screen starts, and a record or a parameter may use them as names. `gap`, `pad`, and `face` are arguments. An `input` takes `label "Name"`, the text that names it and stays when it holds text, `placeholder "Your name"`, the text it shows while it is empty, and `check` with `hint`, the pure that decides whether the text is right and the message to show under the input when it is not. The four come in any order. A `check` pure takes the `Text` that was typed, `pure has_at(address: Text) -> Bool { address.contains("@") }`, and an input that is refused sends nothing. `input address ... -> join(address)` sends the call once, when the person presses Enter, and the input is emptied when the call commits; what is typed before that stays in the window. `live 300.ms` sends it as it is typed instead, after that pause, which is for a search. `examples/signup/signup.sky` has all four.

`button "buy" -> buy()` is an action. On a function, `->` is the result type: `pure after_buy() -> Int`. An effect says what it gives the same way, `effect place(total: Money[eur]) -> Id`, and what it gives is its last line, `id`. The compiler checks that the line is that kind, and `let id = place(5 eur)` in a test has it.

`"{stock} left"` is text with an expression in braces. Braces inside quotes do not open a block.

`local` on a screen stays on that window. `preview` of a `pure` runs there too, so the screen can show the next stock before the effect has committed.

`go Seats(room.id)` moves the window to another screen, and `back()` to the one before. Each screen has an address, `/Seats/<id>`, which the browser shows: a reload stays on the screen, a link opens it in another window, and the browser's back and forward go where the window was. The server opens an address only if the screen's `allow` holds for whoever opens it, so `screen Desk { allow caller == operator ... }` at `/Desk` shows the first screen to anyone else. Since the arguments are written in the address, a screen takes an `Id`, an `Int`, a `Text`, a `Bool`, a `Money`, or a tag, and never a row or a personal value: it takes the row's `Id` and finds the row in a flow. `examples/rooms/rooms.sky` has a screen for each room.

A `view` is the shape of a record a screen is allowed to receive.

```sky
record Order {
  id: Id
  total: Money[eur]
}

shared orders: List[Order] = []

view Register(Order) {
  allow anyone
  id
  total
}

flow rows(orders) as Register limit 20

screen Page sees Register {
  for item in rows key item.id {
    text "{item.total}"
  }
}
```

A field that `Register` does not list cannot be named on that screen, and it is not in what the window receives. The full record stays on the server.

`flow` is a window over a `shared` collection: a view, a `where`, a `sort`, and a `limit`. The device receives that window, not the collection. Every flow names its view, a row reaches a window only when the view's `allow` holds for it (`allow owner == caller` sends each person their own rows), and a screen reads a flow only when its view is in the screen's `sees`. A `where` and a `sort` read the fields the view shows, since a window learns which rows it is sent and in what order; the one exception is `owner == caller`, which only says which rows are the caller's own. A count, a sum, or a mean of a flow on a screen, `{count(open) { o in true }} open`, is worked out on the server over all the rows the window may see, and the window receives only the number.

## Records, money, identity

Names of screens, views, and types are CapitalCase. Values and functions are snake_case.

```sky
record Order {
  id: Id
  total: Money[eur]
}
```

`Id` is an identity, not a list index. `orders[id]` finds a row. `orders[0]` on shared data is an error, because positions move when someone inserts a row.

`caller` is the identity of whoever is calling. A window has a cookie, and the cookie is who it is: the same cookie is the same `Id` today, tomorrow, and after the server restarts. The log keeps a hash of the cookie, not the cookie, so a copy of the log is not a way into anyone's account. The cookie is set by the first answer a window gets, the page or the socket, and it is `Secure` when that request came over https, directly or through a proxy that the server trusts (`SKELPY_TRUST_PROXY=1`) and that says so in `x-forwarded-proto`. A server reached by a name over plain http says once that its cookie cannot be `Secure`. A second browser, or a cleared cookie, is a new person, unless the person says otherwise at `/account`: one device shows a code, and the other types it and is the same person from then on. A code works once and runs out in five minutes, and `/account` can sign the other devices out. An `Id` is never given twice, not to two people and not to two rows made with `Id.new()`, and a restart does not change that.

`Money` is an integer number of minor units. `120 eur` is 1.20 EUR. There is no float literal: money that cannot be written as cents cannot be written.

`Int` is a 64-bit integer. On the device it is a `BigInt`, not a JavaScript number.

The kinds are checked when the program loads. `count <- "a"` where `count` is an `Int`, `Item { id: caller }` where `Item` has more fields, `price: 1 usd` where the field is `Money[eur]`, `if count { ... }`, and `buy("x")` where `buy` takes an `Id` do not compile, and the message gives the line and the two kinds. What the program does not fix, such as the rows of a collection that nothing writes into, is left open and is not refused. [The reference](reference.md#what-the-compiler-checks) lists what is checked and what is not.

## Forms

A form gathers what a person types and sends it once:

```sky fragment
screen Rooms {
  local title = ""
  local seats = 1

  form {
    input title label "Title"
    input seats: Int label "Seats" hint "a whole number"
    button "Open" -> open_room(title, seats)
    if refusal open_room is some(why) {
      text "{why}"
    }
  }
}
```

The button sends `open_room` once a press, and Enter in either input presses it. `seats: Int` is read as a number as it is typed; "twelve" is said under it and never sent. When the room is opened, the inputs go back to `""` and `1`; when it is refused, they keep what was typed and the reason appears under them. `examples/rooms/rooms.sky` is this form whole.

## Tests

Tests live in the same file as the program.

```sky fragment
test "two buys drop the stock" {
  session anna
  session luigi
  stock = 5
  buy() as anna
  buy() as luigi
  expect stock == 3
}
```

Inside a test, `stock = 5` sets the starting state, on the test's first lines, before it calls an effect. It is not an event. From then on only the effects the test calls change the state, as on a server, so a test does not write it with `<-`. `buy() as anna` runs the effect as that session. `expect reject "sold out"` checks a refusal.

`skelpy test file.sky` runs these blocks. In a test, `open_slot("19:00", 4) as operator` calls an effect as the operator, and `expect failure forbidden` and `expect reject "text"` follow the call they check. A row that may be missing is `none` or `some`. `orders[id] is some` asks whether it is there, `orders[id] is none` asks whether it is not, and `if orders[id] is some(found) { ... }` names what is in it. In an `expect`, a field of the row compares directly, `expect orders[id].total == 2`, and `expect orders[id].state is Paid` is the same for a tag. If the row is not there the line fails, which is what it says. Anywhere else a field of a row that may be missing is an Option, and the compiler asks for `is some` first. In an `allow` or an `if`, `orders[id] is some(held) and held.owner == caller` names the row and reads `held` only when the row is there. A test may call any `pure`, and the pure reads the state at that line. `bun test` runs the interpreter suite in this repository.

A rule that must always hold is written once, as an `invariant`, and every test checks it after each line:

```sky fragment
invariant count(slots) { s in s.seats_left < 0 } == 0
```

A test runs one line after another, with each message delivered at once. A server does not: a message waits while the server is busy or stopped, two people act at the same time, a message comes twice. `skelpy test app.sky --simulate` runs each test a thousand times with those things happening between its lines, chosen by a seed, and checks the invariants after each step. When a seed breaks a rule, it says which, with the steps, and `--seed` replays it. A test that needs one thing done before the next says so with an `expect`, which waits for the messages that can be delivered: "Anna's booking is confirmed" before "Anna cancels".

## Personal data

A field or an argument can be marked `personal`, with the person it belongs to:

```sky
record Customer {
  id: Id
  personal name of id: Text
}
```

What is personal is the field of the record that marks it: `customer.name` is personal, and the `name` of another record that does not mark it is not. A value of a record that holds a personal field carries it, so two customers compared with `==` are compared in their names too, and that comparison cannot decide a `reject`, a `tell`, or an `allow`. Whether a row is there, `customers[id] is some`, is not personal. Where the compiler cannot know the record of a value, as for a collection with no declared kind that nothing writes, a field is taken as personal when any record marks a field of that name.

A person's value is of the kind `Personal[Text]`, and so is whatever is made from it: a `let`, a text with it in a hole, an item of a list that holds it, and what a pure gives that reads it or is given it. The compiler follows the kind, and not the names, wherever the value goes. A pure may say that its parameter is a person's, `pure initial(n: Personal[Text]) -> Text`, and what it gives is then a person's too. A field and an effect's parameter say whose it is instead, `personal name of id: Text`, since `forget` needs to know.

The log keeps each call with what its caller sent. An argument that a write puts in a personal field is kept there as the person's whose field it is: `add_note(text: Text)` that writes `Note { owner: caller, body: text }` keeps `text` in the log as the caller's, and a teacher's `mark(id, grade)` that writes `enrolments[id].mark` keeps `grade` as the student's, so `forget` clears it from the log as well as from the row. An argument sent on to a personal parameter of another effect is taken as personal where it is sent, `personal text of caller: Text`.

What a person types as their own is checked like any argument: `if name == "" { reject "write your name" }` refuses, since the refusal goes to that person. A value of someone else, or one read from a row, does not decide a refusal.

A personal value goes to another effect, in a call or a message, only to be filed as the same person's. In `projects/courses` a student enrols through the catalog, which knows the course's teacher, and the enrolment is kept by another module:

```sky fragment
// catalog.sky
effect enrol(course: Id, personal name of caller: Text) { ... after 0.ms enrolments.ask(course, found.teacher, caller, name) key attempt else not_enrolled(attempt) }
// enrolments.sky
effect ask(course: Id, teacher: Id, student: Id, personal name of student: Text) locks enrolments { allow caller == clock ... }
```

`ask` takes `name` as `student`'s, and the message gives `caller` for `student`: the compiler checks that the person matches. The message holds the name marked as that person's, so a `forget` before it is delivered clears it there too.

`forget` removes that person's marked values. What is read of one afterwards is the empty value of its kind, `""`, `0`, `0 eur`, `false`, `none`, or `[]`, so a count or a sum of what is left no longer counts it. It rewrites them in the log, in the live state, in a message that has not been delivered yet, and in the checkpoints this process holds. The event that records the deletion does not contain the deleted values. A copy already committed on another log receives a deletion. `forgotten caller` is true only when the local index is empty and every delivered copy has been confirmed deleted. Until the acknowledgement, `forgotten` is false, even when the text on this log is already gone. A node that never answers leaves `forgotten` false.

The log keeps a person's values sealed with a key of theirs, in a file beside it, `<file.sky>.log.keys`, and `forget` deletes that key. So a copy of the log made with `skelpy copy`, or a backup of the disk, holds nothing of a forgotten person that anyone can read, and it is not rewritten. Back up the file of keys apart from the log: without it, the log has no one's personal values.

## What gets committed

The log is append-only. A successful effect adds one event. A call of another effect stays in that same event: a `reject` anywhere in the chain appends nothing. A write of a row records that row, not the rest of the collection. Commits that are ready in the same turn share one `fsync`, and the acknowledgement is sent after it. Compaction rewrites the file, and so does `forget`, because both change bytes that were already written. The folded state, the patches, and `skelpy dev --at` read that log. The device does not download it.

## Brackets

| Form | Role |
| --- | --- |
| `( )` | Calls, arguments, grouping |
| `{ }` | Blocks. A record has its type before the brace: `Order {` |
| `[ ]` | Lists and identity access: `orders[id]`, `Money[eur]` |

The programs in this repository open a block with `{` at the end of its header and close it with `}` alone on the following line. A record is one field per line, in that same shape. That is the form to copy. The compiler follows the braces, not the line breaks, so a record written on a single line is the same program. Indentation is for the reader.

Comments are `//`.

The closed keyword list is in the [reference](reference.md). A package adds names. It does not add keywords.
