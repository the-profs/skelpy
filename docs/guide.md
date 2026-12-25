# Guide

A Skelpy program is a folder. Its `.sky` files are read from the top: where the data lives, then the functions, then the effects that change it. Its `.skyview` files are its screens, each the setup of one window and its template.

```sky
export shared stock = 5

export pure after_buy() -> Int {
  stock - 1
}

export effect buy() {
  allow anyone
  stock <- stock - 1
}
```

```skyview
<!-- Page.skyview -->
<skelpy setup screen>
  import app { after_buy, buy, stock }
  local open = false
  presence typing = false
</skelpy>

<template>
  <main>
    <button @click="buy()">buy</button>
    <p>{stock} left</p>
    <p>then {preview after_buy()}</p>
  </main>
</template>
```

The folder holds a `sky.json` that names the entry, `{ "name": "shop", "version": "0.1.0", "main": "app.sky" }`, and a view imports the entry by the name of its file, `import app`, as it imports any module.

## Where a value lives

The keyword at the declaration is the place. It does not change later.

| Place | Who has it | How it changes |
| --- | --- | --- |
| `shared` | The server. Every session reads the latest commit | `<-` inside an `effect` |
| `local` | This window only | `=` |
| `presence` | This window, visible to the others on the same screen with the same arguments while it is awake | `=` |
| `secret` | The server. It never crosses to the device | Not from the screen |

`presence` lasts as long as the connection. It is not written into `shared`, and it is not stored in the log. A window in `Chat("dev")` is with the other windows in `Chat("dev")` and not with those in `Chat("xy")`, and `presence.count` counts the windows there, this one with them. `presence online = false across` is shared with every window on the screen, whatever its arguments.

`=` updates `local` and `presence`. `<-` is the only write of `shared` state. On a row it replaces the row. On a field, `orders[id].total <- held.total + 120 eur` changes that field, where `held` is the row, named by `let some(held) = orders[id] else { reject "that order is gone" }`, or by `if orders[id] is some(held)`. A `pure` cannot use `<-`.

## Functions

There is no `fn`.

- `pure` computes a value, with loops, and with functions it is given ([below](#what-a-pure-works-out)). The device may run it as a preview. It does not commit. An effect, a screen or a test may call a `pure`. When an effect does, the pure reads the state the effect has written so far, and the effect has to lock whatever the pure reads, through the pures it calls in turn, as it would if it read that state itself.
- `effect` is a transaction on `shared` state. It may ask a `secret` first, a database, a model, or a service: every ask comes before the first write. It ends by appending one event, or by appending nothing.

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

A screen is a `.skyview` file, `Page.skyview` for the screen `Page`. `<skelpy setup screen>` says what one window holds and may do: the modules it imports, its `params(...)`, its `allow`, its `local` and `presence` values, and `own` values, which stay on the device. `<template>` is how it looks, in HTML, styled by any CSS: `app.css` beside the program, or a stylesheet the view imports with `style "home.css"`. Skelpy passes values and states, never a look.

`{stock} left` in a template is a text with an expression in braces, put in as text, never as markup. `:aria-busy="pending buy"` is an attribute whose value is an expression. `@click="buy()"` is an action: an effect called, `go Seats(room.id)`, `back`, or `open = not open` on a `local` or an `own` value. `s-if` and `s-for` show an element when a condition holds and once for each row. `s-model="name"` binds an input to a value of the window, and `s-model="draft.item"` to a field of one. On a function, `->` is the result type: `pure after_buy() -> Int`. An effect says what it gives the same way, `effect place(total: Money[eur]) -> Id`, and what it gives is its last line, `id`. The compiler checks that the line is that kind, and `let id = place(5 eur)` in a test has it.

`local` on a screen stays on that window. `preview` of a `pure` runs there too, so the screen can show the next stock before the effect has committed.

`go Seats(room.id)` moves the window to another screen, and `back` to the one before. Each screen has an address, `/Seats/<id>`, which the browser shows: a reload stays on the screen, a link opens it in another window, and the browser's back and forward go where the window was. The server opens an address only if the screen's `allow` holds for whoever opens it, so a screen whose setup says `allow caller == operator` shows the first screen to anyone else at its address. Since the arguments are written in the address, a screen takes an `Id`, a number, a `Text`, a `Bool`, a `Money`, a `Time`, a `Duration`, a `Date`, or a tag, and never a row or a personal value: it takes the row's `Id` and finds the row in a flow. `examples/rooms` has a screen for each room.

A component is a `.skyview` too, without `screen`, used as a tag, `<Price :amount="item.total" class="text-lg" />`, with typed props, events, and slots, as in Vue. [The reference](reference.md#views) has every attribute and rule.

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

export flow rows(orders) as Register limit 20
```

```skyview
<!-- Page.skyview -->
<skelpy setup screen>
  import app { rows }
</skelpy>

<template>
  <ul>
    <li s-for="item in rows key item.id">{item.total}</li>
  </ul>
</template>
```

A field that `Register` does not list cannot be named on that screen, and it is not in what the window receives. The full record stays on the server. No one writes what the screen receives: the compiler works it out from what its template reads, and a view's `allow` says who may read it.

`flow` is a window over a `shared` collection: a view, a `where`, a `sort`, and a `limit`, the rows a window holds, 100 when it says none and at most 1000. The device receives that window, not the collection. Every flow names its view, and a row reaches a window only when the view's `allow` holds for it (`allow owner == caller` sends each person their own rows). A `where` and a `sort` read the fields the view shows, since a window learns which rows it is sent and in what order; the one exception is `owner == caller`, which only says which rows are the caller's own. A count, a sum, or a mean of a flow on a screen, `{count(open) { o in true }} open`, is worked out on the server over all the rows the window may see, and the window receives only the number.

## Records, money, identity

Names of screens, views, and types are CapitalCase. Values and functions are snake_case.

```sky
record Order {
  id: Id
  total: Money[eur]
}
```

`Id` is an identity, not a list index. `orders[id]` finds a row. `orders[0]` on shared data is an error, because positions move when someone inserts a row.

`caller` is the identity of whoever is calling. A window has a cookie, and the cookie is who it is: the same cookie is the same `Id` today, tomorrow, and after the server restarts. The log keeps a hash of the cookie, not the cookie, so a copy of the log is not a way into anyone's account. The cookie is set by the first answer a window gets, the page or the socket, and it is `Secure` when that request came over https, directly or through a proxy that the server trusts (`SKELPY_TRUST_PROXY=1`) and that says so in `x-forwarded-proto`. A server reached by a name over plain http says once that its cookie cannot be `Secure`. A second browser, or a cleared cookie, is a new person, unless the person says otherwise at `/account`: one device shows a code, and the other types it and is the same person from then on. A code works once and runs out in five minutes. `/account` lists the person's devices, with when the server last saw each, and signs out one, or all the others at once. An `Id` is never given twice, not to two people and not to two rows made with `Id.new()`, and a restart does not change that.

`Money` is an integer number of minor units. `120 eur` is 1.20 EUR, and `1.5 eur` does not compile: money that cannot be written as cents cannot be written.

A number that is not money is of the kind that holds it:

- `Int`, a 64-bit integer, is for what is counted: seats, stock, a turn. On the device it is the same 64 bits, not a JavaScript number.
- `Decimal` is for what a person writes with a point and expects back as written: a tax rate, a weight, a quantity. `0.1 + 0.2` is `0.3`. It has up to 38 digits, and nothing rounds it but a method that says how.
- `Float` is for what is measured or worked out with a root or a sine: a temperature, a position, a distance. It is fast and holds very large and very small numbers, each to the nearest it has, so `1e-1 + 2e-1` is `0.30000000000000004`. An amount never meets one.
- `u8`, `i32`, `u64`, and the others of a fixed size are for what comes in that many bits: a register of a device, a field of a protocol, a hash. `&`, `|`, `^`, `~`, `<<`, and `>>` work on their bits, and on an `Int`'s.

```sky
record Weighing {
  id: Id
  grams: Decimal
  total: Money[eur]
}

shared weighings: List[Weighing] = []
shared vat = 0.22

pure price(per_kilo: Money[eur], grams: Decimal) -> Money[eur] {
  per_kilo.times(grams.divide(1000, 6, "half_even"), "half_even")
}
pure with_vat(net: Money[eur]) -> Money[eur] { net + net.times(vat, "half_even") }

// The scale sends its state in one byte: bit 0 says that the weight is still, bit 1 that it is too much.
pure steady(state: u8) -> Bool { state & 1 == 1 and state >> 1 & 1 == 0 }

effect weigh(state: u8, grams: Decimal) {
  allow anyone
  if not steady(state) {
    reject "wait for the scale"
  }
  let id = Id.new()
  weighings[id] <- Weighing { id: id, grams: grams, total: with_vat(price(1250 eur, grams)) }
}

test "a weight is priced to the cent, once it is still" {
  session anna
  weigh(0b10, 200) as anna
  expect reject "wait for the scale"
  weigh(1, 312.5) as anna
  expect sum(weighings, 0 eur) { w in w.total } == 477 eur
}
```

At 12.50 EUR a kilo, 312.5 grams are 3.90625 EUR, and `times` says how that is rounded to the cent. A number written takes the kind of its place, so `weigh(1, 312.5)` gives a `u8` and a `Decimal`, and `divide(1000, ...)` a `Decimal`. A value never changes its kind so: `grams * count`, with `count` an `Int`, does not compile, and `grams * Decimal.of(count)` does. A result that its kind does not hold stops the effect, and nothing is written. [The reference](reference.md#numbers) has every operator and method.

The kinds are checked when the program loads. `count <- "a"` where `count` is an `Int`, `Item { id: caller }` where `Item` has more fields, `price: 1 usd` where the field is `Money[eur]`, `if count { ... }`, and `buy("x")` where `buy` takes an `Id` do not compile, and the message gives the line and the two kinds. What the program does not fix, such as the rows of a collection that nothing writes into, is left open and is not refused. [The reference](reference.md#what-the-compiler-checks) lists what is checked and what is not.

## Time, days, and small tables

A moment is of the kind that says what is known of it:

- `Time` is an instant: when a row was made, when a message is due. `now`, in an effect, is one.
- `Duration` is a length of time, `10.min` or `2.days`. Two times are one apart, and a time moves by one.
- `Date` is a day of the calendar: a birthday, the day a bill is due. It moves by a count of days, `due + 30`, or by `due.plus_months(1)`.
- `Zoned` is an instant as the clocks of a place show it. The day and the hour of an instant are not the same everywhere, so a program names the place, `now.in_zone("Europe/Rome").date()`.

A table a program keeps small, a price for each code or a fee for each car park, is a `Map`, and values each kept once are a `Set`. Rows that people add and change stay a `List` of records.

```sky
record Parking {
  id: Id
  plate: Text
  area: Text
  since: Time
}

shared parked: List[Parking] = []
shared fees: Map[Text, Money[eur]] = ["centre": 250 eur, "station": 180 eur]
shared residents: Set[Text] = Set.of(["AB123CD"])

pure fee_of(area: Text) -> Money[eur] {
  if fees[area] is some(fee) { fee } else { 100 eur }
}
// Each hour begun is paid, and a Sunday in Rome is free.
pure hours_paid(since: Time, until: Time) -> Int {
  if since.in_zone("Europe/Rome").weekday() == 7 { 0 } else { (until - since + 1.hour - 1.ms) / 1.hour }
}

effect park(plate: Text, area: Text) -> Id {
  allow anyone
  let id = Id.new()
  parked[id] <- Parking { id: id, plate: plate, area: area, since: now }
  id
}

effect leave(id: Id) -> Money[eur] {
  allow anyone
  let some(car) = parked[id] else { reject "no such car" }
  drop parked[id]
  if residents.has(car.plate) { 0 eur } else { fee_of(car.area) * hours_paid(car.since, now) }
}

test "an hour begun is paid" {
  let monday = Date.of(2026, 12, 21).at("09:30", "Europe/Rome").time()
  expect hours_paid(monday, monday + 60.min + 1.s) == 2 and hours_paid(monday, monday + 2.hours) == 2
  expect hours_paid(monday - 1.day, monday) == 0
  let resident = park("AB123CD", "centre") as anna
  let owed = leave(resident) as anna
  expect owed == 0 eur and count(parked) { p in true } == 0
}
```

`fees["centre"]` is an `Option`, since an area may have no fee; `is some(fee)` names it, and `fees[area].default(100 eur)` is the same pure in fewer words. `(until - since) / 1.hour` is an `Int`, how many whole hours; a `Duration` is not a number until it is divided by another. A text shows each as a person reads it, `{95.min}` as `1h 35min` and a `Date` as `2026-12-21`, and `Date.parse(text)` gives an `Option` of what a person typed. Two values that go together without a record are a tuple, `(plate, 2)`. [The reference](reference.md#time-and-the-calendar) has every operator, method, and zone.

## What may fail, and a case for each

A call that may fail for more than one reason gives a `Result`: `ok` of what was asked for, or `err` of why there is none. `?` gives what a `Result` or an `Option` holds, or ends the pure or the effect there with it, and `match` has a case for each value:

```sky
enum Reason { NoTable, Full(Int) }

record Table {
  id: Id
  seats: Int
  taken: Int
}

shared tables: List[Table] = []

pure seated(table: Table, people: Int) -> Result[Int, Reason] {
  let_in(table.seats - table.taken, people)
}

pure let_in(free: Int, people: Int) -> Result[Int, Reason] {
  match free {
    n if n < people -> err(Full(n))
    n -> ok(n - people)
  }
}

effect add_table(seats: Int) -> Id {
  allow anyone
  let id = Id.new()
  tables[id] <- Table { id: id, seats: seats, taken: 0 }
  id
}

effect sit(id: Id, people: Int) -> Result[Int, Reason] {
  allow anyone
  let table = tables[id].or_err(NoTable)?
  let left = seated(table, people)?
  tables[id].taken <- table.taken + people
  ok(left)
}

effect welcome(id: Id, people: Int) -> Text {
  allow anyone
  let left = sit(id, people)
  match left {
    ok(0) -> "the last seats are yours"
    ok(n) -> "{n} seats are left"
    err(NoTable) -> "there is no such table"
    err(Full(0)) -> "the table is full"
    err(Full(free)) -> "only {free} are free"
  }
}

test "a table fills" {
  let table = add_table(4) as operator
  let first = welcome(table, 3) as anna
  expect first == "1 seats are left"
  let second = welcome(table, 2) as marco
  expect second == "only 1 are free"
  expect sum(tables) { t in t.taken } == 3
}
```

A tag may hold values, as `Full(Int)` holds how many seats were free, and a case reads them by a name or another shape. Leave out `err(Full(free))` and the program does not compile: `match` says the value it has no case for. Add a tag to `Reason`, and every `match` that must say something of it is a mistake until it does. A refusal the person reads is still a `reject`, which keeps nothing of what the call did; a `Result` is for the caller that goes on. [The reference](reference.md#match) has every shape a case takes.

## What a pure works out

An effect decides and writes; what has to be worked out, a pure works out. Its braces hold lines, and the last is the value it gives:

```sky
enum Plan { Monthly, Quarterly }

record Course {
  id: Id
  name: Text
  price: Money[eur]
  start: Date
  hours: Int
}

record Bill {
  id: Id
  student: Id
  total: Money[eur]
  due: List[Date]
}

shared courses: List[Course] = []
shared bills: List[Bill] = []

pure dates(first: Date, plan: Plan, times: Int) -> List[Date] {
  let step = match plan {
    Monthly -> 1
    Quarterly -> 3
  }
  var all: List[Date] = []
  for n in 0..times { all = all + [first.plus_months(step * n)] }
  all
}

pure total(taken: List[Course], discount: pure(Course) -> Bool) -> Money[eur] {
  var sum = 0 eur
  for course in taken {
    if course.hours == 0 { continue }
    let part = if discount(course) { course.price.percent(80, "half_even") } else { course.price }
    sum = sum + part
  }
  sum
}

effect open_course(name: Text, price: Money[eur], start: Date, hours: Int) {
  allow caller == operator
  let id = Id.new()
  courses[id] <- Course { id: id, name: name, price: price, start: start, hours: hours }
}

effect bill(student: Id, today: Date, plan: Plan, times: Int) locks courses {
  allow caller == operator
  let open = courses.filter(|course| course.start > today)
  let id = Id.new()
  bills[id] <- Bill {
    id: id,
    student: student,
    total: total(open, |course| course.hours > 40),
    due: dates(today, plan, times)
  }
}

test "a bill is worked out" {
  session anna
  open_course("Piano", 100 eur, Date.of(2026, 3, 1), 60) as operator
  open_course("Choir", 50 eur, Date.of(2026, 3, 1), 20) as operator
  open_course("Violin", 90 eur, Date.of(2025, 9, 1), 60) as operator
  bill(anna, Date.of(2026, 1, 31), Monthly, 3) as operator
  expect sum(bills, 0 eur) { b in b.total } == 130 eur
  expect dates(Date.of(2026, 1, 31), Monthly, 3).last() is some(day) and day == Date.of(2026, 3, 31)
  expect (1..5).filter(|n| n % 2 == 0) == [2, 4]
}
```

A `var` changes and a `let` does not, and neither is a place in the state: `all = all + [day]` makes a list, and since nothing else holds the one before, it costs one item and not a copy. `for` goes over a list, and `0..times` is the list of the numbers from 0 up to `times`; `while left > 0 { ... }` goes on as long as its condition holds. `|course| course.hours > 40` is a function, given to `total` as its `discount`: it is asked of each course, and `total` does not know the rule. A function lives while a call runs, and is not kept in a row: what is kept is the reason, `Monthly`, and a `match` makes of it what to do.

A loop that never ends does not stop the server. A call may take ten million steps, each about a turn of a loop or a call of a pure, and one that takes more fails as `unavailable`, with nothing written and a line in the server's log. An effect that has more to do says so in its header, `steps 50_000_000`, up to a hundred million ([the reference](reference.md#steps)).

## One pure for every kind

What finds the best of the courses finds the best of the rooms too. A pure, a record, and an enum may take a kind, a name between brackets, and each use says or finds what it is:

```sky
record Room {
  name: Text
  seats: Int
}

record Podium[T] {
  first: Option[T]
  others: List[T]
}

pure podium[T](all: List[T], by: pure(T) -> Int) -> Podium[T] {
  var first = none
  var others = []
  for one in all {
    if first is some(held) {
      if by(one) > by(held) {
        first = some(one)
        others = others + [held]
      } else {
        others = others + [one]
      }
    } else {
      first = some(one)
    }
  }
  Podium { first: first, others: others }
}

pure largest(rooms: List[Room]) -> Podium[Room] { podium(rooms, |room| room.seats) }

test "one podium, of rooms and of words" {
  let hall = Room { name: "Hall", seats: 90 }
  let attic = Room { name: "Attic", seats: 12 }
  expect largest([attic, hall]).first is some(room) and room.name == "Hall"
  expect podium(["a", "bcd", "ef"], |word| word.length()).others == ["a", "ef"]
}
```

`podium` never names a field of a `T`, since some kind has none: what it needs to know of one it is given, `by`. Its lines are read once, where they are written, so whoever calls it is told of a mistake in what they give and never of one in its lines. The kind is said where a kind is written, `Podium[Room]`, and not where a value is: `podium(rooms, ...)` finds it from the rooms ([the reference](reference.md#kinds-that-are-taken)).

When many pures need the same of a kind, it is said once, by an `interface`:

```sky
interface Priced {
  pure price(self) -> Int
}

record Room {
  name: Text
  nightly: Int
}

record Course {
  title: Text
  hours: Int
}

implement Priced for Room {
  pure price(self) -> Int { self.nightly }
}

implement Priced for Course {
  pure price(self) -> Int { self.hours * 20 }
}

pure bill[T: Priced](all: List[T]) -> Int { sum(all) { one in one.price() } }

pure cheapest[T: Priced](all: List[T]) -> Option[T] {
  var found: Option[T] = none
  for one in all {
    if found is some(held) and held.price() <= one.price() { continue }
    found = some(one)
  }
  found
}

test "a bill of rooms, and one of courses" {
  let rooms = [Room { name: "Hall", nightly: 90 }, Room { name: "Attic", nightly: 40 }]
  expect bill(rooms) == 130
  expect bill([Course { title: "Bread", hours: 3 }]) == 60
  expect cheapest(rooms) is some(room) and room.name == "Attic"
}
```

`T: Priced` is any kind that says how it is `Priced`, so no caller of `bill` or `cheapest` gives it a function, and a list of what has no price does not compile. The language has four of its own: `T: Ordered` is compared with `<`, `T: Number` is added, `T: Shown` goes in a text, and `T: Key` is a key of a map ([the reference](reference.md#interfaces)).

## Forms

A form gathers what a person types and sends it once:

```sky
export effect open_room(title: Text, seats: Int) {
  allow anyone
  if seats < 1 or seats > 40 {
    reject "a room has 1 to 40 seats"
  }
}
```

```skyview
<!-- Rooms.skyview -->
<skelpy setup screen>
  import app { open_room }
  local title = ""
  local seats = 1
</skelpy>

<template>
  <form s-form @submit="open_room(title, seats)">
    <label>Title <input s-model="title" /></label>
    <label>Seats <input s-model="seats" inputmode="numeric" /></label>
    <button>Open</button>
    <p s-if="refusal open_room is some(why)" role="alert">{why}</p>
  </form>
</template>
```

The form sends `open_room` once a press, and Enter in either input presses it. `seats` is an `Int`, as its start `1` is, so what is typed is read as a whole number, one that started at `0.5` would read a `Decimal`, and one that started at `Date.of(2026, 12, 25)`, in an `<input type="date">`, a `Date`; "twelve" marks the input `aria-invalid` and is never sent. When the room is opened, the inputs go back to `""` and `1`; when it is refused, they keep what was typed and the reason appears. Without the `<p>`, the window says the reason itself, at the foot of the page. A form of many inputs is one record, `local draft = Draft { item: "", price: 0 eur, due: Date.of(2026, 12, 25) }`: each input is bound to a field, `s-model="draft.price"`, and the effect takes the whole, `open_job(draft)`. A choice among rows starts as none, `local customer: Option[Id] = none`, and a `<select s-model="customer">` has an `<option :value="one.id">` for each. `examples/rooms` is a form of this kind.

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

Inside a test, `stock = 5` sets the starting state, on the test's first lines, before it calls an effect. It is not an event. From then on only the effects the test calls change the state, as on a server, so a test does not write it with `<-`. `buy() as anna` runs the effect as that session. A call that is refused is said on the next line, `expect reject "sold out"`, and one that no line says stops the test.

When a line does not hold, the test says what it found there:

```text
error: "two buys drop the stock": expected stock == 4
  --> stock.sky:27:3
   |
27 |   expect stock == 4
   |   ^^^^^^
   = stock is 3
```

A test reaches no model, no service, and no database of yours. It says what each answers, `bank.post("/charges", _) -> "taken"`, or how it fails, `-> status 402` or `-> nothing`, and gives a database its tables, `database shop "create table ..."` ([Tests](reference.md#tests)).

`skelpy test file.sky` runs these blocks. In a test, `open_slot("19:00", 4) as operator` calls an effect as the operator, and `expect failure forbidden` and `expect reject "text"` follow the call they check. A row that may be missing is `none` or `some`. `orders[id] is some` asks whether it is there, `orders[id] is none` asks whether it is not, and `if orders[id] is some(found) { ... }` names what is in it. In an `expect`, a field of the row compares directly, `expect orders[id].total == 2`, and `expect orders[id].state is Paid` is the same for a tag. If the row is not there the line fails, which is what it says. Anywhere else a field of a row that may be missing is an Option, and the compiler asks for `is some` first. In an `allow` or an `if`, `orders[id] is some(held) and held.owner == caller` names the row and reads `held` only when the row is there. A test may call any `pure`, and the pure reads the state at that line.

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
effect enrol(course: Id, personal name of caller: Text) { ... after 0.ms enrolments.ask(course, found.teacher, caller, name) key attempt else nothing }
// enrolments.sky
effect ask(course: Id, teacher: Id, student: Id, personal name of student: Text) for teaching locks enrolments { allow caller == clock ... }
```

`ask` takes `name` as `student`'s, and the message gives `caller` for `student`: the compiler checks that the person matches. The message holds the name marked as that person's, so a `forget` before it is delivered clears it there too.

A person's value reaches that person's window, and every other window receives it sealed, unless a view shows it to someone for a reason. The teacher reads the names and the marks of the class, for teaching it:

```sky fragment
view ClassRow(Enrolment) for teaching {
  allow anyone
  id
  name to teacher
  mark to teacher
}
```

`teaching` is a purpose the name and the mark are kept for, and `skelpy processing` names the teacher among who receives them. `name to course.teachers` shows it to the people a [relation](#relations) ties to the course instead.

`forget` removes that person's marked values. What is read of one afterwards is the empty value of its kind, `""`, `0`, `0 eur`, `0.s`, `false`, `none`, `[]`, or an empty map or set, so a count or a sum of what is left no longer counts it. It rewrites them in the log, in the live state, in a message that has not been delivered yet, and in the checkpoints this process holds. The event that records the deletion does not contain the deleted values. A copy already committed on another log receives a deletion. `forgotten caller` is true only when the local index is empty and every delivered copy has been confirmed deleted. Until the acknowledgement, `forgotten` is false, even when the text on this log is already gone. A node that never answers leaves `forgotten` false.

The log keeps a person's values sealed with a key of theirs, in the file of keys in the log's folder, `<file.sky>.log/keys`, and `forget` deletes that key. So a copy of the log made with `skelpy copy`, which holds no keys, or a backup of the disk, holds nothing of a forgotten person that anyone can read, and it is not rewritten. Back up the file of keys apart from the copies of the log: without it, a copy has no one's personal values, and a server does not open it.

## Organisations

A program used by many companies keeps each company's data apart with one line:

```sky fragment
tenant Company members Member
```

`Company` is the record of the companies and `Member` the record of who belongs to one, with `person: Id`. Every other record of a collection gets a field `company`, which the server fills: `add_project` writes `Project { id: id, title: title }`, and the row belongs to the company the call runs in. An effect reads the rows of that company only and writes nothing of the whole program, so a mistake in a `where` cannot show one company another's projects: the server never gave the effect, or the window, those rows.

A window works in one company, which its address names, `/<company>/Projects`, and a person opens it only as a member. The home screen says `outside tenant`: it lists the companies a person belongs to, through a flow of the members, and opens one with `go Projects() in m.company`. An effect that makes a company says `outside tenant` too, writes its first member with it, `company: id`, and moves the window in with `tell go Projects() in id`. The operator's or the clock's work over every company says `across tenants`. The [reference](reference.md#organisations) has the rules, and `skelpy map` prints where each effect runs.

## Relations

A project its members work on, a document only they read, an owner who invites the others: who may do what is a row of data, kept in a collection, and a relation says what it ties.

```sky fragment
relation members of Project in memberships by project
```

A row of `memberships` ties its `person` to the project its `project` names, with its `role`, `Owner`, `Editor`, or `Reader`. `allow caller in project.members as Owner` lets only an owner call `invite`, which writes a membership; `view Doc(Document) { allow caller in project.members ... }` sends each window the documents of its own projects, and sends them again when the person is invited or leaves. An effect that reads a relation `locks memberships`, as one that counts a collection does, and `open_project` writes the project with its owner's membership in one call. The [reference](reference.md#relations) has the rules.

## What gets committed

The log is append-only. A successful effect adds one event. A call of another effect stays in that same event: a `reject` anywhere in the chain appends nothing. A write of a row records that row, not the rest of the collection. Commits that are ready in the same turn share one `fsync`, and the acknowledgement is sent after it. Nothing compacts it. A `forget` rewrites only the segments that hold the person's events. Old segments move to an archive beside the log, each sealed by the hash of its file and the record before it, and a program that says `log keep 2.years` has the events of the archive older than that removed, when they hold nothing of a person's. The folded state, the patches, and `skelpy dev --at` read that log. The device does not download it.

## Brackets

| Form | Role |
| --- | --- |
| `( )` | Calls, arguments, grouping, and tuples: `(1, "tea")` |
| `{ }` | Blocks. A record has its type before the brace: `Order {` |
| `[ ]` | Lists, maps, `["tea": 250 eur]`, identity access, `orders[id]`, and what a kind holds, `Money[eur]` |

The programs in this repository open a block with `{` at the end of its header and close it with `}` alone on the following line. A record is one field per line, in that same shape. That is the form to copy. The compiler follows the braces, not the line breaks, so a record written on a single line is the same program. Indentation is for the reader.

Comments are `//`.

The closed keyword list is in the [reference](reference.md). A package adds names. It does not add keywords.
